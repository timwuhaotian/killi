use super::*;

use crate::agent::dispatch::skipped_for_message;

impl Agent {
    pub(in crate::agent) async fn background_output(
        &mut self,
        id: u32,
        args: &Value,
    ) -> tools::Output {
        let wait = tools::uint(args, "wait").unwrap_or(0).min(300);
        let deadline = Instant::now() + Duration::from_secs(wait);
        let mut interrupted = false;
        let mut other = None;
        loop {
            if self.background_ended(id) || Instant::now() >= deadline {
                break;
            }
            if self.pending_steer() {
                interrupted = true;
                break;
            }
            other = self.ended_other(id);
            if other.is_some() {
                break;
            }
            tokio::time::sleep(POLL).await;
        }
        if self.background_ended(id) {
            let text = self.report_text(id);
            let failed = self
                .controls
                .background
                .borrow()
                .tasks
                .get(&id)
                .is_some_and(|task| !matches!(task.report, Some((_, false))));
            let delivered = self
                .controls
                .background
                .borrow()
                .tasks
                .get(&id)
                .is_some_and(|task| task.delivered);
            self.mark_delivered(id);
            let text = if delivered {
                format!("{text}\n[You already had this report.]")
            } else {
                text
            };
            return if failed {
                tools::Output::error(text)
            } else {
                tools::Output::ok(text)
            }
            .brief(format!("task {id} ended"));
        }
        let registry = self.controls.background.borrow();
        let Some(task) = registry.tasks.get(&id) else {
            return tools::Output::error(format!("No background task {id}."));
        };
        let mut text = match task.state {
            BgState::Queued => format!(
                "Task {id} (“{}”) is waiting for a free slot ({}s): {MAX_BACKGROUND} background subagents run at once.",
                task.label,
                task.secs()
            ),
            _ => {
                let members = if task.members > 1 {
                    format!(
                        "{} of {} subagents done, ",
                        task.finished_members, task.members
                    )
                } else {
                    String::new()
                };
                let last = task
                    .last
                    .as_deref()
                    .map(|last| format!("; last: {}", truncate(last, 100)))
                    .unwrap_or_default();
                format!(
                    "Task {id} (“{}”) is still running ({}s; {members}{} tool calls so far{last}).",
                    task.label,
                    task.secs(),
                    task.calls
                )
            }
        };
        if interrupted {
            text.push_str("\n[Stopped waiting: a message from the user is waiting. Read it first; reply to it, then task_output with `wait` picks the wait up again.]");
        } else if let Some(other) = other {
            text.push_str(&format!(
                "\n[Stopped waiting: background task {other} ended, and its report follows.]"
            ));
        } else if wait > 0 && task.state != BgState::Queued {
            text.push_str("\n[Its report comes to you by itself when it ends, and starts a turn of its own if you are idle then. Rather than waiting again, tell the user what is still running and end your turn.]");
        }
        tools::Output::ok(text).brief(format!("task {id} running"))
    }

    pub(in crate::agent) fn unanswered_wait(
        &self,
        call: &ToolCall,
        args: &Value,
    ) -> Option<tools::Output> {
        if call.name != "task_output" || tools::uint(args, "wait").unwrap_or(0) == 0 {
            return None;
        }
        let reply_at = self
            .messages
            .iter()
            .rposition(|message| message["role"] == "assistant")?;
        let reply = &self.messages[reply_at];
        let at = self.messages[..=reply_at]
            .iter()
            .rposition(|message| message["role"] == "tool" && !skipped_for_message(message))?;
        let text = self.messages[at]["content"].as_str().unwrap_or_default();
        let in_reply = |id: &str| {
            reply["tool_calls"]
                .as_array()
                .is_some_and(|calls| calls.iter().any(|made| made["id"] == id))
        };
        let stopped = text.contains(STOPPED_FOR_MESSAGE)
            && !in_reply(
                self.messages[at]["tool_call_id"]
                    .as_str()
                    .unwrap_or_default(),
            )
            && self.messages[at + 1..reply_at]
                .iter()
                .any(|message| message["role"] == "user")
            && !reply["content"]
                .as_str()
                .is_some_and(|text| !text.trim().is_empty());

        let refused_again = text.contains(UNANSWERED_MESSAGE) && in_reply(&call.id);
        (stopped || refused_again).then(|| {
            tools::Output::error(format!(
                "{UNANSWERED_MESSAGE} Reply to it in text first; then task_output with `wait` picks the wait up again.]"
            ))
            .brief("not waited: the user's message is unanswered".to_string())
        })
    }

    fn ended_other(&self, id: u32) -> Option<u32> {
        self.controls
            .background
            .borrow()
            .tasks
            .iter()
            .find(|(other, task)| **other != id && task.ended() && !task.delivered)
            .map(|(other, _)| *other)
    }

    fn background_ended(&self, id: u32) -> bool {
        self.controls
            .background
            .borrow()
            .tasks
            .get(&id)
            .is_none_or(BgTask::ended)
    }
}
