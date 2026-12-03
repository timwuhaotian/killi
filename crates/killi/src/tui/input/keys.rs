//! The keys: what each one does while the agent waits, while a question is open, and
//! while the prompt is being written.

use super::super::*;

/// Shift+Enter, Alt+Enter and Ctrl+Enter insert a line break instead of sending.
pub(in crate::tui) fn newline_key(key: &KeyEvent) -> bool {
    key.code == KeyCode::Enter
        && key
            .modifiers
            .intersects(KeyModifiers::SHIFT | KeyModifiers::ALT | KeyModifiers::CONTROL)
}

impl App {
    pub(in crate::tui) async fn on_key_idle(&mut self, event: TermEvent) -> Idle {
        let key = match event {
            TermEvent::Paste(text) => {
                self.paste(&text).await;
                return Idle::Continue;
            }
            TermEvent::Resize(columns, rows) => {
                self.resize(columns, rows);
                return Idle::Continue;
            }
            TermEvent::Mouse(mouse) => {
                self.on_mouse(mouse);
                return Idle::Continue;
            }
            TermEvent::Key(key) if key.kind != KeyEventKind::Release => {
                self.clear_selection();
                if !self.page_key(&key) {
                    self.history.follow();
                }
                key
            }
            _ => return Idle::Continue,
        };
        if self.picker.is_some() {
            return self.on_key_picker(key);
        }
        if self.asking.is_some() {
            self.on_key_asking(key);
            // An answer to one of killi's own questions (/provider's key, the last step of
            // /web-search-config) is applied at once, not with the next message.
            return self.next_input.take().map_or(Idle::Continue, Idle::Input);
        }
        if let Some(menu) = self.suggestions()
            && let Some(idle) = self.on_key_menu(key, &menu)
        {
            return idle;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('c') if ctrl && self.editor.selection().is_some() => {
                self.copy_selection();
                self.editor.deselect();
            }
            KeyCode::Char('c') if ctrl => {
                if !self.editor.is_empty() {
                    self.editor.clear();
                } else if self
                    .exit_armed
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
                {
                    return Idle::Exit;
                } else {
                    // Armed, not printed: the live area shows it until it lapses, so the
                    // transcript keeps only what was done.
                    self.exit_armed = Some(Instant::now());
                }
            }
            KeyCode::Char('d') if ctrl && self.editor.is_empty() => return Idle::Exit,
            KeyCode::Char('v') if ctrl => self.paste_clipboard_image().await,
            KeyCode::Enter if !newline_key(&key) => {
                if self.editor.at_end() && self.editor.text().ends_with('\\') {
                    self.editor.backspace();
                    self.editor.insert("\n");
                    return Idle::Continue;
                }
                return self.submit();
            }
            _ => self.edit_key(key),
        }
        Idle::Continue
    }

    /// PageUp and PageDown scroll the conversation by a page, fullscreen mode only, so inline
    /// mode leaves them to the terminal. False for every other key, which goes back to
    /// following the conversation.
    pub(in crate::tui) fn page_key(&mut self, key: &KeyEvent) -> bool {
        if !self.fullscreen {
            return false;
        }
        let page = self.view_rows.saturating_sub(2).max(1) as isize;
        match key.code {
            KeyCode::PageUp => self.scroll(-page),
            KeyCode::PageDown => self.scroll(page),
            _ => return false,
        }
        true
    }

    /// Sends the prompt: a command when it starts with `/`, else a message to the model.
    pub(in crate::tui) fn submit(&mut self) -> Idle {
        let (text, images) = self.editor.take_with_images();
        match submission(text, images) {
            Some(input) => Idle::Input(input),
            None => Idle::Continue,
        }
    }

    pub(in crate::tui) fn on_key_asking(&mut self, key: KeyEvent) -> bool {
        // ←/→ walk this turn's questions while one waits: back over the answered ones,
        // forward again to the waiting one. Typing keeps the arrows for the text.
        let navigable = self
            .asking
            .as_ref()
            .is_some_and(|a| !a.internal && !a.question.plan)
            && !self.ask_past.is_empty();
        if navigable && self.editor.is_empty() {
            match key.code {
                KeyCode::Left => {
                    self.ask_view = Some(match self.ask_view {
                        None => self.ask_past.len() - 1,
                        Some(view) => view.saturating_sub(1),
                    });
                    return false;
                }
                KeyCode::Right if self.ask_view.is_some() => {
                    let view = self.ask_view.expect("viewing an answered question");
                    self.ask_view = if view + 1 >= self.ask_past.len() {
                        None
                    } else {
                        Some(view + 1)
                    };
                    return false;
                }
                _ => {}
            }
        }
        if self.ask_view.is_some() {
            return self.on_key_past(key);
        }
        let asking = self.asking.as_mut().expect("a question is open");
        let count = asking.question.options.len();
        match key.code {
            KeyCode::Tab if self.editor.is_empty() => self.answer(None),
            KeyCode::Up if self.editor.is_empty() => {
                asking.selected = asking.selected.saturating_sub(1)
            }
            KeyCode::Down if self.editor.is_empty() => {
                asking.selected = (asking.selected + 1).min(count.saturating_sub(1))
            }
            KeyCode::Char(c)
                if self.editor.is_empty()
                    && c.is_ascii_digit()
                    && (1..=count).contains(&(c as usize - '0' as usize)) =>
            {
                asking.selected = c as usize - '1' as usize;
                self.answer(None);
            }
            KeyCode::Esc => {
                let asking = self.asking.take().expect("a question is open");
                if asking.internal {
                    self.search = None;
                    self.image = None;
                    self.provider = None;
                } else {
                    report(TermState::Working, "");
                }
                // A correction with no answer to ride on goes with the dismissal, or it is lost.
                let note = std::mem::take(&mut self.ask_corrections);
                for line in &note {
                    self.commit(format!("  {FIN}↳{RESET} {line}"));
                }
                self.ask_past.clear();
                self.ask_view = None;
                asking.question.dismiss(&note);
                self.commit(format!("{DIM}  (dismissed){RESET}"));
            }
            KeyCode::Char('c')
                if key.modifiers.contains(KeyModifiers::CONTROL) && !self.editor.is_empty() =>
            {
                self.editor.clear()
            }
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => return true,
            KeyCode::Enter if !newline_key(&key) => {
                let secret = self
                    .asking
                    .as_ref()
                    .is_some_and(|asking| asking.internal && asking.secret);
                let typed = if secret {
                    self.editor.take_quiet()
                } else {
                    self.editor.take()
                };
                self.answer(Some(typed).filter(|t| !t.trim().is_empty()));
            }
            _ => self.edit_key(key),
        }
        false
    }

    /// Keys while an answered question is on screen instead of the waiting one: choosing
    /// confirms the change and returns to the waiting question; Esc just returns.
    fn on_key_past(&mut self, key: KeyEvent) -> bool {
        let view = self.ask_view.expect("viewing an answered question");
        let count = self.ask_past[view].options.len();
        match key.code {
            KeyCode::Up if self.editor.is_empty() => {
                self.ask_past[view].selected = self.ask_past[view].selected.saturating_sub(1)
            }
            KeyCode::Down if self.editor.is_empty() => {
                self.ask_past[view].selected =
                    (self.ask_past[view].selected + 1).min(count.saturating_sub(1))
            }
            KeyCode::Char(c)
                if self.editor.is_empty()
                    && c.is_ascii_digit()
                    && (1..=count).contains(&(c as usize - '0' as usize)) =>
            {
                self.ask_past[view].selected = c as usize - '1' as usize;
                self.confirm_past(None);
            }
            KeyCode::Tab if self.editor.is_empty() => self.confirm_past(None),
            KeyCode::Esc => self.ask_view = None,
            KeyCode::Char('c')
                if key.modifiers.contains(KeyModifiers::CONTROL) && !self.editor.is_empty() =>
            {
                self.editor.clear()
            }
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => return true,
            KeyCode::Enter if !newline_key(&key) => {
                let typed = self.editor.take();
                self.confirm_past(Some(typed).filter(|t| !t.trim().is_empty()));
            }
            _ => self.edit_key(key),
        }
        false
    }

    /// Records a revisited answer that changed as a correction for the model, and goes
    /// back to the waiting question. An unchanged answer records nothing.
    fn confirm_past(&mut self, typed: Option<String>) {
        let view = self.ask_view.take().expect("viewing an answered question");
        let past = &mut self.ask_past[view];
        let answer =
            typed.unwrap_or_else(|| past.options.get(past.selected).cloned().unwrap_or_default());
        if let Some(at) = past.options.iter().position(|option| *option == answer) {
            past.selected = at;
        }
        if answer != past.answer {
            let old = std::mem::replace(&mut past.answer, answer.clone());
            self.ask_corrections.push(format!(
                "Corrected an earlier answer to “{}”: now “{answer}” (was “{old}”)",
                first_line(&past.text, 60)
            ));
        }
    }

    fn answer(&mut self, typed: Option<String>) {
        let asking = self.asking.take().expect("a question is open");
        let answer = typed.unwrap_or_else(|| {
            asking
                .question
                .options
                .get(asking.selected)
                .cloned()
                .unwrap_or_default()
        });
        if asking.internal {
            if let Some(flow) = self.provider.take() {
                return self.provider_answer(flow, &answer);
            }
            if self.image.is_some() {
                return self.image_answer(&answer, asking.secret);
            }
            return self.search_answer(&answer, asking.secret);
        }
        report(TermState::Working, "");
        if !asking.question.plan {
            let selected = asking
                .question
                .options
                .iter()
                .position(|option| *option == answer)
                .unwrap_or(asking.selected);
            self.ask_past.push(PastAsk {
                text: asking.question.text.clone(),
                options: asking.question.options.clone(),
                selected,
                answer: answer.clone(),
            });
        }
        let note = std::mem::take(&mut self.ask_corrections);
        for line in &note {
            self.commit(format!("  {FIN}↳{RESET} {line}"));
        }
        self.commit(format!("  {FIN}↳{RESET} {}", text::sanitize(&answer)));
        let payload = if note.is_empty() {
            answer
        } else {
            format!("{}\nAnswer to this question: {answer}", note.join("\n"))
        };
        let _ = asking.question.reply.send(payload);
    }

    /// Keys that edit the prompt, the same whether or not the agent works.
    pub(in crate::tui) fn edit_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        // Cmd, which only terminals that pass it on report.
        let cmd = key.modifiers.contains(KeyModifiers::SUPER);
        if self.fill_suggestion(&key) {
            return;
        }
        let e = &mut self.editor;
        match key.code {
            KeyCode::Char('a') if cmd => e.select_all(),
            KeyCode::Char('c') if cmd => self.copy_selection(),
            KeyCode::Char('x') if cmd => {
                if let Some(cut) = e.cut() {
                    copy_to_clipboard(&cut);
                }
            }
            KeyCode::Enter => e.insert("\n"),
            KeyCode::Char('j') if ctrl => e.insert("\n"),
            KeyCode::Char('a') if ctrl => e.home(),
            KeyCode::Char('e') if ctrl => e.end(),
            KeyCode::Char('u') if ctrl => e.kill_to_start(),
            KeyCode::Char('k') if ctrl => e.kill_to_end(),
            KeyCode::Char('w') if ctrl => e.delete_word(),
            KeyCode::Char('b') if alt => e.word_left(),
            KeyCode::Char('f') if alt => e.word_right(),
            KeyCode::Char('o') if ctrl => self.show_detail(),
            KeyCode::Char('l') if ctrl && self.fullscreen => {
                self.history.follow();
                self.shown.clear();
            }
            KeyCode::Char('l') if ctrl => {
                let _ = execute!(self.out, Clear(ClearType::All), MoveTo(0, 0));
                self.cursor_row = 0;
                self.shown.clear();
                self.since_banner = None;
                self.content_rows = 0;
            }
            KeyCode::Char(c) if !ctrl && !cmd => e.insert(c.encode_utf8(&mut [0; 4])),
            KeyCode::Backspace if alt => e.delete_word(),
            KeyCode::Backspace => e.backspace(),
            KeyCode::Delete => e.delete(),
            KeyCode::Left if shift && (alt || ctrl) => e.select(Editor::word_left),
            KeyCode::Right if shift && (alt || ctrl) => e.select(Editor::word_right),
            KeyCode::Left if shift => e.select(Editor::left),
            KeyCode::Right if shift => e.select(Editor::right),
            KeyCode::Home if shift => e.select(Editor::home),
            KeyCode::End if shift => e.select(Editor::end),
            KeyCode::Up if shift => e.select(Editor::up_within),
            KeyCode::Down if shift => e.select(Editor::down_within),
            KeyCode::Left if alt || ctrl => e.word_left(),
            KeyCode::Right if alt || ctrl => e.word_right(),
            KeyCode::Left => e.left(),
            KeyCode::Right => e.right(),
            KeyCode::Home => e.home(),
            KeyCode::End => e.end(),
            KeyCode::Up => e.up(),
            KeyCode::Down => e.down(),
            KeyCode::BackTab => self.toggle_plan(),
            KeyCode::Tab => self.complete_command(),
            _ => {}
        }
    }

    /// Copies the prompt's selected text, if any, to the clipboard.
    pub(in crate::tui) fn copy_selection(&self) {
        if let Some(text) = self.editor.selected_text() {
            copy_to_clipboard(text);
        }
    }

    fn complete_command(&mut self) {
        let text = self.editor.text().to_string();
        let Some(partial) = text
            .strip_prefix('/')
            .filter(|p| !p.contains(char::is_whitespace))
        else {
            return;
        };
        if let Some(name) = COMMANDS
            .iter()
            .map(|c| c.name)
            .find(|name| name.starts_with(partial))
        {
            self.editor.clear();
            self.editor.insert(&format!("/{name} "));
        }
    }
}
