use super::*;

use super::calls::neutralized;

const REFUSED: &str = "Not run again: the last two runs of this exact";
const GUARDED: &str = "Not run again: this exact call already caused a repeat stop. Use the earlier results or take a different approach.";

impl Agent {
    pub(in crate::agent) fn guard_repeat(&mut self, call: &ToolCall, warn_first: bool) {
        self.repeats.insert(
            hash_call(call),
            Repeat {
                guarded: true,
                count: if warn_first {
                    REPEAT_BLOCK_AFTER
                } else {
                    REPEAT_BLOCK_STOP_AFTER - 1
                },
                ..Repeat::default()
            },
        );
    }

    pub(in crate::agent) fn resume_repeat(&mut self) -> bool {
        let Some(stop) = self
            .messages
            .iter()
            .rposition(super::super::turn::is_repeat_stopped)
        else {
            return false;
        };
        if self.messages[stop + 1..]
            .iter()
            .any(|message| message["role"] == "assistant")
        {
            return false;
        }
        let history = &self.messages[..stop];
        let Some(at) = history.iter().rposition(|m| m["role"] == "assistant") else {
            return false;
        };
        let Some(calls) = history[at]["tool_calls"].as_array() else {
            return false;
        };
        let results = &history[at + 1..];
        let stopped = self.messages[stop]["content"].as_str().unwrap_or_default();
        let recorded = calls.iter().position(|call| {
            let function = &call["function"];
            let (Some(name), Some(arguments)) =
                (function["name"].as_str(), function["arguments"].as_str())
            else {
                return false;
            };
            let call = ToolCall {
                name: name.into(),
                arguments: arguments.into(),
                ..ToolCall::default()
            };
            super::super::turn::repeat_stopped(&call) == stopped
        });
        let blocked = results
            .iter()
            .find(|m| m["role"] == "tool" && m["content"] == GUARDED)
            .or_else(|| {
                results.iter().rev().find(|m| {
                    m["role"] == "tool"
                        && m["content"]
                            .as_str()
                            .is_some_and(|text| text.starts_with(REFUSED))
                })
            });
        let index = recorded
            .or_else(|| match blocked {
                Some(blocked) => calls
                    .iter()
                    .position(|call| call["id"] == blocked["tool_call_id"]),
                None => None,
            })
            .unwrap_or(0);
        let Some(call) = calls.get(index) else {
            return false;
        };
        let function = &call["function"];
        let (Some(name), Some(arguments)) =
            (function["name"].as_str(), function["arguments"].as_str())
        else {
            return false;
        };
        let call = ToolCall {
            name: name.into(),
            arguments: arguments.into(),
            ..ToolCall::default()
        };
        self.guard_repeat(&call, true);
        true
    }

    pub(in crate::agent) fn reasoning_streak(&mut self, reply: &Reply) -> u32 {
        const MIN_CHARS: usize = 1000;
        let eligible = reply.tool_calls.iter().any(|call| !answer_keyed(call))
            && reply.reasoning.trim().chars().nth(MIN_CHARS - 1).is_some();
        self.near_repeats
            .note_reasoning(eligible.then(|| hash_text(&reply.reasoning)))
    }

    pub(in crate::agent) fn finish_call(
        &mut self,
        id: &str,
        call: &ToolCall,
        output: tools::Output,
        took: Duration,
        same_as: Option<u64>,
    ) -> Result<bool> {
        self.record_call(id, call, output, took, same_as, None)
    }

    pub(in crate::agent) fn finish_stored_call(
        &mut self,
        id: &str,
        call: &ToolCall,
        output: tools::Output,
        took: Duration,
        batch: &Batch,
    ) -> Result<bool> {
        self.record_call(id, call, output, took, None, Some(batch))
    }

    pub(super) fn record_call(
        &mut self,
        id: &str,
        call: &ToolCall,
        mut output: tools::Output,
        took: Duration,
        same_as: Option<u64>,
        batch: Option<&Batch>,
    ) -> Result<bool> {
        if self
            .partial_swarm
            .as_ref()
            .is_some_and(|partial| partial.id == id)
        {
            self.partial_swarm = None;
        }
        if self.route(&call.name) == tools::route::Route::TodoWrite && !output.is_error {
            self.calls_since_todo = 0;
        } else {
            self.calls_since_todo += 1;
        }
        (self.sink)(Event::ToolEnd {
            id: id.into(),
            is_error: output.is_error,
            brief: output.brief.clone(),
            display: output.display.take(),
            output: output.text.clone(),
        });
        if batch.is_none() {
            output = neutralized(output);
        }
        if output.text.len() > MAX_RESULT_BYTES {
            output.text = self.shorten(&output.text);
        }
        let result = same_as.unwrap_or_else(|| {
            let screen = batch.and_then(|b| b.screen.as_deref());
            hash_text(screen.unwrap_or(&output.text))
        });
        let edited = matches!(
            self.route(&call.name),
            tools::route::Route::Write | tools::route::Route::Edit
        ) && !output.is_error;
        if same_as.is_none()
            && !parallel_read(call)
            && !matches!(
                self.route(&call.name),
                tools::route::Route::TodoWrite
                    | tools::route::Route::Later
                    | tools::route::Route::Advisor
            )
        {
            let is_bash = self.route(&call.name) == tools::route::Route::Bash;
            self.repeats.retain(|key, repeat| {
                let kind = key & REPEAT_KIND_MASK;
                repeat.guarded || (kind != REPEAT_READ && (is_bash || kind != REPEAT_BASH))
            });
            self.near_repeats.forget_reads();
        }

        let near_warning = if same_as.is_some() {
            false
        } else if edited {
            self.near_repeats.clear();
            false
        } else {
            self.near_repeats.note(call, &output)
        };
        let key = if same_as.is_some()
            && self
                .repeats
                .get(&hash_call(call))
                .is_some_and(|repeat| repeat.guarded)
        {
            hash_call(call)
        } else {
            repeat_key(call, result)
        };

        let tail = if same_as.is_some() {
            self.repeats
                .get(&key)
                .map(|r| r.tail.clone())
                .unwrap_or_default()
        } else {
            tail_of(&output.text)
        };
        let (count, same) = self.repeats.entry(key).or_default().note(result, &tail);
        let meta = json!({"name": call.name, "is_error": output.is_error, "brief": output.brief, "ms": millis(took)});
        self.push_with_reports(
            json!({"role": "tool", "tool_call_id": id, "content": output.text}),
            Some(meta),
            output.background_report.as_slice(),
        )?;
        self.partial_agents.remove(id);
        if same_as.is_some() {
            if count >= REPEAT_BLOCK_STOP_AFTER {
                return Ok(true);
            }
            self.push(json!({"role": "user", "content": "<system-reminder>Do not repeat the blocked call. Use the earlier result to answer, or try a different approach if something is still missing.</system-reminder>"}))?;
            return Ok(false);
        }
        if REPEAT_WARNINGS.contains(&count) {
            let same_part = if same {
                let brief = if output.brief.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", output.brief)
                };
                format!(
                    "and got the same result each time{brief}. Repeating it won't change the result; change the call or reply in text."
                )
            } else {
                "and its result changed, so this is a repetition warning, not a stale-result loop."
                    .to_string()
            };
            self.push(json!({"role": "user", "content": format!(
                "<system-reminder>You have made this exact {} call {count} times {same_part}</system-reminder>",
                call.name
            )}))?;
        }
        if near_warning {
            let note = match call.name.as_str() {
                "bash" => format!(
                    "<system-reminder>You have run this same bash command {NEAR_BASH_WARN_AT} times in this turn, differing only in output filters (tail/grep/head) or redirects. When an earlier run's output was too long to show, its full output was saved to a file named in the result; read that file instead of running the command again.</system-reminder>"
                ),
                "read" => format!(
                    "<system-reminder>You have read lines of this file that you had already read in this turn {NEAR_REPEAT_WARN_AT} times, with nothing changed in between. The earlier results are still above; work from them instead of reading the same lines again. Reading other lines is fine.</system-reminder>"
                ),
                name => format!(
                    "<system-reminder>You have run this same {name} search {NEAR_REPEAT_WARN_AT} times in this turn, differing only in context, limit or output options. The earlier results are still above; work from them instead of running it again. Searching for something else is fine.</system-reminder>"
                ),
            };
            self.push(json!({"role": "user", "content": note}))?;
        }

        Ok(same && count >= REPEAT_STOP)
    }

    pub(in crate::agent) fn repeat_block(&self, call: &ToolCall) -> Option<(u64, tools::Output)> {
        let repeat = self.repeats.get(&hash_call(call))?;
        if repeat.guarded {
            return Some((
                repeat.result,
                tools::Output::ok(GUARDED).brief(format!("not run: repeated {}", call.name)),
            ));
        }
        if answer_keyed(call) {
            return None;
        }
        if repeat.count < REPEAT_BLOCK_AFTER || !repeat.same {
            return None;
        }
        let output = tools::Output::ok(format!(
            "{REFUSED} `{}` call returned the same result. It ended with:\n{}",
            call.name, repeat.tail
        ))
        .brief(format!("not run: repeated {}", call.name));
        Some((repeat.result, output))
    }
}

fn hash_text(text: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

fn tail_of(text: &str) -> String {
    const TAIL_CHARS: usize = 300;
    let tail: String = text
        .chars()
        .rev()
        .take(TAIL_CHARS)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if tail.chars().count() == text.chars().count() {
        tail
    } else {
        format!("…{tail}")
    }
}
