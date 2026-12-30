use super::advisor::{marked_request, text_problem};
use super::*;

const PLAN_NOTE: &str = "<system-reminder>You are now the orchestrator, not the agent: a stronger model that hands the agent in this conversation its next task and watches the result. You can't run tools, so answer in text only. Read the whole conversation, then tell the agent what to do now: the steps in order, what to check before calling the work done, and anything it misread or missed in the request. Be concrete, rank the steps by importance and keep them brief. If the request needs no work, say so in a line. Address the agent, not the user.</system-reminder>";

const REVIEW_NOTE: &str = "<system-reminder>You are now the orchestrator, not the agent: a stronger model that reviews the work the agent in this conversation just did. You can't run tools, so answer in text only. Read the whole conversation and judge where the work stands: anything misread or missed in the request, wrong or risky results, and what to verify before calling it done. If the work is complete and correct, reply with exactly DONE and nothing else. Otherwise reply with the next task for the agent in a few concrete lines, addressing the agent and not the user.</system-reminder>";

pub(super) const MAX_REVIEWS: u32 = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Stage {
    Plan,
    Review,
    Tool,
}

impl Stage {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Plan => "plan",
            Self::Review => "review",
            Self::Tool => "tool",
        }
    }
}

fn done(text: &str) -> bool {
    text.trim()
        .trim_end_matches(['.', '!', '。', '！', ' '])
        .eq_ignore_ascii_case("done")
}

struct ReviewedTurn<'a> {
    agent: &'a mut Agent,
    sink: Sink,
}

impl Drop for ReviewedTurn<'_> {
    fn drop(&mut self) {
        self.agent.sink = self.sink.clone();
    }
}

impl Agent {
    pub(super) fn orchestrator_client(&self) -> Option<&Rc<Client>> {
        if self.depth > 0
            || self.settings.peer_task
            || !self.settings.orchestrator
            || self.controls.skydive.get().is_some()
        {
            return None;
        }
        self.advisor.as_ref()
    }

    pub(super) async fn run_reviewed(
        &mut self,
        user: &str,
        images: &[Image],
    ) -> Result<(String, Stop)> {
        let sink = self.sink.clone();
        let progress: Sink = Rc::new(move |event| {
            if !matches!(event, Event::Text(_) | Event::Settled) {
                sink(event);
            }
        });
        let sink = std::mem::replace(&mut self.sink, progress);
        let turn = ReviewedTurn { agent: self, sink };
        let (text, stop) = turn.agent.run_bounded(user, images, true).await?;
        if !text.is_empty() {
            (turn.sink)(Event::Text(text.clone()));
            (turn.sink)(Event::Settled);
        }
        Ok((text, stop))
    }

    pub(super) async fn orchestrate(&mut self, stage: Stage) -> Option<String> {
        let advisor = self.orchestrator_client()?.clone();
        let alias = advisor.model.alias.clone();
        if let Some(window) = advisor.model.context_window
            && self.stats.context > window
        {
            self.drop_orchestrator(&alias, "the conversation outgrew its context window");
            return None;
        }
        let mut request = marked_request(&self.messages);
        if !advisor.model.capabilities.image_in && crate::llm::has_new_image(&request) {
            return None;
        }
        if let Some(budget) = &self.budget
            && budget.admit_request().is_err()
        {
            return None;
        }
        request.push(json!({"role": "user", "content": match stage {
            Stage::Plan => PLAN_NOTE,
            Stage::Review => REVIEW_NOTE,
            Stage::Tool => unreachable!("the advisor tool consults through consult_advisor"),
        }}));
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
                    label: "orchestrator".to_string(),
                    slot: None,
                    event: Box::new(Event::Retry {
                        attempt,
                        wait,
                        reason: reason.to_string(),
                    }),
                });
            }
        };
        let tools = if advisor.model.capabilities.tool_use {
            self.tools.as_slice()
        } else {
            &[]
        };
        let reply = advisor
            .complete_text(&request, tools, &self.cache_key, &mut on_delta)
            .await;
        let took = started.elapsed();
        let text = match reply {
            Ok(reply) => {
                let text = reply.text.trim().to_string();
                let problem = text_problem(&reply);
                self.account_advisor(stage, &alias, Some(&reply.usage), took, problem.as_deref());
                if let Some(problem) = problem {
                    self.drop_orchestrator(&alias, &problem);
                    return None;
                }
                text
            }
            Err(error) => {
                let reason = format!("{error:#}");
                self.account_advisor(stage, &alias, None, took, Some(&reason));
                self.drop_orchestrator(&alias, &reason);
                return None;
            }
        };
        if stage == Stage::Review && done(&text) {
            return None;
        }
        (self.sink)(Event::Advice {
            stage: match stage {
                Stage::Plan => "Plan",
                Stage::Review => "Review",
                Stage::Tool => "Consult",
            },
            alias: alias.clone(),
            text: text.clone(),
            took,
        });
        let revision = if stage == Stage::Review {
            " When you finish, give the user a complete corrected answer that replaces your previous draft, not just the changes."
        } else {
            ""
        };
        Some(format!(
            "<system-reminder>From the orchestrator ({alias}), a stronger model that read this conversation and can't run tools. Follow it where it fits the user's request; you still decide.{revision}\n\n{}</system-reminder>",
            neutralize_reminder_tags(&text)
        ))
    }

    fn drop_orchestrator(&mut self, alias: &str, reason: &str) {
        self.advisor = None;
        (self.sink)(Event::Notice(format!(
            "The orchestrator ({alias}) is unavailable: {reason}. This session goes on without it; /advisor sets it again."
        )));
    }
}

#[cfg(test)]
mod tests;
