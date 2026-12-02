//! The keys that act while the agent works.

use super::super::*;

impl App {
    /// Keys while the agent works. Returns true to interrupt it.
    pub(in crate::tui) async fn on_key_busy(&mut self, event: TermEvent) -> bool {
        let key = match event {
            TermEvent::Paste(text) => {
                self.paste(&text).await;
                return false;
            }
            TermEvent::Resize(columns, rows) => {
                self.resize(columns, rows);
                return false;
            }
            TermEvent::Mouse(mouse) => {
                self.on_mouse(mouse);
                return false;
            }
            TermEvent::Key(key) if key.kind != KeyEventKind::Release => {
                self.clear_selection();
                if !self.page_key(&key) {
                    self.history.follow();
                }
                key
            }
            _ => return false,
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if self.asking.is_some() {
            return self.on_key_asking(key);
        }
        if let Some(menu) = self.suggestions()
            && let Some(idle) = self.on_key_menu(key, &menu)
        {
            if let Idle::Input(Input::Command(name, arg, _)) = idle {
                self.command_while_busy(&name, &arg);
            }
            return self.take_pair_interrupt();
        }
        if ctrl && key.code == KeyCode::Char('v') {
            self.paste_clipboard_image().await;
            return false;
        }
        match key.code {
            KeyCode::Esc => return true,
            KeyCode::Char('c') if ctrl && self.editor.selection().is_some() => {
                self.copy_selection();
                self.editor.deselect();
            }
            KeyCode::Char('c') if ctrl && !self.editor.is_empty() => self.editor.clear(),
            KeyCode::Char('c') if ctrl => return true,
            KeyCode::Enter if !newline_key(&key) => {
                self.send_busy();
                return self.take_pair_interrupt();
            }
            KeyCode::Char('s') if ctrl => {
                self.send_busy();
                if self.take_pair_interrupt() {
                    return true;
                }
                if self.swarm.is_some()
                    && !self.controls.steer.borrow().is_empty()
                    && !self.swarm_send_armed
                {
                    self.swarm_send_armed = true;
                    self.notice("Swarm running: it moves to the background and your message is read at once. Ctrl+S again stops the turn now.");
                    return false;
                }
                self.send_now = !self.controls.steer.borrow().is_empty();
                return self.send_now;
            }
            _ => self.edit_key(key),
        }
        false
    }

    /// An interrupt a typed message or /pair stop armed for the driving pair, if one drives.
    /// Anywhere else the arm is dropped: the interjection waits for the pair's resume.
    pub(in crate::tui) fn take_pair_interrupt(&mut self) -> bool {
        std::mem::take(&mut self.pair_interrupt) && self.pair_driving
    }
}
