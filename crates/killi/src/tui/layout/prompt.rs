//! The prompt's own rows: the placeholder it shows, and the slash menu.

use super::super::*;

impl App {
    /// What the empty prompt shows: the suggestion the model gave, or what the prompt takes.
    /// Nothing once something is typed or while a picker or a question waits, since those say
    /// it themselves.
    pub(super) fn placeholder(&self) -> Option<String> {
        if !self.editor.is_empty() || self.picker.is_some() || self.asking.is_some() {
            return None;
        }
        if let Some(suggestion) = self.ghost() {
            return Some(format!(
                "{FAINT}{suggestion}{RESET}{DIM} · Tab or → fills it{RESET}"
            ));
        }
        if self.completing() {
            return Some(self.completing_island());
        }
        Some(format!(
            "{FAINT}{}{RESET}",
            placeholder(self.busy.is_some())
        ))
    }

    /// The slash or `@` menu, `visible` items at a time around the selection, and a line of keys.
    pub(super) fn menu_rows(&self, menu: &Suggestions, visible: usize) -> Vec<String> {
        let count = menu.items.len();
        let selected = self.menu_selected.min(count - 1);
        let (lead, column) = match menu.fill {
            Fill::Command => ("/", 32),
            Fill::Argument => ("", 32),
            Fill::File => ("@", self.width),
        };
        let names: Vec<String> = menu
            .items
            .iter()
            .map(|i| format!("{lead}{}", i.value))
            .collect();
        let options: Vec<(&str, &str)> = names
            .iter()
            .zip(&menu.items)
            .map(|(name, item)| (name.as_str(), item.description.as_str()))
            .collect();
        let mut rows = choice_rows(&options, selected, visible, self.width, column);
        let position = if count > visible {
            format!("{}/{count}", selected + 1)
        } else {
            String::new()
        };
        let enter = match (menu.fill, runs_at_once(menu, selected)) {
            (Fill::Command, true) => "runs",
            (Fill::Command, false) => "completes",
            (Fill::Argument, _) => "fills in",
            (Fill::File, _) => "inserts",
        };
        let hints = [
            (1, position),
            (4, "↑↓ choose".into()),
            (5, format!("Tab or Enter {enter}")),
            (3, "Esc closes".into()),
        ];
        rows.push(hint_row(&hints, self.width));
        rows
    }
}
