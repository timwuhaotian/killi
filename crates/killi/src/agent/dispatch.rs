use super::*;

pub(super) const REPEAT_WARNINGS: [u32; 3] = [3, 5, 7];
pub(super) const REPEAT_STOP: u32 = 8;

pub(super) const REPEAT_BLOCK_AFTER: u32 = 2;

pub(super) const REPEAT_BLOCK_STOP_AFTER: u32 = REPEAT_BLOCK_AFTER + 2;

mod calls;
mod guard;
mod hooks;
mod repeat;

pub(super) const SKIPPED_FOR_MESSAGE: &str = "Not run: the user sent a message first, which follows. The request this call was for still stands unless that message replaces it; run it again if it is still needed, in an order that makes sense with the new message.";

pub(super) fn skipped_for_message(message: &Value) -> bool {
    message["role"] == "tool" && message["content"].as_str() == Some(SKIPPED_FOR_MESSAGE)
}

#[derive(Debug, Default)]
pub(super) struct Batch {
    pub(super) stop: bool,
    pub(super) repeated: Option<ToolCall>,
    pub(super) screen: Option<String>,
}

impl Batch {
    pub(super) fn stopped(&mut self, call: &ToolCall) {
        self.stop = true;
        self.repeated.get_or_insert_with(|| call.clone());
    }

    pub(super) fn take_screen(&mut self, call: &ToolCall, output: &mut tools::Output) {
        if call.name == "skydive" {
            self.screen = output.image.take();
        }
    }
}

impl Agent {
    pub(super) async fn execute_calls(
        &mut self,
        calls: Vec<(String, ToolCall)>,
        truncated: bool,
    ) -> Result<Batch> {
        if let Some(wait) = self.snapshot_wait.take() {
            let _ = wait.await;
        }
        let mut batch = Batch::default();
        if calls.len() > 1 && calls.iter().any(|(_, call)| call.name == "skydive") {
            for (id, call) in calls {
                self.push_meta(
                    json!({"role": "tool", "tool_call_id": id, "content": "Not run: skydive must be the only tool call in a reply. Nothing in this batch ran. Send one skydive call at a time."}),
                    Some(json!({"name": call.name, "is_error": true})),
                )?;
            }
            return Ok(batch);
        }
        let mut images = Vec::new();
        let mut i = 0;
        while i < calls.len() {
            if self.depth == 0 && self.pending_steer() {
                for (id, _) in &calls[i..] {
                    self.push(
                        json!({"role": "tool", "tool_call_id": id, "content": SKIPPED_FOR_MESSAGE}),
                    )?;
                }
                break;
            }
            if let Some((same_as, output)) = self.repeat_block(&calls[i].1) {
                let (id, call) = &calls[i];
                self.tool_start(
                    id,
                    &call.name,
                    &tools::summary(
                        &call.name,
                        &parse_args(call).unwrap_or_default(),
                        &self.ctx.cwd,
                    ),
                );
                let started = Instant::now();
                if self.finish_call(id, call, output, started.elapsed(), Some(same_as))? {
                    batch.stopped(call);
                }
                i += 1;
                continue;
            }
            if !self.settings.hooks.has_tool_hooks() && parallel_read(&calls[i].1) {
                let end = calls[i..]
                    .iter()
                    .position(|(_, c)| !parallel_read(c) || self.repeat_block(c).is_some())
                    .map_or(calls.len(), |n| i + n);
                let started = Instant::now();
                let outputs = self.execute_reads(&calls[i..end], truncated).await;
                let took = started.elapsed();
                for ((id, call), output) in calls[i..end].iter().zip(outputs) {
                    if let Some(image) = &output.image {
                        images.push((
                            tools::summary(
                                &call.name,
                                &parse_args(call).unwrap_or_default(),
                                &self.ctx.cwd,
                            ),
                            image.clone(),
                        ));
                    }
                    if self.finish_call(id, call, output, took, None)? {
                        batch.stopped(call);
                    }
                }
                i = end;
                continue;
            }
            if self.route(&calls[i].1.name) == tools::route::Route::Subagent && self.depth == 0 {
                let end = calls[i..]
                    .iter()
                    .position(|(_, c)| {
                        self.route(&c.name) != tools::route::Route::Subagent
                            || self.repeat_block(c).is_some()
                    })
                    .map_or(calls.len(), |n| i + n);
                let started = Instant::now();
                let outputs = self.run_subagents(&calls[i..end]).await;
                let took = started.elapsed();
                for ((id, call), output) in calls[i..end].iter().zip(outputs) {
                    if self.finish_stored_call(id, call, output, took, &batch)? {
                        batch.stopped(call);
                    }
                }
                i = end;
                continue;
            }
            let (id, call) = &calls[i];
            if self.route(&call.name) == tools::route::Route::Swarm && self.depth == 0 {
                let started = Instant::now();
                let output = self.run_swarm(id, call).await;
                if self.finish_stored_call(id, call, output, started.elapsed(), &batch)? {
                    batch.stopped(call);
                }
                i += 1;
                continue;
            }
            let started = Instant::now();
            let mut output = self.execute(id, call, truncated).await;
            let took = started.elapsed();
            batch.take_screen(call, &mut output);
            if let Some(image) = output.image.take() {
                images.push((
                    tools::summary(
                        &call.name,
                        &parse_args(call).unwrap_or_default(),
                        &self.ctx.cwd,
                    ),
                    image,
                ));
            }
            if self.finish_stored_call(id, call, output, took, &batch)? {
                batch.stopped(call);
            }
            i += 1;
        }
        if !images.is_empty() {
            let mut parts = Vec::new();
            for (label, url) in images {
                parts.extend(image_parts(&format!("Image from {label}:"), &url));
            }
            self.push(json!({"role": "user", "content": parts}))?;
        }
        Ok(batch)
    }

    pub(super) fn push_images(&mut self, images: &[Image]) -> Result<()> {
        if images.is_empty() {
            return Ok(());
        }
        let parts: Vec<Value> = images
            .iter()
            .flat_map(|image| image_parts(&format!("{}:", image.label), &image.url))
            .collect();
        self.push(json!({"role": "user", "content": parts}))
    }
}

pub(super) fn neutralize_in_place(text: &mut String) {
    if let Cow::Owned(safe) = neutralize_reminder_tags(text) {
        *text = safe;
    }
}

pub(super) fn parallel_read(call: &ToolCall) -> bool {
    matches!(
        tools::route::route(&call.name, false),
        tools::route::Route::Read | tools::route::Route::Grep | tools::route::Route::Glob
    )
}

pub(super) async fn dispatch_tool(
    ctx: &tools::Context,
    name: &str,
    args: Value,
    steer: Option<Rc<RefCell<VecDeque<Steered>>>>,
) -> tools::Output {
    let wake = move || {
        steer
            .as_ref()
            .is_some_and(|steer| !steer.borrow().is_empty())
    };
    tools::run(ctx, name, args, &wake).await
}

pub(crate) fn neutralize_reminder_tags(text: &str) -> Cow<'_, str> {
    let mut out = String::new();
    let mut copied = 0;
    for (at, open) in text.match_indices(['<', '\u{FF1C}', '\u{FE64}']) {
        let after = at + open.len();
        if names_reminder(&text[after..]) {
            out.push_str(&text[copied..at]);
            out.push_str("&lt;");
            copied = after;
        }
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[copied..]);
    Cow::Owned(out)
}

fn names_reminder(rest: &str) -> bool {
    let mut name = "systemreminder".chars().peekable();
    for c in rest.chars() {
        let c = match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            _ => c,
        };
        if c.is_whitespace()
            || matches!(
                c,
                '/' | '-'
                    | '_'
                    | '\u{00AD}'
                    | '\u{180E}'
                    | '\u{200B}'..='\u{200F}'
                    | '\u{2010}'..='\u{2015}'
                    | '\u{2060}'..='\u{2064}'
                    | '\u{2212}'
                    | '\u{FEFF}'
            )
        {
            continue;
        }
        if name.next() != Some(c.to_ascii_lowercase()) {
            return false;
        }
        if name.peek().is_none() {
            return true;
        }
    }
    false
}

pub(super) fn image_parts(label: &str, url: &str) -> [Value; 2] {
    [
        json!({"type": "text", "text": label}),
        json!({"type": "image_url", "image_url": {"url": url}}),
    ]
}

pub(super) fn parse_args(call: &ToolCall) -> Result<Value, String> {
    match call.arguments.trim() {
        "" => Ok(json!({})),
        raw => match serde_json::from_str::<Value>(raw) {
            Ok(args) if args.is_object() => Ok(args),
            Ok(_) => Err("arguments must be a JSON object".into()),
            Err(e) => match repair_json(raw)
                .and_then(|fixed| serde_json::from_str::<Value>(&fixed).ok())
            {
                Some(args) if args.is_object() => Ok(args),
                _ => Err(e.to_string()),
            },
        },
    }
}

fn repair_json(raw: &str) -> Option<String> {
    let mut text = raw.trim();
    if let Some(inner) = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
    {
        text = inner.strip_suffix("```").unwrap_or(inner).trim();
    }
    let fixed = regex::Regex::new(r",\s*([}\]])")
        .ok()?
        .replace_all(text, "$1")
        .into_owned();
    (fixed != raw).then_some(fixed)
}

pub(super) fn invalid_arguments(call: &ToolCall, why: &str, truncated: bool) -> tools::Output {
    let cut = if truncated {
        " Your reply hit the output token limit, which cut the arguments off; send smaller pieces."
    } else {
        ""
    };
    tools::Output::error(format!(
        "Invalid arguments for {}: {why}.{cut} You sent: {}",
        call.name,
        truncate(&call.arguments, 2000)
    ))
}

const REPEAT_KIND_MASK: u64 = 3 << 62;
const REPEAT_READ: u64 = 1 << 62;
const REPEAT_BASH: u64 = 2 << 62;

fn answer_keyed(call: &ToolCall) -> bool {
    call.name == "skydive"
        || matches!(
            tools::route::route(&call.name, false),
            tools::route::Route::TaskOutput | tools::route::Route::Advisor
        )
}

pub(super) fn hash_call(call: &ToolCall) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    (&call.name, &call.arguments).hash(&mut hasher);
    let kind = if parallel_read(call) {
        REPEAT_READ
    } else if call.name == "bash" {
        REPEAT_BASH
    } else {
        0
    };
    (hasher.finish() & !REPEAT_KIND_MASK) | kind
}

pub(super) fn repeat_key(call: &ToolCall, result: u64) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    if !answer_keyed(call) {
        return hash_call(call);
    }
    let mut hasher = DefaultHasher::new();
    (hash_call(call), result).hash(&mut hasher);
    hasher.finish() & !REPEAT_KIND_MASK
}
