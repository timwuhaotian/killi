use super::*;

use super::calls::neutralized;

impl Agent {
    /// Reports and records a call's result straight from a tool, neutralized first. Returns
    /// true when the repeat breaker trips. `same_as` is the previous result's hash for a call
    /// the repeat breaker refused to run again, so it counts as the same result instead of
    /// breaking the streak.
    pub(in crate::agent) fn finish_call(
        &mut self,
        id: &str,
        call: &ToolCall,
        output: tools::Output,
        took: Duration,
        same_as: Option<u64>,
    ) -> Result<bool> {
        self.record_call(id, call, output, took, same_as, true)
    }

    /// Reports and records a result already as history stores it, from `execute`,
    /// `run_subagents` or `run_swarm`: neutralized, with what hooks say after it.
    pub(super) fn finish_stored_call(
        &mut self,
        id: &str,
        call: &ToolCall,
        output: tools::Output,
        took: Duration,
    ) -> Result<bool> {
        self.record_call(id, call, output, took, None, false)
    }

    pub(super) fn record_call(
        &mut self,
        id: &str,
        call: &ToolCall,
        mut output: tools::Output,
        took: Duration,
        same_as: Option<u64>,
        raw: bool,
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
        if raw {
            output = neutralized(output);
        }
        if output.text.len() > MAX_RESULT_BYTES {
            output.text = self.shorten(&output.text);
        }
        let result = same_as.unwrap_or_else(|| hash_text(&output.text));
        if same_as.is_none()
            && !parallel_read(call)
            && !matches!(
                self.route(&call.name),
                tools::route::Route::TodoWrite
                    | tools::route::Route::Later
                    | tools::route::Route::Advisor
            )
        {
            // Calls that can change external state invalidate observations, even on error:
            // a command or subagent may have changed files before failing.
            let is_bash = self.route(&call.name) == tools::route::Route::Bash;
            self.repeats.retain(|key, _| {
                let kind = key & REPEAT_KIND_MASK;
                kind != REPEAT_READ && (is_bash || kind != REPEAT_BASH)
            });
            self.near_repeats.forget_reads();
        }
        // Near-duplicates: lines read again, or a search or command run again with only its
        // output retuned. A successful write or edit may have changed what the target holds,
        // so it clears the count and reading after it is verification, not churn.
        let near_warning = if matches!(
            self.route(&call.name),
            tools::route::Route::Write | tools::route::Route::Edit
        ) && !output.is_error
        {
            self.near_repeats.clear();
            false
        } else {
            self.near_repeats.note(call, &output)
        };
        let key = repeat_key(call, result);
        // A blocked repeat keeps the tail of the earlier result, so a further repeat still
        // points at the hint that should have changed the call.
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
        self.push_meta(
            json!({"role": "tool", "tool_call_id": id, "content": output.text}),
            Some(meta),
        )?;
        self.partial_agents.remove(id);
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
        // A call the breaker refused to run again is close to a loop: one "Not run again"
        // result is the chance to change the call or reply, and sending it again after that
        // stops the turn instead of burning the requests up to REPEAT_STOP. Calls that ran
        // (same_as is None) get the full warning run-up before the turn stops.
        let limit = if same_as.is_some() {
            REPEAT_BLOCK_STOP_AFTER
        } else {
            REPEAT_STOP
        };
        Ok(same && count >= limit)
    }

    /// An identical call that has already returned the same result twice is not run again:
    /// re-running it cannot get anything new, and the model must change the call or reply in
    /// text instead of looping. Returns the previous result's hash (so `finish_call` counts
    /// this call as the same result) and the output to record. Waits on background tasks and
    /// `advisor` calls are never blocked: their key already carries the result.
    pub(in crate::agent) fn repeat_block(&self, call: &ToolCall) -> Option<(u64, tools::Output)> {
        if answer_keyed(call) {
            return None;
        }
        let repeat = self.repeats.get(&hash_call(call))?;
        if repeat.count < REPEAT_BLOCK_AFTER || !repeat.same {
            return None;
        }
        let output = tools::Output::ok(format!(
            "Not run again: this exact `{}` call was already made {} times and returned the same result each time. The previous result ended with:\n{}\n\nChange the call (different arguments or another tool) or reply in text instead of repeating it.",
            call.name, repeat.count, repeat.tail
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

/// The end of a tool result, enough for a blocked repeat to point at its continuation hint.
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
