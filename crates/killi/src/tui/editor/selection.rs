use super::*;

impl Editor {
    pub fn selection(&self) -> Option<(usize, usize)> {
        let anchor = self.anchor.filter(|&anchor| anchor != self.cursor)?;
        Some((anchor.min(self.cursor), anchor.max(self.cursor)))
    }

    pub fn selected_text(&self) -> Option<&str> {
        self.selection().map(|(start, end)| &self.text[start..end])
    }

    pub fn select(&mut self, step: fn(&mut Self)) {
        let anchor = self.anchor.take().unwrap_or(self.cursor);
        step(self);
        self.anchor = Some(anchor);
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.cursor = self.text.len();
    }

    pub fn up_within(&mut self) {
        if !self.row_up() {
            self.cursor = 0;
        }
    }

    pub fn down_within(&mut self) {
        if !self.row_down() {
            self.cursor = self.text.len();
        }
    }

    pub fn cut(&mut self) -> Option<String> {
        let cut = self.selected_text()?.to_string();
        self.delete_selection();
        self.browsing = None;
        Some(cut)
    }

    pub fn deselect(&mut self) {
        self.anchor = None;
    }

    pub fn point(&self, row: usize, column: usize) -> usize {
        let rows = self.visual_rows();
        rows.get(row.min(rows.len().saturating_sub(1)))
            .map_or(self.text.len(), |row| Self::byte_at_column(row, column))
    }

    pub fn press(&mut self, at: usize) {
        self.cursor = at;
        self.anchor = Some(at);
    }

    pub fn drag_to(&mut self, at: usize) {
        self.anchor.get_or_insert(self.cursor);
        self.cursor = at;
    }

    pub fn select_word(&mut self, at: usize) {
        self.press(at);
        let Some(clicked) = self.text[at..]
            .chars()
            .next()
            .filter(|c| !c.is_whitespace())
        else {
            return;
        };

        let joins = |c: char| c.is_alphanumeric() || c == '_' || c.width() == Some(0);
        let (mut start, mut end) = (at, at + clicked.len_utf8());
        if joins(clicked) {
            start = self.text[..at]
                .char_indices()
                .rev()
                .take_while(|&(_, c)| joins(c))
                .last()
                .map_or(at, |(i, _)| i);
            end = self.text[at..]
                .char_indices()
                .find(|&(_, c)| !joins(c))
                .map_or(self.text.len(), |(i, _)| at + i);
        }
        self.anchor = Some(start);
        self.cursor = end;
    }

    pub fn select_row(&mut self, row: usize) {
        let rows = self.visual_rows();
        let Some(visual) = rows.get(row.min(rows.len().saturating_sub(1))) else {
            return;
        };
        self.anchor = Some(
            visual
                .positions
                .first()
                .map_or(visual.end.0, |&(byte, _)| byte),
        );
        self.cursor = visual.end.0;
    }

    pub(super) fn delete_selection(&mut self) -> bool {
        let Some((start, end)) = self.take_selection() else {
            return false;
        };
        self.text.replace_range(start..end, "");
        self.cursor = start;
        true
    }

    pub(super) fn take_selection(&mut self) -> Option<(usize, usize)> {
        let selection = self.selection();
        self.anchor = None;
        selection
    }
}
