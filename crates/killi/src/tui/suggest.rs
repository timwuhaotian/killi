use super::*;

pub(super) const COMPLETE_PAUSE: Duration = Duration::from_millis(1000);

impl App {
    pub(super) fn ghost(&self) -> Option<&str> {
        if self.busy.is_some()
            || self.asking.is_some()
            || self.picker.is_some()
            || !self.editor.at_end()
        {
            return None;
        }
        let rest = self
            .suggestion
            .as_deref()?
            .strip_prefix(self.editor.text())?;
        (!rest.is_empty()).then_some(rest)
    }

    pub(super) fn completing(&self) -> bool {
        self.suggesting.is_some()
            && self.busy.is_none()
            && self.asking.is_none()
            && self.picker.is_none()
            && self.editor.at_end()
            && self.ghost().is_none()
    }

    pub(super) fn completing_island(&self) -> String {
        banner::word_island(self.spinner, "suggesting…")
    }

    pub(super) fn ask_suggestion(&mut self) {
        let text = self.editor.text();
        let draft = !text.trim().is_empty()
            && !text.starts_with('/')
            && shell::shell_arg(text).is_none()
            && !self.editor.browsing();
        if !self.editor.is_empty() && !draft {
            return;
        }
        if self.busy.is_some()
            || self.asking.is_some()
            || self.picker.is_some()
            || !self.editor.at_end()
            || self.suggestions().is_some()
        {
            return;
        }
        let ask = self.controls.aside.borrow().suggest(self.editor.text());
        self.suggesting = Some(Box::pin(ask));
    }

    pub(super) fn edited(&mut self) {
        self.suggesting = None;
        let text = self.editor.text();
        self.complete_at = if text.trim().is_empty() || self.ghost().is_some() {
            None
        } else if self.suggestion.as_deref() == Some(text) {
            Some(Instant::now())
        } else {
            Some(Instant::now() + COMPLETE_PAUSE)
        };
    }

    pub(super) fn fill_suggestion(&mut self, key: &KeyEvent) -> bool {
        if !matches!(key.code, KeyCode::Tab | KeyCode::Right) || !key.modifiers.is_empty() {
            return false;
        }
        let Some(ghost) = self.ghost().map(str::to_string) else {
            return false;
        };
        self.editor.insert(&ghost);
        true
    }

    pub(super) fn drop_suggestion(&mut self) {
        self.suggestion = None;
        self.suggesting = None;
        self.complete_at = None;
    }
}
