//! The slash and `@` menus: what the prompt offers as it is typed.

use super::super::*;
use super::swarm_choices;

/// What `/mode ` offers: every reply mode.
fn mode_choices() -> Vec<Item> {
    Mode::ALL
        .into_iter()
        .map(|mode| Item {
            value: mode.name().into(),
            description: mode.about().into(),
        })
        .collect()
}

fn verbosity_choices() -> Vec<Item> {
    Verbosity::ALL
        .into_iter()
        .map(|verbosity| Item {
            value: verbosity.name().into(),
            description: verbosity.about().into(),
        })
        .collect()
}

impl App {
    /// Keys for the slash and `@` menus: ↑↓ choose; Tab or Enter runs a command at the start of
    /// the prompt, completes a skill, a later command or a path and fills in an argument; Esc
    /// closes it (the `/` or `@` is then plain text). None lets the key through.
    pub(in crate::tui) fn on_key_menu(
        &mut self,
        key: KeyEvent,
        menu: &Suggestions,
    ) -> Option<Idle> {
        let count = menu.items.len();
        let selected = self.menu_selected.min(count - 1);
        match key.code {
            KeyCode::Up => self.menu_selected = (selected + count - 1) % count,
            KeyCode::Down => self.menu_selected = (selected + 1) % count,
            KeyCode::Esc => self.menu_closed = Some(self.editor.text().to_string()),
            KeyCode::Tab | KeyCode::Enter if !newline_key(&key) => {
                self.choose(menu, selected);
                if runs_at_once(menu, selected) {
                    return Some(self.submit());
                }
            }
            _ => return None,
        }
        Some(Idle::Continue)
    }

    fn choose(&mut self, menu: &Suggestions, index: usize) {
        let value = &menu.items[index].value;
        let with = match menu.fill {
            Fill::Command => format!("/{value} "),
            Fill::Argument => value.clone(),
            Fill::File if value.ends_with('/') => format!("@{}", mention::escape(value)),
            Fill::File => format!("@{} ", mention::escape(value)),
        };
        self.editor.replace_before(menu.start, &with);
    }

    /// The slash or `@` menu for the prompt as typed. While the agent works the slash menu
    /// offers only the commands that run then plus every skill (its prompt queues for the
    /// agent's next step), typed at the start of the prompt, and /effort's choices; files are
    /// offered as ever.
    pub(in crate::tui) fn suggestions(&mut self) -> Option<Suggestions> {
        if self.picker.is_some() || self.asking.is_some() || self.editor.browsing() {
            return None;
        }
        if self.menu_closed.as_deref() == Some(self.editor.text()) {
            return None;
        }
        if self.files.is_some() {
            let before = self.editor.before_cursor().to_string();
            if let Some((cached, listed, menu)) = &self.file_menu_cache
                && *cached == before
                && *listed == self.files_gen
            {
                return menu.clone();
            }
            let menu = self
                .files
                .as_ref()
                .and_then(|files| menu::files(&before, files));
            self.file_menu_cache = Some((before, self.files_gen, menu.clone()));
            if let Some(menu) = menu {
                return Some(menu);
            }
        }
        if self.busy.is_some() {
            let entries: Vec<Entry> = self
                .entries
                .iter()
                .filter(|e| BUSY_COMMANDS.contains(&e.name.as_str()) || !is_command(&e.name))
                .cloned()
                .collect();
            return menu::suggest(
                self.editor.before_cursor(),
                &entries,
                |command| match command {
                    "effort" | "thinking" => self.effort_choices.clone(),
                    "swarm" => swarm_choices(),
                    "mode" => mode_choices(),
                    "verbosity" => verbosity_choices(),
                    _ => Vec::new(),
                },
            )
            .filter(|menu| menu.fill != Fill::Command || menu.start == 0);
        }
        menu::suggest(
            self.editor.before_cursor(),
            &self.entries,
            |command| match command {
                "model" => self.model_choices.clone(),
                "effort" | "thinking" => self.effort_choices.clone(),
                "theme" => self.theme_choices.clone(),
                "swarm" => swarm_choices(),
                "mode" => mode_choices(),
                "verbosity" => verbosity_choices(),
                _ => Vec::new(),
            },
        )
    }

    /// Starts the menu's selection over when the text changes: on the first item, or on the
    /// current model or effort when it offers those.
    pub(in crate::tui) fn sync_menu(&mut self) {
        if self.editor.text() == self.menu_text {
            return;
        }
        self.menu_text = self.editor.text().to_string();
        let (model, thinking, skin) = (
            self.status.model_alias.clone(),
            self.status.thinking.clone(),
            text::skin_name(),
        );
        let current =
            |item: &Item| item.value == model || item.value == thinking || item.value == skin;
        self.menu_selected = self
            .suggestions()
            .filter(|m| m.fill == Fill::Argument)
            .and_then(|m| m.items.iter().position(current))
            .unwrap_or(0);
    }

    /// Reads the workspace's paths when the cursor is in an `@` word and forgets them when it
    /// isn't, so the list is as fresh as the `@` and costs nothing between them.
    pub(in crate::tui) fn sync_files(&mut self) {
        let before = self.editor.before_cursor();
        let word = before.rsplit(char::is_whitespace).next().unwrap_or(before);
        match (word.starts_with('@'), self.files.is_some()) {
            (true, false) => {
                self.files = Some(mention::list(&self.cwd));
                self.files_gen += 1;
            }
            (false, true) => {
                self.files = None;
                self.files_gen += 1;
            }
            _ => {}
        }
    }
}
