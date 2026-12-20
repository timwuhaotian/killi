//! What the turn prints: the prompt, the held text, the thoughts and the details.

use super::super::*;

impl App {
    /// Prints what the user typed as their message block.
    pub(in crate::tui) fn commit_prompt(&mut self, prompt: &str) {
        self.idle_mark = None;
        self.commit(String::new());
        let prompt = prompt.to_string();
        self.emit(Line::block(move |width| prompt_rows(&prompt, width)));
        self.commit(String::new());
        self.last_kind = Kind::None;
    }

    /// Prints a resumed session's conversation into the scrollback, as it read when it ran.
    /// The caller loads the log once and replays from its report, so resuming parses once.
    pub(in crate::tui) fn replay_items(&mut self, items: Vec<Replayed>) {
        for shown in items {
            match shown {
                Replayed::Note(text) => self.notice(&text),
                Replayed::Prompt(prompt) => {
                    let shown: Vec<&str> = prompt.lines().take(REPLAY_PROMPT_ROWS).collect();
                    self.commit_prompt(&shown.join("\n"));
                    let more = prompt.lines().count().saturating_sub(shown.len());
                    if more > 0 {
                        self.notice(&format!(
                            "… {more} more line{}",
                            if more == 1 { "" } else { "s" }
                        ));
                    }
                }
                Replayed::Text(text) => {
                    self.on_agent(Event::Text(text));
                    self.flush_partial();
                }
                Replayed::Tool {
                    name,
                    summary,
                    output,
                    is_error,
                    brief,
                } => {
                    self.on_agent(Event::ToolStart {
                        id: "replay".into(),
                        name,
                        summary,
                    });
                    self.on_agent(Event::ToolEnd {
                        id: "replay".into(),
                        is_error,
                        brief,
                        display: None,
                        output,
                    });
                }
            }
        }
        self.commit(String::new());
        self.last_kind = Kind::None;
    }

    /// Prints the streamed line still being held and lays out the table it held back, ending
    /// the message so the next one starts with fresh Markdown state. True when text was held.
    pub(in crate::tui) fn flush_partial(&mut self) -> bool {
        self.held_blank = false;
        let tail = self.stream.finish();
        if !tail.is_empty() {
            self.partial.push_str(&tail);
        }
        let mut flushed = false;
        if !self.partial.trim().is_empty() {
            let line = std::mem::take(&mut self.partial);
            let styled = self.markdown.parts(&line);
            flushed = true;
            self.commit_parts(styled);
        }
        self.partial.clear();
        let table = self.markdown.end_message();
        flushed |= !table.is_empty();
        self.commit_parts(table);
        self.release_asides(true);
        flushed
    }

    /// Ends a thought: one dim line when it took a while, with the full text behind Ctrl+O.
    pub(in crate::tui) fn end_thinking(&mut self) {
        if let Some((started, mut text)) = self.thinking.take() {
            text.push_str(&self.reasoning.finish());
            let seconds = started.elapsed().as_secs_f32();
            let took = clock(started.elapsed());
            self.push_detail("Thinking".into(), text.clone());
            if seconds < 2.0 {
                return;
            }
            let first = first_sentence(&text);
            let gist = if first.is_empty() {
                String::new()
            } else {
                format!(": {first}")
            };
            let line = format!("{DIM}∴ Thought for {took}{gist}{RESET}");
            self.begin(Kind::Tool);
            self.emit(Line::Fit(line));
        }
    }

    pub(in crate::tui) fn show_detail(&mut self) {
        if self.details.is_empty() {
            self.notice("Nothing to expand yet.");
            return;
        }
        let back = self.detail_back % self.details.len();
        let (title, body) = self.details[self.details.len() - 1 - back].clone();
        self.detail_back = back + 1;
        let place = if self.details.len() > 1 {
            format!(" ({}/{})", back + 1, self.details.len())
        } else {
            String::new()
        };
        self.begin(Kind::Note);
        self.commit(format!("{DIM}── {title}{place} ──{RESET}"));
        let lines: Vec<&str> = body.lines().collect();
        for line in lines.iter().take(400) {
            self.commit(format!("{DIM}{line}{RESET}"));
        }
        if lines.len() > 400 {
            self.commit(format!("{DIM}… {} more lines{RESET}", lines.len() - 400));
        }
        self.commit(String::new());
    }
}
