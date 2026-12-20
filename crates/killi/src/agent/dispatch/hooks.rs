use super::*;

impl Agent {
    pub(in crate::agent) async fn hook(
        &self,
        event: &str,
        tool: Option<&str>,
        payload: Value,
    ) -> crate::hooks::Outcome {
        if self.settings.hooks.is_empty() {
            return crate::hooks::Outcome::default();
        }
        let outcome = self
            .settings
            .hooks
            .run(event, tool, &self.ctx.cwd, &self.session.id, payload)
            .await;
        for command in &outcome.failures {
            if self.hook_notified.borrow_mut().insert(command.clone()) {
                (self.sink)(Event::Notice(format!(
                    "Hook `{command}` timed out or failed to start, so it was skipped."
                )));
            }
        }
        outcome
    }

    /// Runs the `SessionEnd` hooks once, when the session's work is done. Sessions that never
    /// started (no turn ran, so no `SessionStart`) run none: there is nothing to close out, and
    /// neither does a peer task, which runs inside a session that goes on.
    pub async fn session_end(&self, reason: &str) {
        if self.session_started && !self.settings.peer_task {
            self.hook("SessionEnd", None, json!({"reason": reason}))
                .await;
        }
    }

    pub(in crate::agent) fn tool_start(&self, id: &str, name: &str, summary: &str) {
        (self.sink)(Event::ToolStart {
            id: id.into(),
            name: name.into(),
            summary: summary.into(),
        });
    }

    /// Runs a call's PostToolUse hooks over its raw result, then makes the result what history
    /// stores: the tool's text neutralized, and what the hooks say after it as killi's own
    /// reminder, which stays real. The note's own text is neutralized like the tool's, so a tag
    /// it quotes stays text.
    pub(in crate::agent) async fn post_hook(
        &self,
        name: &str,
        args: &Value,
        output: &mut tools::Output,
    ) {
        let note = self.hook_note(name, args, &output.text).await;
        neutralize_in_place(&mut output.text);
        if let Some(note) = note {
            output.text.push_str(&note);
        }
    }

    /// What a call's PostToolUse hooks say about its raw result, as the reminder to append once
    /// the result is neutralized, with the note neutralized as well.
    pub(in crate::agent) async fn hook_note(
        &self,
        name: &str,
        args: &Value,
        text: &str,
    ) -> Option<String> {
        let after = self
            .hook(
                "PostToolUse",
                Some(name),
                tool_payload(name, args, Some(text)),
            )
            .await;
        after
            .block
            .or_else(|| (!after.context.is_empty()).then(|| after.context.join("\n")))
            .map(|note| {
                format!(
                    "\n\n<system-reminder>A hook says: {}</system-reminder>",
                    neutralize_reminder_tags(&note)
                )
            })
    }
}
