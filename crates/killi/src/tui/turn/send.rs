//! What a message sent while the agent works does: it queues, it interrupts, or it runs now.

use super::super::*;
use super::{aside_question, take_sent};

impl App {
    /// Hands `sent` to the driving pair's mentor as an interjection, shown as `shown` and
    /// interrupting the turn in flight so the replan starts at once. Shown directly, not
    /// through the queue: the queue pairs each entry with a message the session's own
    /// agent takes, and the pair takes these instead.
    fn pair_interject(&mut self, sent: String, images: Vec<Image>, shown: &str) {
        if let Some(ctl) = self.pair_ctl.clone() {
            ctl.interject.borrow_mut().push_back((sent, images));
        }
        self.pair_interrupt = true;
        self.flush_partial();
        self.end_thinking();
        self.commit_prompt(shown);
    }

    /// Enter while the agent works: a /btw question or a command runs now, a `!` shell
    /// command runs now, a skill queues its expanded prompt, anything else is queued for
    /// the agent's next step. While a pair drives, a typed message or a skill interjects to
    /// the mentor instead, and interrupts the turn in flight so the replan starts at once.
    pub(in crate::tui) fn send_busy(&mut self) {
        if self.shell_while_busy() {
            return;
        }
        if let Some(question) = aside_question(self.editor.text()) {
            self.aside_asked = Some(question);
            self.editor.take();
            return;
        }
        if let Some(command) = self.editor.text().trim().strip_prefix('/') {
            let (name, arg) = command
                .split_once(char::is_whitespace)
                .unwrap_or((command, ""));
            let (name, arg) = (name.to_string(), arg.trim().to_string());
            if !is_command(&name)
                && let Some(prompt) = self.skills.invocation(&name, &arg)
            {
                // A skill sent while the agent works queues like a typed message: the queue
                // shows `/name arg` as typed, the agent gets the skill's expanded prompt.
                let sent = match mention::attachment(&self.cwd, &arg) {
                    Some(files) => format!("{prompt}\n\n{files}"),
                    None => prompt,
                };
                let (text, images) = self.editor.take_with_images();
                let shown = text.trim().to_string();
                if shown.is_empty() {
                    return;
                }
                if self.pair_ctl.is_some() && self.pair_driving {
                    self.pair_interject(sent, images, &shown);
                    return;
                }
                self.controls.steer.borrow_mut().push_back((sent, images));
                self.queued.push(shown);
                return;
            }
            if self.command_while_busy(&name, &arg) {
                self.editor.take();
            }
            return;
        }
        let (text, images) = self.editor.take_with_images();
        if text.trim().is_empty() {
            return;
        }
        if self.pair_ctl.is_some() && self.pair_driving {
            self.pair_interject(mention::expand(&self.cwd, &text), images, &text);
            return;
        }
        self.controls
            .steer
            .borrow_mut()
            .push_back((mention::expand(&self.cwd, &text), images));
        self.queued.push(text);
    }

    /// The queued messages Ctrl+S sends now, as the next prompt: the typed text with the images
    /// pasted beside it. `@` files are expanded once, when the prompt is sent.
    pub(in crate::tui) fn send_now_prompt(&mut self) -> Option<(String, Vec<Image>)> {
        let steered: Vec<Steered> = self.controls.steer.borrow_mut().drain(..).collect();
        let sent = std::mem::take(&mut self.queued);
        if sent.is_empty() {
            return None;
        }
        let images = steered
            .into_iter()
            .flat_map(|(_, images)| images)
            .filter(|image| sent.iter().any(|text| text.contains(&image.label)))
            .collect();
        Some((sent.join("\n\n"), images))
    }

    /// Moves the queued messages the agent has taken into the conversation from the live area
    /// to the scrollback, so the queue shows only what Ctrl+S can still send.
    pub(in crate::tui) fn show_sent(&mut self) {
        let sent = take_sent(&mut self.queued, self.controls.steer.borrow().len());
        if sent.is_empty() {
            return;
        }
        self.flush_partial();
        self.end_thinking();
        for text in sent {
            self.commit_prompt(&text);
        }
    }

    /// A command sent while the agent works: one in `BUSY_COMMANDS` runs now, the others wait
    /// for the turn to end. False when it didn't run.
    pub(in crate::tui) fn command_while_busy(&mut self, name: &str, arg: &str) -> bool {
        if matches!(name, "effort" | "thinking") {
            if arg.trim().is_empty() {
                self.editor.clear();
                self.editor.insert("/effort ");
                return false;
            }
            self.effort_after_turn(arg);
            return true;
        }
        // No picker opens during a turn: the prompt keeps `/mode ` or `/verbosity `, where the
        // menu offers them.
        if matches!(name, "mode" | "verbosity") && arg.trim().is_empty() {
            self.editor.clear();
            self.editor.insert(&format!("/{name} "));
            return false;
        }
        let ran = self.run_local(name, arg);
        if !ran {
            self.notice(&format!("/{name} runs when the agent is idle: wait for this turn to finish, or press Esc. / lists what runs now."));
        }
        ran
    }

    /// /effort while the agent works: the running turn holds the agent, so the pick is kept and
    /// `read_input` applies it as soon as the turn ends. A bare /effort never reaches here:
    /// `command_while_busy` leaves it in the prompt, where the menu offers the levels.
    fn effort_after_turn(&mut self, arg: &str) {
        let efforts: Vec<&str> = self
            .effort_choices
            .iter()
            .map(|item| item.value.as_str())
            .collect();
        match effort_named(&self.status.model, &efforts, arg) {
            Ok(effort) => {
                self.notice(&format!(
                    "Thinking effort {effort} starts when this turn ends."
                ));
                self.effort_later = Some(effort);
            }
            Err(reason) => self.error(&reason),
        }
    }
}
