use super::orchestrator::Stage;
use super::*;

pub(super) const ADVISOR_NOTE: &str = "<system-reminder>You are now the advisor, not the agent: a stronger model that the agent working in this conversation consulted with its `advisor` call. You can't run tools, so answer in text only. Read the whole conversation, then advise the agent on what to do next: anything it misread or missed in the request, a better approach if there is one, risks and edge cases, and what to check before calling the work done. Be concrete, rank your points by importance and keep them brief. If the current approach is sound, say so in a line. Address the agent, not the user.</system-reminder>";

const ASKING: &str = "This is the call consulting you; your reply becomes its result.";

const NOT_RUN: &str = "Not run yet: it comes after the advisor call.";

pub(super) fn marked_request(history: &[Value]) -> Vec<Value> {
    let mut request = history.to_vec();
    let names: HashMap<&str, &str> = history
        .iter()
        .rev()
        .find(|m| m["role"] == "assistant")
        .and_then(|m| m["tool_calls"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|c| Some((c["id"].as_str()?, c["function"]["name"].as_str()?)))
        .collect();
    for id in unanswered(history) {
        let content = if names.get(id.as_str()) == Some(&"advisor") {
            ASKING
        } else {
            NOT_RUN
        };
        request.push(json!({"role": "tool", "tool_call_id": id, "content": content}));
    }
    request
}

pub(super) fn advisor_request(history: &[Value]) -> Vec<Value> {
    let mut request = marked_request(history);
    request.push(json!({"role": "user", "content": ADVISOR_NOTE}));
    request
}

pub(super) fn text_problem(reply: &Reply) -> Option<String> {
    if !reply.text.trim().is_empty() {
        return None;
    }
    let ended = reply
        .finish_reason
        .as_deref()
        .map_or_else(String::new, |reason| {
            format!(" with finish reason `{reason}`")
        });
    let what = if reply.finish_reason.as_deref() == Some("length") {
        "output limit reached before any text"
    } else if !reply.tool_calls.is_empty() {
        "tool call instead of text"
    } else if reply.reasoning_kept() {
        "reasoning-only response"
    } else {
        "empty response"
    };
    Some(format!(
        "{what}{ended} ({} output tokens, {} reasoning)",
        reply.usage.completion, reply.usage.reasoning
    ))
}

fn advisor_log_reason(reason: &str) -> String {
    let mut text = reason.split_whitespace().collect::<Vec<_>>().join(" ");
    for marker in ["bearer ", "api_key=", "apikey=", "access_token="] {
        loop {
            let lower = text.to_ascii_lowercase();
            let Some(at) = lower.find(marker) else { break };
            let start = at + marker.len();
            let len = text[start..]
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+' | b'/' | b'='))
                .count();
            if len == 0 {
                break;
            }
            text.replace_range(start..start + len, "[redacted]");
        }
    }
    crate::llm::truncate(&text, 500).to_string()
}

pub(super) fn advice_output(alias: &str, text: &str) -> tools::Output {
    let advice = text.trim();
    if advice.is_empty() {
        return tools::Output::error(format!(
            "The advisor ({alias}) sent no advice. Carry on without it."
        ));
    }
    let mut output = tools::Output::ok(format!(
        "Advice from {alias}, a stronger model that read this conversation:\n\n{advice}"
    ))
    .brief(format!(
        "{alias} · {}",
        tools::count(advice.lines().count(), "line")
    ));
    output.display = Some(advice.to_string());
    output
}

impl Agent {
    pub fn set_advisor(&mut self, client: Client) {
        self.advisor = Some(Rc::new(client));
    }

    pub fn clear_advisor(&mut self) {
        self.advisor = None;
    }

    pub fn has_advisor_tool(&self) -> bool {
        self.tools
            .iter()
            .any(|tool| tool["function"]["name"] == "advisor")
    }

    pub(super) async fn consult_advisor(&mut self) -> tools::Output {
        if self.depth > 0 {
            return tools::Output::error(
                "Only the main session consults the advisor. Do the assigned work yourself and report open questions to your parent.",
            );
        }
        let Some(advisor) = self.advisor.clone() else {
            return tools::Output::error(
                "No advisor is available to this session now; the user can set one with /advisor. Carry on without it.",
            );
        };
        let alias = advisor.model.alias.clone();
        if let Some(window) = advisor.model.context_window
            && self.stats.context > window
        {
            return tools::Output::error(format!(
                "This conversation (~{} tokens) is larger than the advisor {alias}'s context window ({window}). Carry on without it.",
                self.stats.context
            ));
        }
        let request = advisor_request(&self.messages);
        let started = Instant::now();
        let sink = self.sink.clone();
        let mut on_delta = |delta: Delta| {
            if let Delta::Retry {
                attempt,
                wait,
                reason,
            } = delta
            {
                sink(Event::Sub {
                    label: "advisor".to_string(),
                    slot: None,
                    event: Box::new(Event::Retry {
                        attempt,
                        wait,
                        reason: reason.to_string(),
                    }),
                });
            }
        };
        if let Some(budget) = &self.budget
            && let Err(reason) = budget.admit_request()
        {
            return tools::Output::error(format!(
                "The advisor ({alias}) was not called: {reason}. Carry on without it."
            ));
        }
        let tools = if advisor.model.capabilities.tool_use {
            self.tools.as_slice()
        } else {
            &[]
        };
        let reply = advisor
            .complete_text(&request, tools, &self.cache_key, &mut on_delta)
            .await;
        let took = started.elapsed();
        match reply {
            Ok(reply) => {
                let problem = text_problem(&reply);
                self.account_advisor(
                    Stage::Tool,
                    &alias,
                    Some(&reply.usage),
                    took,
                    problem.as_deref(),
                );
                match problem {
                    Some(problem) => tools::Output::error(format!(
                        "The advisor ({alias}) couldn't answer: {problem}. Carry on without it."
                    )),
                    None => advice_output(&alias, &reply.text),
                }
            }
            Err(error) => {
                let reason = format!("{error:#}");
                self.account_advisor(Stage::Tool, &alias, None, took, Some(&reason));
                tools::Output::error(format!(
                    "The advisor ({alias}) couldn't answer: {reason}. Carry on without it."
                ))
            }
        }
    }

    pub(super) fn account_advisor(
        &mut self,
        stage: Stage,
        alias: &str,
        usage: Option<&Usage>,
        took: Duration,
        error: Option<&str>,
    ) {
        if let Some(usage) = usage {
            if let Some(budget) = &self.budget {
                budget.settle(usage);
            }
            let total = &mut self.stats.usage;
            total.prompt += usage.prompt;
            total.cached += usage.cached;
            total.completion += usage.completion;
            total.reasoning += usage.reasoning;
            (self.sink)(Event::Sub {
                label: "advisor".to_string(),
                slot: None,
                event: Box::new(Event::Usage(usage.clone())),
            });
        }
        let usage = usage.cloned().unwrap_or_default();
        let mut record = json!({
            "type": "advisor",
            "stage": stage.as_str(),
            "model": alias,
            "prompt": usage.prompt,
            "cached": usage.cache_reported.then_some(usage.cached),
            "completion": usage.completion,
            "reasoning": usage.reasoning,
            "ms": millis(took),
            "is_error": error.is_some(),
        });
        if let Some(reason) = error.map(advisor_log_reason)
            && let Some(map) = record.as_object_mut()
        {
            map.insert("error".into(), Value::String(reason));
        }
        if let Err(error) = self.session.record(&record) {
            (self.sink)(Event::Notice(format!(
                "Could not log the advisor's usage: {error:#}"
            )));
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
