use super::*;

pub(super) const STEP_LIMIT_NOT_RUN: &str = "Not run: the turn reached its step limit.";

pub(super) fn step_limit_note(cap: u32) -> String {
    format!(
        "<system-reminder>You reached this turn's step limit ({cap} requests). Don't call tools: reply now with what's done, what's left, and what the user must know.</system-reminder>"
    )
}

impl Agent {
    pub fn step_limit(&self) -> (Option<u32>, &'static str) {
        if self.depth == 0 && self.controls.interactive {
            (self.settings.max_steps_interactive, "max_steps_interactive")
        } else {
            (self.settings.max_steps, "max_steps")
        }
    }

    pub(super) fn ask_to_wrap_up(&mut self, cap: u32) -> Result<()> {
        (self.sink)(Event::Notice(format!(
            "The turn reached its step limit ({cap} requests). Asked the agent to wrap up."
        )));
        self.push(json!({"role": "user", "content": step_limit_note(cap)}))
    }

    pub(super) async fn end_wrap_up(
        &mut self,
        calls: &[(String, ToolCall)],
        hook_active: bool,
    ) -> Result<()> {
        for (id, _) in calls {
            self.push(json!({"role": "tool", "tool_call_id": id, "content": STEP_LIMIT_NOT_RUN}))?;
        }
        self.hook(
            self.stop_event(),
            None,
            json!({"stop_hook_active": hook_active}),
        )
        .await;
        Ok(())
    }

    pub(super) fn stop_event(&self) -> &'static str {
        if self.depth == 0 && !self.settings.peer_task {
            "Stop"
        } else {
            "SubagentStop"
        }
    }
}
