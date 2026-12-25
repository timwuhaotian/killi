use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use unicode_width::UnicodeWidthChar;

use super::text::{NOT_REVERSE, REVERSE, escape_len};
use super::*;

const DOUBLE_CLICK: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Spot {
    View((usize, usize)),
    Input(usize),
    Todos(usize),
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct InputRows {
    pub(super) top: usize,
    pub(super) first: usize,
    pub(super) count: usize,
    pub(super) indent: usize,
    pub(super) total: usize,
}

impl InputRows {
    pub(super) fn placed(self, above: usize, cut: usize) -> Self {
        let hidden = cut.saturating_sub(self.top).min(self.count);
        Self {
            top: above + self.top.saturating_sub(cut),
            first: self.first + hidden,
            count: self.count - hidden,
            ..self
        }
    }

    fn contains(self, row: usize) -> bool {
        (self.top..self.top + self.count).contains(&row)
    }

    fn at(self, row: usize, col: usize) -> Option<(usize, usize)> {
        let last = self.top + self.count.checked_sub(1)?;
        Some((
            self.first + row.clamp(self.top, last) - self.top,
            col.saturating_sub(self.indent),
        ))
    }
}

pub(super) struct Selection {
    anchor: (usize, usize),
    head: (usize, usize),
    epoch: u64,
}

impl Selection {
    fn at(point: (usize, usize), epoch: u64) -> Self {
        Self {
            anchor: point,
            head: point,
            epoch,
        }
    }

    fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    fn ordered(&self) -> ((usize, usize), (usize, usize)) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    fn columns_on(&self, row: usize) -> Option<(usize, usize)> {
        let ((first, from), (last, to)) = self.ordered();
        if row < first || row > last {
            return None;
        }
        let from = if row == first { from } else { 0 };
        let to = if row == last { to } else { usize::MAX };
        Some((from, to))
    }
}

enum Piece<'a> {
    Escape(&'a str),
    Char {
        text: &'a str,
        col: usize,
        width: usize,
    },
}

fn pieces(line: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut col = 0;
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        if c == '\x1b' {
            let len = escape_len(rest);
            out.push(Piece::Escape(&rest[..len]));
            rest = &rest[len..];
        } else {
            let width = c.width().unwrap_or(0);
            out.push(Piece::Char {
                text: &rest[..c.len_utf8()],
                col,
                width,
            });
            col += width;
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

fn covers(col: usize, width: usize, from: usize, to: usize) -> bool {
    col <= to && col + width.max(1) > from
}

pub(super) fn highlight(line: &str, from: usize, to: usize) -> String {
    let mut out = String::with_capacity(line.len() + 16);
    let mut on = false;
    for piece in pieces(line) {
        match piece {
            Piece::Escape(sequence) => {
                out.push_str(sequence);

                if on && (sequence == RESET || sequence == "\x1b[m") {
                    out.push_str(REVERSE);
                }
            }
            Piece::Char { text, col, width } => {
                let inside = covers(col, width, from, to);
                if inside != on {
                    out.push_str(if inside { REVERSE } else { NOT_REVERSE });
                    on = inside;
                }
                out.push_str(text);
            }
        }
    }
    if on {
        out.push_str(NOT_REVERSE);
    }
    out
}

pub(super) fn columns_text(line: &str, from: usize, to: usize) -> String {
    pieces(line)
        .into_iter()
        .filter_map(|piece| match piece {
            Piece::Char { text, col, width } if covers(col, width, from, to) => Some(text),
            _ => None,
        })
        .collect()
}

fn word_on(line: &str, col: usize) -> Option<(usize, usize)> {
    let chars: Vec<(char, usize, usize)> = pieces(line)
        .into_iter()
        .filter_map(|piece| match piece {
            Piece::Char { text, col, width } => text.chars().next().map(|c| (c, col, width)),
            _ => None,
        })
        .collect();
    let at = chars
        .iter()
        .position(|&(_, start, width)| covers(start, width, col, col))?;
    if chars[at].0.is_whitespace() {
        return None;
    }

    let joins = |(c, _, width): (char, usize, usize)| width == 0 || c.is_alphanumeric() || c == '_';
    let mut first = at;
    let mut last = at;
    if joins(chars[at]) {
        while first > 0 && joins(chars[first - 1]) {
            first -= 1;
        }
        while last + 1 < chars.len() && joins(chars[last + 1]) {
            last += 1;
        }
    }
    Some((chars[first].1, chars[last].1 + chars[last].2.max(1) - 1))
}

impl App {
    pub(super) fn on_mouse(&mut self, mouse: MouseEvent) {
        self.forget_stale();
        let pointer = (usize::from(mouse.row), usize::from(mouse.column));
        match mouse.kind {
            MouseEventKind::ScrollUp => self.wheel(-3),
            MouseEventKind::ScrollDown => self.wheel(3),
            MouseEventKind::Down(MouseButton::Left) => self.press(pointer),
            MouseEventKind::Drag(MouseButton::Left) => self.drag_to(pointer),
            MouseEventKind::Up(MouseButton::Left) => {
                if let Some(text) = self.release() {
                    copy_to_clipboard(&text);
                }
            }
            _ => {}
        }
    }

    fn poke_mark(&mut self, (row, col): (usize, usize)) -> bool {
        let Some(place) = self.mark_rect.filter(|place| {
            (place.row..place.row + place.rows).contains(&row)
                && (place.column..place.column + place.columns).contains(&col)
        }) else {
            self.mark_click = None;
            return false;
        };
        let side = if col < place.column + place.columns / 2 {
            -1.0
        } else {
            1.0
        };
        self.mark_click = Some((Instant::now(), side));
        true
    }

    pub(super) fn clear_selection(&mut self) {
        self.selection = None;
        self.drag = None;
        self.pressed = None;
    }

    fn wheel(&mut self, rows: isize) {
        self.scroll(rows);
        self.extend_drag();
    }

    fn press(&mut self, (row, col): (usize, usize)) {
        if self.poke_mark((row, col)) {
            self.clear_selection();
            self.editor.deselect();
            return;
        }
        if self.toggle_advice(row) {
            self.clear_selection();
            self.editor.deselect();
            return;
        }
        let todos = self.todo_rows.and_then(|(first, last)| {
            let hit = if self.todos_expanded {
                (first..=last).contains(&row)
            } else {
                self.todos.len() > 8 && row == last
            };
            hit.then_some(Spot::Todos(row))
        });
        let input = (todos.is_none() && row >= self.view_rows && self.input_rows.contains(row))
            .then(|| self.input_rows.at(row, col))
            .flatten();
        let spot = match (todos, input) {
            (Some(spot), _) => Some(spot),
            (None, Some((line, column))) => Some(Spot::Input(self.editor.point(line, column))),
            (None, None) => (row < self.view_rows)
                .then(|| self.point_at(row, col))
                .flatten()
                .map(Spot::View),
        };
        let run = spot
            .zip(self.pressed)
            .and_then(|(spot, (last, at, n))| {
                (last == spot && at.elapsed() < DOUBLE_CLICK).then(|| (n + 1).min(3))
            })
            .unwrap_or(1);
        self.clear_selection();
        self.pressed = spot.map(|spot| (spot, Instant::now(), run));
        let point = match (spot, input) {
            (Some(Spot::Todos(_)), _) => {
                self.editor.deselect();
                if run == 2 {
                    self.todos_expanded = !self.todos_expanded;
                    self.todo_rows = None;
                    self.pressed = None;
                }
                return;
            }
            (Some(Spot::Input(byte)), Some((line, _))) => {
                self.drag = Some((row, col));
                match run {
                    1 => self.editor.press(byte),
                    2 => self.editor.select_word(byte),
                    _ => self.editor.select_row(line),
                }
                return;
            }
            (Some(Spot::View(point)), _) => point,
            _ => {
                self.editor.deselect();
                return;
            }
        };
        self.editor.deselect();
        self.drag = Some((row, col));
        let span = if run >= 3 {
            Some((0, usize::MAX))
        } else if run == 2 {
            self.history
                .row(point.0)
                .and_then(|line| word_on(line, point.1))
        } else {
            None
        };
        self.selection = Some(match span {
            Some((from, to)) => Selection {
                anchor: (point.0, from),
                head: (point.0, to),
                epoch: self.history.epoch(),
            },
            None => Selection::at(point, self.history.epoch()),
        });
    }

    fn toggle_advice(&mut self, row: usize) -> bool {
        if row >= self.view_rows {
            return false;
        }
        let (first, end) = self.history.span(self.view_rows);
        let line = first + row;
        if line >= end {
            return false;
        }
        let Some((fold, last)) = self.history.fold_at(line) else {
            return false;
        };
        if !last || !fold.collapsible.get() {
            return false;
        }
        fold.expanded.set(!fold.expanded.get());
        self.history.relayout();
        true
    }

    fn drag_to(&mut self, pointer: (usize, usize)) {
        if self.drag.is_some() {
            self.drag = Some(pointer);
            self.extend_drag();
        }
    }

    fn extend_drag(&mut self) {
        let Some((row, col)) = self.drag else { return };
        if self.pressed_input() {
            if let Some((line, column)) = self.input_rows.at(row, col) {
                let at = self.editor.point(line, column);
                self.editor.drag_to(at);
            }
            return;
        }
        if let (Some(head), Some(selection)) = (self.point_at(row, col), self.selection.as_mut()) {
            selection.head = head;
        }
    }

    fn release(&mut self) -> Option<String> {
        self.drag.take()?;
        if self.pressed_input() {
            return self.editor.selected_text().map(String::from);
        }
        if self.selection.as_ref()?.is_empty() {
            self.selection = None;
            return None;
        }
        self.selected_text()
    }

    fn pressed_input(&self) -> bool {
        matches!(self.pressed, Some((Spot::Input(_), _, _)))
    }

    fn selected_text(&self) -> Option<String> {
        let selection = self.selection.as_ref()?;
        let ((first, _), (last, _)) = selection.ordered();
        let text = (first..=last)
            .filter_map(|row| {
                let (from, to) = selection.columns_on(row)?;
                Some(
                    columns_text(self.history.row(row)?, from, to)
                        .trim_end()
                        .to_string(),
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        (!text.trim().is_empty()).then_some(text)
    }

    fn point_at(&self, row: usize, col: usize) -> Option<(usize, usize)> {
        if self.view_rows == 0 {
            return None;
        }
        let (first, end) = self.history.span(self.view_rows);
        let line = (first + row.min(self.view_rows - 1)).min(end.checked_sub(1)?);
        Some((line, col))
    }

    pub(super) fn forget_stale(&mut self) {
        if self
            .selection
            .as_ref()
            .is_some_and(|selection| selection.epoch != self.history.epoch())
        {
            self.clear_selection();
        }
    }

    pub(super) fn edge_scrolling(&self) -> bool {
        self.edge_rows() != 0
    }

    pub(super) fn edge_scroll(&mut self) {
        self.forget_stale();
        let rows = self.edge_rows();
        if rows != 0 && self.pressed_input() {
            let (_, col) = self.drag.expect("edge scrolling needs a drag");
            let line = if rows < 0 {
                self.input_first = self.input_first.saturating_sub(1);
                self.input_rows.first.saturating_sub(1)
            } else {
                self.input_first += 1;
                self.input_rows.first + self.input_rows.count
            };
            let at = self
                .editor
                .point(line, col.saturating_sub(self.input_rows.indent));
            self.editor.drag_to(at);
        } else if rows != 0 {
            self.scroll(rows);
            self.extend_drag();
        }
    }

    fn edge_rows(&self) -> isize {
        let Some((row, _)) = self.drag else {
            return 0;
        };
        if self.pressed_input() {
            let input = self.input_rows;
            if input.count == 0 {
                return 0;
            }
            if row <= input.top && self.input_first > 0 {
                return -1;
            }
            if row >= input.top + input.count - 1 && self.input_first + MAX_INPUT_ROWS < input.total
            {
                return 1;
            }
            return 0;
        }
        if self.selection.is_none() || self.view_rows == 0 {
            return 0;
        }
        if row + 1 >= self.view_rows {
            1
        } else if row == 0 {
            -1
        } else {
            0
        }
    }

    pub(super) fn view_lines(&self, height: usize) -> Vec<String> {
        let (first, _) = self.history.span(height);
        self.history
            .view(height)
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let plain = text::plain(row);
                match self
                    .selection
                    .as_ref()
                    .and_then(|selection| selection.columns_on(first + i))
                {
                    Some((from, to)) => highlight(&plain, from, to),
                    None => plain.into_owned(),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
