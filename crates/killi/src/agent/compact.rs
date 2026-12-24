use super::*;
use crate::config::CompactAt;

mod kept;

use kept::without_bound_thinking;
pub(super) use kept::{cut_at, estimate_tokens, kept_prompt, tail_start};

const COMPACT_AT_PERCENT: u64 = 70;

pub(super) const DEFAULT_COMPACT_AT: u64 = crate::config::DEFAULT_COMPACT_AT;

const KEPT_PROMPTS_CHARS: usize = 80_000;

const KEPT_PROMPT_CHARS: usize = 4_000;

const KEPT_TAIL_TOKENS: u64 = 40_000;

pub(super) const DEFAULT_OUTPUT_RESERVE: u64 = 4_096;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum CompactMode {
    Full,
    Reduced,
}

pub(super) const REDUCED_RESULT_CHARS: usize = 2_000;
pub(super) const REDUCED_TEXT_CHARS: usize = 4_000;
const REDUCED_REASONING_CHARS: usize = 1_000;
const REDUCED_RECENT_MESSAGES: usize = 8;

impl Agent {
    pub(super) fn compaction_due(&self) -> bool {
        self.compaction_pressure()
            .is_some_and(|(context, suffix, limit, reserve)| {
                let size = context.saturating_add(suffix);

                size > limit - reserve && size >= self.compact_floor + limit / 5
            })
    }

    pub(super) fn compaction_pressure(&self) -> Option<(u64, u64, u64, u64)> {
        let limit = match self.client.model.context_window {
            Some(window) => {
                let share =
                    |percent: u64| -> u64 { (window as u128 * percent as u128 / 100) as u64 };
                match self.settings.compact_at {
                    Some(CompactAt::Tokens(tokens)) => tokens.min(share(85)),
                    Some(CompactAt::Percent(percent)) => share(percent).min(share(85)),
                    None => share(COMPACT_AT_PERCENT),
                }
            }
            None => match self.settings.compact_at {
                Some(CompactAt::Tokens(tokens)) => tokens,
                Some(CompactAt::Percent(0)) => 0,
                Some(CompactAt::Percent(_)) | None => DEFAULT_COMPACT_AT,
            },
        };
        if limit == 0 {
            return None;
        }
        let suffix =
            estimate_tokens(&self.messages[self.accounted_messages.min(self.messages.len())..]);
        let reserve = self
            .client
            .model
            .max_output
            .unwrap_or(DEFAULT_OUTPUT_RESERVE)
            .min(limit / 4);
        Some((self.stats.context, suffix, limit, reserve))
    }

    pub async fn compact(&mut self, focus: Option<&str>) -> Result<()> {
        self.compact_with(focus, CompactMode::Full).await
    }

    pub async fn compact_standalone(&mut self, focus: Option<&str>) -> Result<()> {
        self.begin_budget();
        let remaining = self.budget.as_ref().and_then(budget::Budget::remaining);
        let work = self.compact_with(focus, CompactMode::Full);
        match remaining {
            Some(remaining) => tokio::time::timeout(remaining, work)
                .await
                .map_err(|_| budget::BudgetExhausted::Time)?,
            None => work.await,
        }
    }

    pub(super) async fn compact_with(
        &mut self,
        focus: Option<&str>,
        mode: CompactMode,
    ) -> Result<()> {
        (self.sink)(Event::Notice("Compacting the conversation…".into()));

        let pressure = self.compaction_pressure().unwrap_or_default();
        self.summarize(focus, mode, pressure).await
    }

    async fn summarize(
        &mut self,
        focus: Option<&str>,
        mode: CompactMode,
        (context, suffix, limit, reserve): (u64, u64, u64, u64),
    ) -> Result<()> {
        let mut request = match mode {
            CompactMode::Full => self.messages.to_vec(),
            CompactMode::Reduced => reduced(&self.messages),
        };
        let mut instruction = COMPACT_INSTRUCTION.to_string();
        if let Some(focus) = focus.filter(|f| !f.trim().is_empty()) {
            instruction.push_str(&format!(
                "\nThe user asked the summary to focus on: {focus}"
            ));
        }
        let instruction = json!({"role": "user", "content": instruction});
        request.push(instruction.clone());

        let mut unsettled = super::request::Unsettled::new(&self.session, Some("compaction"));
        let reply = match self
            .complete_with_fallback(&request, false, &mut unsettled)
            .await
        {
            Err(error) if mode == CompactMode::Full && is_overflow(&error) => {
                request = reduced(&self.messages);
                request.push(instruction);
                self.complete_with_fallback(&request, false, &mut unsettled)
                    .await
            }
            reply => reply,
        };
        self.settle(&mut unsettled)?;
        let mut reply = reply?;
        self.account_summary(&reply)?;
        if reply.text.trim().is_empty() {
            let again = summary_follow_up(&request, &reply);
            let mut unsettled = super::request::Unsettled::new(&self.session, Some("compaction"));
            let second = self
                .complete_with_fallback(&again, false, &mut unsettled)
                .await;
            self.settle(&mut unsettled)?;
            let second = second?;
            self.account_summary(&second)?;
            reply = second;
        }
        if reply.text.trim().is_empty() {
            let instead = if reply.tool_calls.is_empty() {
                match reply.reasoning.is_empty() {
                    true => "returned an empty summary".to_string(),
                    false => format!(
                        "only reasoned, {} characters, and wrote no summary",
                        reply.reasoning.chars().count()
                    ),
                }
            } else {
                let names: Vec<&str> = reply
                    .tool_calls
                    .iter()
                    .map(|call| call.name.as_str())
                    .collect();
                format!("called {} instead of writing a summary", names.join(", "))
            };
            self.session.record(
                &json!({"type": "warn", "message": format!("Compaction: the model {instead}, though asked twice.")}),
            )?;
            bail!(
                "the model {instead}, though asked twice, so the conversation was left as it was"
            );
        }

        let tail_from = tail_start(&self.messages, self.tail_budget(limit));
        let (old, tail) = self
            .messages
            .split_at(tail_from.unwrap_or(self.messages.len()));
        let mut kept = Vec::new();
        let mut size = 0;
        for prompt in crate::session::user_prompts(old).into_iter().rev() {
            size += prompt.chars().count().min(KEPT_PROMPT_CHARS);
            if size > KEPT_PROMPTS_CHARS && !kept.is_empty() {
                break;
            }
            kept.push(prompt);
        }
        kept.reverse();
        let requests: String = kept
            .iter()
            .map(|prompt| {
                let saved = cut_at(prompt).and_then(|_| tools::spill(&self.ctx, "request", prompt));
                format!(
                    "<request>\n{}\n</request>\n",
                    kept_prompt(prompt, saved.as_deref())
                )
            })
            .collect();
        let goes_on = if tail.is_empty() {
            "Continue from where it left off; don't redo finished work."
        } else {
            "The last steps before the compaction follow this message as they were: continue from where they leave off, and don't redo finished work."
        };
        let summary = format!(
            "{mark} to save space. Below are the user's requests so far, word for word, and a summary of the work. {goes_on}</system-reminder>\n\n<user-requests>\n{requests}</user-requests>\n\n<summary>\n{}\n</summary>",
            reply.text.trim(),
            mark = crate::session::COMPACTED_MARK,
        );
        let kept_chars = summary.chars().count();
        let kept_messages = tail.len();
        let mut messages = vec![
            self.messages[0].clone(),
            json!({"role": "user", "content": summary}),
        ];
        let strip_thinking = crate::llm::drops_signed_thinking(&self.client.model.model);
        messages.extend(
            tail.iter()
                .map(|message| without_bound_thinking(message, strip_thinking)),
        );
        self.session.record(&json!({
            "type": "compaction",
            "cause": {"context": context, "suffix": suffix, "limit": limit, "reserve": reserve, "kept_chars": kept_chars, "kept_messages": kept_messages},
            "messages": messages,

            "todos": self.todos,


            "floor": estimate_tokens(&messages),
        }))?;
        self.messages = Rc::new(messages);

        self.plan_announced = false;
        self.swarm_announced = false;
        self.swarm_cap.set(0);
        self.concise_announced = false;
        self.skydive_announced = false;
        self.orchestrate_announced = false;
        self.goal_announced = None;
        self.model_announced = None;
        self.peers_announced.clear();

        self.repeats.clear();
        self.near_repeats.clear();
        self.instructions.forget_told();
        self.share();
        self.after_compaction(limit);
        if let Some(note) = self.held_state_note() {
            self.push(json!({"role": "user", "content": note}))?;
        }

        if self.depth > 0 && self.controls.plan.get() {
            self.push(json!({"role": "user", "content": super::subagent::CHILD_PLAN_ON}))?;
            self.plan_announced = true;
        }

        if self.depth > 0 && !self.pair_exec {
            self.push(json!({"role": "user", "content": super::subagent::CHILD_REMINDER}))?;
        }
        (self.sink)(Event::Notice("Compacted.".into()));
        Ok(())
    }

    fn account_summary(&mut self, reply: &Reply) -> Result<()> {
        self.stats.requests += 1;
        self.account(
            &reply.usage,
            None,
            None,
            None,
            reply.reasoning_kept(),
            reasoning_evidence(reply),
        )
    }

    fn tail_budget(&self, limit: u64) -> u64 {
        let whole = estimate_tokens(self.messages.get(1..).unwrap_or_default());
        let cap = match limit {
            0 => KEPT_TAIL_TOKENS,
            limit => KEPT_TAIL_TOKENS.min(limit / 10),
        };
        cap.min(whole / 4)
    }

    pub(super) fn after_compaction(&mut self, limit: u64) {
        self.pending_prompt = None;
        self.stats.context = 0;
        self.accounted_messages = self.messages.len();
        self.compact_floor = estimate_tokens(&self.messages);
        if limit > 0 && self.compact_floor > limit {
            let floor = self.compact_floor;
            (self.sink)(Event::Notice(format!(
                "Compacted, but the system prompt and kept requests alone exceed compact_at (about {floor} of {limit} tokens), so it can't shrink the conversation further."
            )));
        }
    }
}

pub(super) const SUMMARY_NOT_RUN: &str = "Not run: this request asks for the summary as text. Write the summary now, without calling any tool.";

pub(super) const EMPTY_SUMMARY: &str = "<system-reminder>Your reply to the summary request was empty. Write the summary now, as plain text in your reply, without calling any tool.</system-reminder>";

pub(super) fn summary_follow_up(request: &[Value], reply: &Reply) -> Vec<Value> {
    let calls: Vec<(String, ToolCall)> = reply
        .tool_calls
        .iter()
        .enumerate()
        .map(|(n, call)| {
            let id = if call.id.is_empty() {
                format!("call_{}", n + 1)
            } else {
                call.id.clone()
            };
            (id, call.clone())
        })
        .collect();
    let mut again = request.to_vec();
    again.push(super::request::assistant_message(reply, &calls));
    if calls.is_empty() {
        again.push(json!({"role": "user", "content": EMPTY_SUMMARY}));
    } else {
        let mut output = tools::Output::error(SUMMARY_NOT_RUN);
        dispatch::neutralize_in_place(&mut output.text);
        for (id, _) in &calls {
            again.push(json!({"role": "tool", "tool_call_id": id, "content": output.text}));
        }
    }
    again
}

pub(super) fn reduced(messages: &[Value]) -> Vec<Value> {
    let recent_from = messages.len().saturating_sub(REDUCED_RECENT_MESSAGES);
    messages
        .iter()
        .enumerate()
        .map(|(index, original)| {
            let mut message = original.clone();
            let role = message["role"].as_str().unwrap_or_default().to_string();
            if role == "system" {
                return message;
            }
            if role == "tool" {
                if let Some(text) = message["content"]
                    .as_str()
                    .filter(|t| t.len() > REDUCED_RESULT_CHARS)
                {
                    message["content"] = format!(
                        "{}\n[… cut to fit the context window]",
                        truncate(text, REDUCED_RESULT_CHARS)
                    )
                    .into();
                }
                return message;
            }
            if let Some(parts) = message.get_mut("content").and_then(Value::as_array_mut) {
                parts.retain(|part| part["type"] != "image_url");
            }
            if index >= recent_from {
                return message;
            }
            let protected_user = role == "user"
                && message["content"].as_str().is_some_and(|text| {
                    text.starts_with(crate::session::COMPACTED_MARK)
                        || text.contains("<system-reminder>")
                });
            if matches!(role.as_str(), "assistant" | "user") && !protected_user {
                match message.get_mut("content") {
                    Some(Value::String(text)) => reduce_text(text, REDUCED_TEXT_CHARS),
                    Some(Value::Array(parts)) => {
                        for part in parts {
                            if let Some(text) = part.get("text").and_then(Value::as_str) {
                                let text = text.to_string();
                                part["text"] = cut_middle(&text, REDUCED_TEXT_CHARS).into();
                            }
                        }
                    }
                    _ => {}
                }
            }
            if role == "assistant" {
                let reasoning_size = crate::llm::REASONING_KEYS
                    .iter()
                    .map(|key| message.get(*key).map_or(0, |value| value.to_string().len()))
                    .sum::<usize>()
                    + message
                        .get("reasoning_items")
                        .map_or(0, |value| value.to_string().len());
                if reasoning_size > REDUCED_REASONING_CHARS {
                    let object = message.as_object_mut().expect("a message is an object");
                    for key in crate::llm::REASONING_KEYS {
                        object.remove(key);
                    }
                    object.remove("reasoning_items");
                }
            }
            message
        })
        .collect()
}

fn reduce_text(text: &mut String, limit: usize) {
    if text.len() > limit {
        *text = cut_middle(text, limit);
    }
}

fn cut_middle(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_string();
    }
    const MARK: &str = "\n[… middle cut for reduced compaction …]\n";
    let budget = limit.saturating_sub(MARK.len());
    let head = truncate(text, budget * 3 / 4);
    let tail_len = budget - head.len();
    let mut start = text.len() - tail_len;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    format!("{head}{MARK}{}", &text[start..])
}

pub(super) const COMPACT_INSTRUCTION: &str = "<system-reminder>The conversation is about to be compacted to save space. Write a summary that lets you continue the work without the earlier messages. Don't call tools. Use these sections:
## Goal
What the user wants, with their constraints and preferences.
## Progress
What is done and what is in progress.
## Decisions
Choices made and why.
## Files
Files read or changed, and what changed in each.
## Next steps
Exactly what to do next.
Be specific: names, paths, commands, error messages. A request shown as `/name …` ran that skill, whose text isn't kept: load it again with the `skill` tool if the work still needs it. Keep the whole summary under about 1,500 tokens: the newest state matters more than the history, and command transcripts don't belong in it. Write in the user's language.</system-reminder>";
