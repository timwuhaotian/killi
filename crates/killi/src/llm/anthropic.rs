//! Anthropic Messages, also spoken by MiniMax and other Anthropic-compatible providers.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::Result;
use serde_json::{Map, Value, json};

use super::{
    Delta, ErrorKind, Failure, Prepared, Reply, StreamParser, ToolCall, arguments_object,
    cap_output, classify_stream_error, content_text, image_url, inverted_names, omitted_image,
    session_name, system_text, truncate, wire_id_value, wire_name,
};
use crate::config::{ResolvedModel, Thinking};

const VERSION: &str = "2023-06-01";
const FALLBACK_MAX_TOKENS: u64 = 64_000;

pub(super) fn prepare(
    model: &ResolvedModel,
    messages: &[Value],
    tools: &[Value],
    dropped: &HashSet<String>,
) -> Result<Prepared> {
    let claude = ClaudeVersion::parse(&model.model);
    let (system, history) = system_text(messages);
    let mut body = Map::new();
    body.insert("model".into(), model.model.clone().into());
    let max_tokens = max_tokens(model, claude, messages, tools);
    body.insert("max_tokens".into(), max_tokens.into());
    body.insert("stream".into(), true.into());
    if !system.is_empty() {
        body.insert(
            "system".into(),
            json!([{"type": "text", "text": system, "cache_control": {"type": "ephemeral"}}]),
        );
    }
    body.insert("tools".into(), convert_tools(tools, &model.tool_names));
    body.insert(
        "messages".into(),
        convert_messages(
            history,
            claude.is_some(),
            model.images,
            &model.tool_names,
            dropped,
        )
        .into(),
    );
    let budget = claude.is_some_and(|v| v.budget_thinking());
    // A model that cannot turn thinking off refuses `disabled`; leaving the field out lets its
    // default (adaptive) stand instead of failing the whole request.
    if !matches!(model.thinking, Thinking::Off) || claude.is_none_or(ClaudeVersion::can_disable) {
        for (key, value) in thinking_params(&model.thinking, budget, max_tokens) {
            body.insert(key, value);
        }
    }
    let mut headers = vec![
        ("x-api-key".to_string(), model.api_key.clone()),
        ("anthropic-version".to_string(), VERSION.to_string()),
        ("content-type".to_string(), "application/json".to_string()),
    ];
    if budget && model.thinking != Thinking::Off {
        headers.push((
            "anthropic-beta".into(),
            "interleaved-thinking-2025-05-14".into(),
        ));
    }
    Ok(Prepared {
        url: format!("{}/v1/messages", model.base_url),
        body: serde_json::to_vec(&body)?,
        headers,
    })
}

/// Removes only the block named by a signature rejection, from the retry body alone, and
/// returns the signature it carried, so later requests leave that block out too.
pub(super) fn omit_rejected_thinking(body: &mut Vec<u8>, error: &str) -> Option<String> {
    fn retry_body(body: &[u8], error: &str) -> Option<(Vec<u8>, Option<String>)> {
        let (path, _) = error.split_once(": Invalid `signature` in `thinking` block")?;
        let (message, block) = path.rsplit_once("messages.")?.1.split_once(".content.")?;
        let message = message.parse::<usize>().ok()?;
        let block = block.parse::<usize>().ok()?;
        let mut request: Value = serde_json::from_slice(body).ok()?;
        let messages = request["messages"].as_array_mut()?;
        let entry = messages.get_mut(message)?;
        if entry["role"] != "assistant" {
            return None;
        }
        let content = entry["content"].as_array_mut()?;
        if content.len() < 2 || content.get(block)?["type"] != "thinking" {
            return None;
        }
        let signature = content[block]["signature"].as_str().map(str::to_string);
        content.remove(block);
        Some((serde_json::to_vec(&request).ok()?, signature))
    }
    let (retry, signature) = retry_body(body, error)?;
    *body = retry;
    signature
}

/// Recognizes Claude model names, whose thinking rules differ from compatible providers'.
#[derive(Debug, Clone, Copy)]
struct ClaudeVersion {
    family: Family,
    major: u32,
    minor: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Family {
    Opus,
    Sonnet,
    Haiku,
    Fable,
    Mythos,
    Other,
}

impl ClaudeVersion {
    fn parse(model: &str) -> Option<Self> {
        let name = model.to_ascii_lowercase();
        let rest = name.rsplit('/').next()?.strip_prefix("claude-")?;
        let family = [
            ("opus", Family::Opus),
            ("sonnet", Family::Sonnet),
            ("haiku", Family::Haiku),
            ("fable", Family::Fable),
            ("mythos", Family::Mythos),
        ]
        .into_iter()
        .find_map(|(word, family)| rest.contains(word).then_some(family));
        let numbers: Vec<u32> = rest
            .split(['-', '.'])
            .filter_map(|part| part.parse().ok())
            .filter(|n| *n < 100)
            .collect();
        let major = *numbers.first()?;
        Some(Self {
            family: family.unwrap_or(Family::Other),
            major,
            minor: numbers.get(1).copied().unwrap_or(0),
        })
    }

    /// Older Claude models take a token budget; newer ones decide adaptively.
    fn budget_thinking(self) -> bool {
        self.major < 4 || (self.major == 4 && self.minor <= 5 && self.family != Family::Other)
    }

    /// Whether Anthropic's table lets the model take `thinking: {"type": "disabled"}`:
    /// Fable/Mythos and Opus/Sonnet from 5.5 on keep thinking on and answer a 400.
    fn can_disable(self) -> bool {
        match self.family {
            Family::Fable | Family::Mythos => false,
            Family::Opus | Family::Sonnet => (self.major, self.minor) < (5, 5),
            Family::Haiku | Family::Other => true,
        }
    }

    fn max_tokens(self) -> u64 {
        match (self.family, self.major, self.minor) {
            (_, 5.., _) | (Family::Opus, 4, 6..) | (Family::Sonnet, 4, 6..) => 128_000,
            (Family::Opus, 4, 0..=1) => 32_000,
            (_, 4, _) => 64_000,
            (Family::Haiku, 3, _) => 4_096,
            _ => 8_192,
        }
    }
}

/// Whether a compaction of `model`'s history must drop the signed thinking blocks it keeps
/// with its tail: only a Claude whose thinking is adaptive lets its history go back without
/// them. A budget-mode Claude, and an Anthropic-compatible provider like Kimi, rejects the
/// request when the reasoning the history was built with is missing.
pub(crate) fn drops_signed_thinking(model: &str) -> bool {
    ClaudeVersion::parse(model).is_some_and(|version| !version.budget_thinking())
}

fn max_tokens(
    model: &ResolvedModel,
    claude: Option<ClaudeVersion>,
    messages: &[Value],
    tools: &[Value],
) -> u64 {
    let max = match claude {
        Some(version) => model
            .max_output
            .map_or(version.max_tokens(), |n| n.min(version.max_tokens())),
        None => model.max_output.unwrap_or(FALLBACK_MAX_TOKENS),
    };
    cap_output(model, messages, tools, max)
}

/// Kimi Code's encoding: budget tokens for older Claude models, adaptive thinking plus an
/// effort for everything else, including Anthropic-compatible providers.
fn thinking_params(thinking: &Thinking, budget: bool, max_tokens: u64) -> Vec<(String, Value)> {
    let effort = match thinking {
        Thinking::Off => return vec![("thinking".into(), json!({"type": "disabled"}))],
        Thinking::On => None,
        Thinking::Effort(effort) => Some(effort.as_str()),
    };
    if budget {
        // Anthropic's minimum explicit budget is 1024; below that, disable thinking rather than
        // consume the entire response or emit an invalid budget.
        if max_tokens <= 1_024 {
            return vec![("thinking".into(), json!({"type": "disabled"}))];
        }
        let tokens = match effort {
            Some("low") => Some(1_024),
            Some("medium") => Some(4_096),
            None | Some("high") => Some(32_000),
            Some(_) => None,
        };
        let mut params = vec![(
            "thinking".to_string(),
            match tokens {
                Some(tokens) => {
                    json!({"type": "enabled", "budget_tokens": tokens.min(max_tokens - 1)})
                }
                None => json!({"type": "enabled"}),
            },
        )];
        if let (None, Some(effort)) = (tokens, effort) {
            params.push(("output_config".into(), json!({"effort": effort})));
        }
        return params;
    }
    let mut params = vec![(
        "thinking".to_string(),
        json!({"type": "adaptive", "display": "summarized"}),
    )];
    if let Some(effort) = effort {
        params.push(("output_config".into(), json!({"effort": effort})));
    }
    params
}

fn convert_tools(tools: &[Value], tool_names: &BTreeMap<String, String>) -> Value {
    let mut converted: Vec<Value> = tools
        .iter()
        .map(|tool| {
            let function = &tool["function"];
            let name = function["name"].as_str().unwrap_or_default();
            json!({"name": wire_name(tool_names, name), "description": function["description"], "input_schema": function["parameters"]})
        })
        .collect();
    if let Some(last) = converted.last_mut() {
        last["cache_control"] = json!({"type": "ephemeral"});
    }
    converted.into()
}

/// Converts OpenAI-format history: tool results become user `tool_result` blocks, consecutive
/// user turns merge (tool results first), and the last block carries a cache breakpoint.
fn convert_messages(
    history: &[Value],
    claude: bool,
    images: bool,
    tool_names: &BTreeMap<String, String>,
    dropped: &HashSet<String>,
) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for message in history {
        match message["role"].as_str() {
            Some("assistant") => {
                let blocks = assistant_blocks(message, claude, tool_names, dropped);
                if !blocks.is_empty() {
                    out.push(json!({"role": "assistant", "content": blocks}));
                }
            }
            Some("tool") => {
                let text = content_text(message);
                let block = json!({
                    "type": "tool_result",
                    "tool_use_id": wire_id_value(&message["tool_call_id"]),
                    "content": if text.is_empty() { "(empty)".to_string() } else { text },
                });
                push_user(&mut out, vec![block], true);
            }
            Some("system") => {
                push_user(
                    &mut out,
                    vec![
                        json!({"type": "text", "text": format!("<system>{}</system>", content_text(message))}),
                    ],
                    false,
                );
            }
            _ => {
                let blocks = user_blocks(message, images);
                if !blocks.is_empty() {
                    push_user(&mut out, blocks, false);
                }
            }
        }
    }
    if let Some(block) = out
        .last_mut()
        .and_then(|m| m["content"].as_array_mut())
        .and_then(|blocks| blocks.last_mut())
        && !matches!(
            block["type"].as_str(),
            Some("thinking" | "redacted_thinking")
        )
    {
        block["cache_control"] = json!({"type": "ephemeral"});
    }
    out
}

fn push_user(out: &mut Vec<Value>, blocks: Vec<Value>, tool_result: bool) {
    if let Some(last) = out.last_mut().filter(|m| m["role"] == "user") {
        let only_results = last["content"]
            .as_array()
            .is_some_and(|b| b.iter().all(|b| b["type"] == "tool_result"));
        if !tool_result || only_results {
            last["content"]
                .as_array_mut()
                .expect("user content is a list")
                .extend(blocks);
            return;
        }
    }
    out.push(json!({"role": "user", "content": blocks}));
}

fn user_blocks(message: &Value, images: bool) -> Vec<Value> {
    match &message["content"] {
        Value::String(text) if !text.is_empty() => vec![json!({"type": "text", "text": text})],
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| match part["type"].as_str() {
                Some("text") => part["text"]
                    .as_str()
                    .filter(|t| !t.is_empty())
                    .map(|t| json!({"type": "text", "text": t})),
                Some("image_url") => match images {
                    true => image_block(image_url(part)?),
                    false => Some(omitted_image("text")),
                },
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn image_block(url: &str) -> Option<Value> {
    let rest = url.strip_prefix("data:")?;
    let (media_type, data) = rest.split_once(";base64,")?;
    Some(
        json!({"type": "image", "source": {"type": "base64", "media_type": media_type, "data": data}}),
    )
}

fn assistant_blocks(
    message: &Value,
    claude: bool,
    tool_names: &BTreeMap<String, String>,
    dropped: &HashSet<String>,
) -> Vec<Value> {
    let items = message["reasoning_items"].as_array();
    let thoughts: Vec<&Value> = items
        .into_iter()
        .flatten()
        .filter(|item| replayable_thought(item, claude, dropped))
        .collect();
    let calls: Vec<&Value> = message["tool_calls"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    let content = message["content"].as_str().unwrap_or_default();
    if let Some(blocks) = ordered_blocks(items, &thoughts, &calls, content, tool_names) {
        return blocks;
    }
    let mut blocks: Vec<Value> = thoughts
        .iter()
        .map(|item| without_block_order(item))
        .collect();
    // A chat reply can carry structured details Anthropic does not use beside its scalar
    // reasoning. Only an emitted thinking block suppresses the scalar fallback.
    if blocks.is_empty()
        && !claude
        && let Some(text) = super::REASONING_KEYS
            .iter()
            .find_map(|k| message[*k].as_str())
            .filter(|t| !t.is_empty())
    {
        blocks.push(json!({"type": "thinking", "thinking": text}));
    }
    if let Some(text) = message["content"].as_str().filter(|t| !t.trim().is_empty()) {
        blocks.push(json!({"type": "text", "text": text}));
    }
    blocks.extend(calls.iter().map(|call| tool_use_block(call, tool_names)));
    blocks
}

fn replayable_thought(item: &Value, claude: bool, dropped: &HashSet<String>) -> bool {
    match item["type"].as_str() {
        Some("redacted_thinking") => true,
        Some("thinking") => {
            !claude
                || item
                    .get("signature")
                    .is_some_and(|s| !dropped.contains(s.as_str().unwrap_or("")))
        }
        _ => false,
    }
}

/// Rebuilds a message's blocks in the order the stream delivered them, for one whose parser
/// wrote that order down (`Parser::record_block_order`): the API binds each thinking block's
/// signature to the blocks that preceded it, so hoisting them all to the front changes or
/// loses the turn it signed.
fn ordered_blocks(
    items: Option<&Vec<Value>>,
    thoughts: &[&Value],
    calls: &[&Value],
    content: &str,
    tool_names: &BTreeMap<String, String>,
) -> Option<Vec<Value>> {
    let marker = items?
        .iter()
        .find(|item| item.get("killi_blocks").is_some())?;
    let order = marker["killi_blocks"].as_array()?;
    let kinds: Vec<&str> = order
        .iter()
        .map(|kind| match kind.as_str() {
            Some(kind @ ("thinking" | "text" | "tool_use")) => Some(kind),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let lengths: Vec<usize> = marker["killi_texts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|length| length.as_u64().map(|n| n as usize))
        .collect::<Option<_>>()?;
    let count = |kind: &str| kinds.iter().filter(|seen| **seen == kind).count();
    let text_blocks = count("text");
    if count("thinking") != thoughts.len()
        || count("tool_use") != calls.len()
        || lengths.len() != text_blocks
        || text_blocks > 0 && lengths.iter().sum::<usize>() != content.chars().count()
        || text_blocks == 0 && !content.trim().is_empty()
    {
        return None;
    }
    let mut slices = Vec::with_capacity(lengths.len());
    let mut rest = content;
    for length in lengths {
        let cut = rest
            .char_indices()
            .nth(length)
            .map_or(rest.len(), |(at, _)| at);
        let (head, tail) = rest.split_at(cut);
        slices.push(head);
        rest = tail;
    }
    let mut thoughts = thoughts.iter();
    let mut calls = calls.iter();
    let mut slices = slices.into_iter();
    let mut blocks = Vec::with_capacity(kinds.len());
    for kind in kinds {
        match kind {
            "thinking" => blocks.push(without_block_order(thoughts.next()?)),
            "text" => {
                let slice = slices.next()?;
                if !slice.trim().is_empty() {
                    blocks.push(json!({"type": "text", "text": slice}));
                }
            }
            _ => blocks.push(tool_use_block(calls.next()?, tool_names)),
        }
    }
    Some(blocks)
}

/// A stored reasoning item without the block-order fields this adapter's parser added: they
/// are killi's own, and the API takes thinking blocks verbatim.
fn without_block_order(item: &Value) -> Value {
    let mut item = item.clone();
    if let Some(object) = item.as_object_mut() {
        object.remove("killi_blocks");
        object.remove("killi_texts");
    }
    item
}

fn tool_use_block(call: &Value, tool_names: &BTreeMap<String, String>) -> Value {
    let name = call["function"]["name"].as_str().unwrap_or_default();
    json!({
        "type": "tool_use",
        "id": wire_id_value(&call["id"]),
        "name": wire_name(tool_names, name),
        "input": arguments_object(call["function"]["arguments"].as_str().unwrap_or_default()),
    })
}

/// Appends `text` to the string in `field` in place, starting one if there is none yet. Building
/// a new string per delta copies all the thinking so far each time.
fn append(field: &mut Value, text: &str) {
    match field {
        Value::String(current) => current.push_str(text),
        other => *other = text.into(),
    }
}

/// Routes streamed deltas to the content block they belong to.
#[derive(Default)]
pub(super) struct Parser {
    blocks: HashMap<u64, Block>,
    input: InputUsage,
    message_stop: bool,
    /// The provider's `tool_names` inverted: the name the API sends back to the session's.
    names: BTreeMap<String, String>,
    /// The reply's blocks in wire order, `"thinking"`, `"text"` or `"tool_use"`, unknown
    /// blocks left out. Written onto the first thinking item at `finish`, where
    /// `assistant_blocks` reads it back to replay the blocks where the API signed them.
    order: Vec<&'static str>,
    /// Characters each text block contributed to the reply's text, in block order.
    texts: Vec<usize>,
}

impl Parser {
    pub(super) fn new(tool_names: &BTreeMap<String, String>) -> Self {
        Self {
            names: inverted_names(tool_names),
            ..Parser::default()
        }
    }

    /// Writes the streamed block order onto the reply's first thinking item, where the replay
    /// reads it: the API binds each thinking block's signature to the blocks before it, so
    /// hoisting them all to the front changes the turn it signed. A message the plain order
    /// would replay as delivered carries no fields for it.
    fn record_block_order(&self, reply: &mut Reply) {
        if self.order.len() < 2 || !self.order.contains(&"thinking") {
            return;
        }
        let thoughts = self
            .order
            .iter()
            .filter(|kind| **kind == "thinking")
            .count();
        let calls = self
            .order
            .iter()
            .filter(|kind| **kind == "tool_use")
            .count();
        let canonical: Vec<&str> = std::iter::repeat_n("thinking", thoughts)
            .chain(self.order.contains(&"text").then_some("text"))
            .chain(std::iter::repeat_n("tool_use", calls))
            .collect();
        if canonical == self.order {
            return;
        }
        if let Some(first) = reply.reasoning_items.first_mut()
            && matches!(
                first["type"].as_str(),
                Some("thinking" | "redacted_thinking")
            )
        {
            first["killi_blocks"] = json!(self.order);
            if !self.texts.is_empty() {
                first["killi_texts"] = json!(self.texts);
            }
        }
    }
}

/// Input token counts. Anthropic reports them in `message_start`; MiniMax sends placeholders
/// there and the real counts in `message_delta`, so later values replace earlier ones.
#[derive(Default)]
struct InputUsage {
    fresh: u64,
    written: u64,
    read: u64,
    /// Whether any usage block named `cache_read_input_tokens`: a server that leaves it out
    /// reports no cache count at all.
    read_reported: bool,
}

impl InputUsage {
    fn update(&mut self, usage: &Value, reply: &mut Reply) {
        if !usage.is_object() {
            return;
        }
        if let Some(n) = usage["input_tokens"].as_u64() {
            self.fresh = n;
        }
        if let Some(n) = usage["cache_creation_input_tokens"].as_u64() {
            self.written = n;
        }
        if let Some(n) = usage["cache_read_input_tokens"].as_u64() {
            self.read = n;
            self.read_reported = true;
        }
        reply.usage.prompt = self.fresh + self.written + self.read;
        reply.usage.cached = self.read;
        reply.usage.cache_reported = self.read_reported;
    }
}

enum Block {
    Text(usize),
    Thinking(usize),
    Tool(usize),
    Other,
}

impl StreamParser for Parser {
    fn event(
        &mut self,
        event: &Value,
        reply: &mut Reply,
        on_delta: &mut dyn FnMut(Delta),
    ) -> Result<(), Failure> {
        let index = event["index"].as_u64().unwrap_or(0);
        match event["type"].as_str() {
            Some("message_start") => self.input.update(&event["message"]["usage"], reply),
            Some("content_block_start") => {
                let block = &event["content_block"];
                let kind = match block["type"].as_str() {
                    Some("text") => {
                        self.texts.push(0);
                        self.order.push("text");
                        Block::Text(self.texts.len() - 1)
                    }
                    Some("thinking") => {
                        self.order.push("thinking");
                        reply
                            .reasoning_items
                            .push(json!({"type": "thinking", "thinking": ""}));
                        Block::Thinking(reply.reasoning_items.len() - 1)
                    }
                    Some("redacted_thinking") => {
                        self.order.push("thinking");
                        reply
                            .reasoning_items
                            .push(json!({"type": "redacted_thinking", "data": block["data"]}));
                        Block::Other
                    }
                    Some("tool_use") => {
                        self.order.push("tool_use");
                        let name = block["name"].as_str().unwrap_or_default();
                        reply.tool_calls.push(ToolCall {
                            id: block["id"].as_str().unwrap_or_default().to_string(),
                            name: session_name(&self.names, name),
                            arguments: String::new(),
                            extra_content: None,
                        });
                        Block::Tool(reply.tool_calls.len() - 1)
                    }
                    _ => Block::Other,
                };
                self.blocks.insert(index, kind);
            }
            Some("content_block_delta") => {
                let delta = &event["delta"];
                match (self.blocks.get(&index), delta["type"].as_str()) {
                    (Some(Block::Text(slot)), Some("text_delta")) => {
                        let text = delta["text"].as_str().unwrap_or_default();
                        reply.text.push_str(text);
                        self.texts[*slot] += text.chars().count();
                        on_delta(Delta::Text(text));
                    }
                    (Some(Block::Thinking(i)), Some("thinking_delta")) => {
                        let text = delta["thinking"].as_str().unwrap_or_default();
                        reply.reasoning.push_str(text);
                        append(&mut reply.reasoning_items[*i]["thinking"], text);
                        on_delta(Delta::Reasoning(text));
                    }
                    (Some(Block::Thinking(i)), Some("signature_delta")) => {
                        append(
                            &mut reply.reasoning_items[*i]["signature"],
                            delta["signature"].as_str().unwrap_or_default(),
                        );
                    }
                    (Some(Block::Tool(i)), Some("input_json_delta")) => {
                        let text = delta["partial_json"].as_str().unwrap_or_default();
                        reply.tool_calls[*i].arguments.push_str(text);
                        on_delta(Delta::Tool(text));
                    }
                    _ => {}
                }
            }
            Some("message_delta") => {
                if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                    reply.finish_reason = Some(
                        match reason {
                            "max_tokens" => "length",
                            "tool_use" => "tool_calls",
                            "end_turn" | "stop_sequence" => "stop",
                            other => other,
                        }
                        .to_string(),
                    );
                }
                if let Some(output) = event["usage"]["output_tokens"].as_u64() {
                    reply.usage.completion = output;
                }
                self.input.update(&event["usage"], reply);
            }
            Some("message_stop") => self.message_stop = true,
            Some("error") => {
                let error = &event["error"];
                let message = format!(
                    "provider error mid-stream: {}",
                    truncate(&error.to_string(), 2000)
                );
                return Err(classify_stream_error(error.get("type"), &message));
            }
            _ => {}
        }
        Ok(())
    }

    fn finish(&mut self, reply: &mut Reply) -> Result<(), Failure> {
        if !self.message_stop {
            return Err(Failure::of(
                ErrorKind::BadResponse,
                None,
                true,
                "Anthropic stream ended without message_stop".into(),
            ));
        }
        self.record_block_order(reply);
        reply.repair_call_arguments();
        Ok(())
    }
}

#[cfg(test)]
mod tests;
