use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

use super::fit;
use super::text::{hanging_indent, wrap, wrap_words};

const KEPT: usize = 20_000;
const DROPPED_AT_ONCE: usize = 2_000;

#[derive(Clone)]
pub enum Entry {
    Row(String),

    Words(String, usize),

    Fit(String),

    Block(Rc<dyn Fn(usize) -> Vec<String>>),
}

impl Entry {
    pub fn block(render: impl Fn(usize) -> Vec<String> + 'static) -> Self {
        Entry::Block(Rc::new(render))
    }

    pub fn render(&self, width: usize) -> Vec<String> {
        match self {
            Entry::Row(line) => clean(line)
                .split('\n')
                .flat_map(|part| wrap_words(part, width, hanging_indent(part)))
                .collect(),
            Entry::Words(line, indent) => wrap_words(&clean(line), width, *indent),
            Entry::Fit(line) => vec![fit(&clean(line), width)],
            Entry::Block(render) => render(width)
                .iter()
                .flat_map(|row| wrap(&clean(row), width))
                .collect(),
        }
    }
}

fn clean(text: &str) -> Cow<'_, str> {
    if !text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\x1b')
    {
        return Cow::Borrowed(text);
    }
    let mut clean = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\t' => clean.push_str("    "),
            c if c.is_control() && c != '\n' && c != '\x1b' => {}
            c => clean.push(c),
        }
    }
    Cow::Owned(clean)
}

#[derive(Default)]
pub struct Fold {
    pub expanded: Cell<bool>,

    pub collapsible: Cell<bool>,
}

#[derive(Default)]
pub struct History {
    entries: Vec<Entry>,

    folds: Vec<Option<Rc<Fold>>>,

    starts: Vec<usize>,

    width: usize,

    rows: Vec<String>,

    epoch: u64,

    back: usize,

    banner: Option<(usize, usize)>,
}

impl History {
    pub fn new(width: usize) -> Self {
        Self {
            width,
            ..Self::default()
        }
    }

    pub fn push(&mut self, entry: Entry) {
        self.push_folded(entry, None);
    }

    pub fn push_folded(&mut self, entry: Entry, fold: Option<Rc<Fold>>) {
        let before = self.rows.len();
        self.add(entry, fold);
        if self.back > 0 {
            self.back += self.rows.len() - before;
        }
        if self.entries.len() >= KEPT + DROPPED_AT_ONCE {
            self.entries.drain(..DROPPED_AT_ONCE);
            self.folds.drain(..DROPPED_AT_ONCE);
            self.banner = self.banner.and_then(|(start, len)| {
                start.checked_sub(DROPPED_AT_ONCE).map(|start| (start, len))
            });
            self.layout();
        }
    }

    fn add(&mut self, entry: Entry, fold: Option<Rc<Fold>>) {
        self.starts.push(self.rows.len());
        for row in entry.render(self.width) {
            if !(row.is_empty() && self.rows.last().is_some_and(String::is_empty)) {
                self.rows.push(row);
            }
        }
        self.entries.push(entry);
        self.folds.push(fold);
    }

    fn layout(&mut self) {
        self.rows.clear();
        self.starts.clear();
        self.epoch += 1;
        for entry in &self.entries {
            self.starts.push(self.rows.len());
            for row in entry.render(self.width) {
                if !(row.is_empty() && self.rows.last().is_some_and(String::is_empty)) {
                    self.rows.push(row);
                }
            }
        }
        self.back = self.back.min(self.rows.len());
    }

    pub fn relayout(&mut self) {
        self.layout();
    }

    pub fn fold_at(&self, row: usize) -> Option<(Rc<Fold>, bool)> {
        let index = self
            .starts
            .partition_point(|&start| start <= row)
            .checked_sub(1)?;
        let end = self
            .starts
            .get(index + 1)
            .copied()
            .unwrap_or(self.rows.len());
        if row >= end {
            return None;
        }
        Some((self.folds[index].clone()?, row + 1 == end))
    }

    pub fn set_width(&mut self, width: usize) {
        if width != self.width {
            self.width = width;
            self.layout();
        }
    }

    pub fn clear(&mut self) {
        let epoch = self.epoch + 1;
        *self = Self::new(self.width);
        self.epoch = epoch;
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    #[cfg(test)]
    pub fn rows(&self) -> &[String] {
        &self.rows
    }

    pub fn row(&self, index: usize) -> Option<&str> {
        self.rows.get(index).map(String::as_str)
    }

    pub fn all_rows(&self) -> &[String] {
        &self.rows
    }

    pub fn scroll_up(&mut self, rows: usize, height: usize) {
        self.back = (self.back + rows).min(self.rows.len().saturating_sub(height));
    }

    pub fn scroll_down(&mut self, rows: usize) {
        self.back = self.back.saturating_sub(rows);
    }

    pub fn follow(&mut self) {
        self.back = 0;
    }

    pub fn view(&self, height: usize) -> &[String] {
        let (first, end) = self.span(height);
        &self.rows[first..end]
    }

    pub fn span(&self, height: usize) -> (usize, usize) {
        let end = self.rows.len() - self.below(height);
        (end.saturating_sub(height), end)
    }

    pub fn below(&self, height: usize) -> usize {
        self.back.min(self.rows.len().saturating_sub(height))
    }

    pub fn banner_starts(&mut self) {
        self.banner = Some((self.entries.len(), 0));
    }

    pub fn banner_ends(&mut self) {
        if let Some((start, len)) = &mut self.banner {
            *len = self.entries.len() - *start;
        }
    }

    pub fn repaint_banner(&mut self) {
        if self.banner.is_some() {
            self.layout();
        }
    }

    pub fn cut_banner(&mut self) -> Option<Vec<(Entry, Option<Rc<Fold>>)>> {
        let (start, len) = self.banner.take()?;
        let rest = self
            .entries
            .split_off(start + len)
            .into_iter()
            .zip(self.folds.split_off(start + len))
            .collect();
        self.entries.truncate(start);
        self.folds.truncate(start);
        self.layout();
        Some(rest)
    }

    pub fn restore(&mut self, entries: Vec<(Entry, Option<Rc<Fold>>)>) {
        for (entry, fold) in entries {
            self.add(entry, fold);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(from: usize, to: usize) -> Vec<Entry> {
        (from..to).map(|n| Entry::Row(format!("row {n}"))).collect()
    }

    fn history(width: usize, entries: Vec<Entry>) -> History {
        let mut history = History::new(width);
        entries.into_iter().for_each(|entry| history.push(entry));
        history
    }

    #[test]
    fn the_view_shows_the_newest_rows_or_all_of_a_short_conversation() {
        let mut history = history(80, rows(0, 3));
        assert_eq!(history.view(5), ["row 0", "row 1", "row 2"]);
        rows(3, 10)
            .into_iter()
            .for_each(|entry| history.push(entry));
        assert_eq!(history.view(4), ["row 6", "row 7", "row 8", "row 9"]);
    }

    #[test]
    fn scrolling_back_stops_at_the_oldest_row_and_stays_put_as_rows_arrive() {
        let mut history = history(80, rows(0, 10));
        history.scroll_up(3, 4);
        assert_eq!(history.view(4), ["row 3", "row 4", "row 5", "row 6"]);
        assert_eq!(history.below(4), 3);
        rows(10, 12)
            .into_iter()
            .for_each(|entry| history.push(entry));
        assert_eq!(history.view(4), ["row 3", "row 4", "row 5", "row 6"]);
        history.scroll_up(100, 4);
        assert_eq!(history.view(4), ["row 0", "row 1", "row 2", "row 3"]);
        history.scroll_down(1);
        assert_eq!(history.view(4)[0], "row 1");
        history.follow();
        assert_eq!(history.view(4)[3], "row 11");
    }

    #[test]
    fn a_taller_window_pulls_a_scrolled_view_back_to_what_exists() {
        let mut history = history(80, rows(0, 10));
        history.scroll_up(6, 4);
        assert_eq!(history.below(8), 2);
        assert_eq!(history.view(8).len(), 8);
    }

    #[test]
    fn never_two_blank_rows_in_a_row() {
        let blank = || Entry::Row(String::new());
        let history = history(
            80,
            vec![
                Entry::Row("a".into()),
                blank(),
                blank(),
                Entry::Block(Rc::new(|_| vec![String::new(), "b".into()])),
            ],
        );
        assert_eq!(history.rows(), ["a", "", "b"]);
    }

    #[test]
    fn a_wider_window_lays_entries_out_again_and_a_narrower_one_too() {
        let line = "one two three four five six".to_string();
        let mut history = history(
            80,
            vec![
                Entry::Words(line.clone(), 2),
                Entry::Fit(line.clone()),
                Entry::Row(line),
            ],
        );
        assert_eq!(history.rows(), ["one two three four five six"; 3]);
        history.set_width(12);
        let plain: Vec<String> = history
            .rows()
            .iter()
            .map(|row| row.replace("\x1b[0m", ""))
            .collect();
        assert_eq!(
            plain,
            [
                "one two",
                "  three four",
                "  five six",
                "one two thr…",
                "one two",
                "three four",
                "five six"
            ]
        );
        history.set_width(80);
        assert_eq!(history.rows(), ["one two three four five six"; 3]);
    }

    #[test]
    fn tabs_and_carriage_returns_cannot_move_the_cursor() {
        let history = history(
            80,
            vec![
                Entry::Row("a\tb\rc\x07d".into()),
                Entry::Fit("\x1b[1mx\ty".into()),
            ],
        );
        assert_eq!(history.rows(), ["a    bcd", "\x1b[1mx    y"]);
    }

    #[test]
    fn a_block_is_asked_for_the_width() {
        let mut history = history(10, vec![Entry::block(|width| vec!["x".repeat(width)])]);
        assert_eq!(history.rows(), ["xxxxxxxxxx"]);
        history.set_width(4);
        assert_eq!(history.rows(), ["xxxx"]);
    }

    #[test]
    fn only_the_newest_entries_are_kept() {
        let history = history(80, rows(0, KEPT + DROPPED_AT_ONCE));
        assert_eq!(history.rows().len(), KEPT);
        assert_eq!(history.rows()[0], format!("row {DROPPED_AT_ONCE}"));
    }

    #[test]
    fn a_folded_entry_names_its_rows_and_its_last_one() {
        let fold = Rc::new(Fold::default());
        let mut history = History::new(80);
        history.push(Entry::Row("before".into()));
        history.push_folded(
            Entry::block(|_| vec!["one".into(), "two".into()]),
            Some(fold.clone()),
        );
        history.push(Entry::Row("after".into()));
        assert!(
            history.fold_at(0).is_none(),
            "an unfolded entry has no fold"
        );
        assert_eq!(
            history
                .fold_at(1)
                .map(|(f, last)| (Rc::ptr_eq(&f, &fold), last)),
            Some((true, false))
        );
        assert_eq!(
            history
                .fold_at(2)
                .map(|(f, last)| (Rc::ptr_eq(&f, &fold), last)),
            Some((true, true))
        );
        assert!(history.fold_at(3).is_none());
        assert!(history.fold_at(4).is_none());
    }

    #[test]
    fn a_relayout_keeps_the_fold_on_its_rows() {
        let fold = Rc::new(Fold::default());
        let mut history = History::new(80);
        history.push_folded(
            Entry::block(|_| vec!["one".into(), "two".into()]),
            Some(fold.clone()),
        );
        history.relayout();
        assert_eq!(
            history
                .fold_at(1)
                .map(|(f, last)| (Rc::ptr_eq(&f, &fold), last)),
            Some((true, true))
        );
    }

    #[test]
    fn the_banner_and_what_followed_can_be_cut_and_put_back() {
        let mut history = History::new(80);
        history.push(Entry::Row("before".into()));
        history.banner_starts();
        rows(0, 2).into_iter().for_each(|entry| history.push(entry));
        history.banner_ends();
        rows(2, 4).into_iter().for_each(|entry| history.push(entry));
        let rest = history.cut_banner().unwrap();
        assert_eq!(rest.len(), 2);
        assert_eq!(history.rows(), ["before"]);
        assert!(history.cut_banner().is_none());
        history.restore(rest);
        assert_eq!(history.rows(), ["before", "row 2", "row 3"]);
    }

    #[test]
    fn a_banner_pushed_out_of_the_kept_entries_is_forgotten() {
        let mut history = History::new(80);
        history.banner_starts();
        rows(0, 2).into_iter().for_each(|entry| history.push(entry));
        history.banner_ends();
        rows(2, KEPT + DROPPED_AT_ONCE)
            .into_iter()
            .for_each(|entry| history.push(entry));
        assert!(history.cut_banner().is_none());
    }

    #[test]
    fn the_span_of_a_view_names_the_rows_it_shows() {
        let mut history = history(80, rows(0, 10));
        assert_eq!(history.span(4), (6, 10));
        assert_eq!(history.row(6), Some("row 6"));
        history.scroll_up(3, 4);
        let (first, end) = history.span(4);
        assert_eq!(
            history.view(4),
            (first..end)
                .map(|i| history.row(i).unwrap())
                .collect::<Vec<_>>()
        );
        assert_eq!(history.row(10), None);
    }

    #[test]
    fn the_layout_changes_when_rows_move_and_not_when_they_are_added() {
        let mut history = history(80, rows(0, 3));
        let laid_out = history.epoch();
        rows(3, 5).into_iter().for_each(|entry| history.push(entry));
        history.restore(rows(5, 6).into_iter().map(|entry| (entry, None)).collect());
        assert_eq!(history.epoch(), laid_out, "appended rows keep every index");
        history.set_width(40);
        assert_ne!(history.epoch(), laid_out);
        let relaid = history.epoch();
        history.set_width(40);
        assert_eq!(
            history.epoch(),
            relaid,
            "the same width lays nothing out again"
        );
        history.clear();
        assert!(
            history.epoch() > relaid,
            "a cleared conversation is not the one before"
        );
    }

    #[test]
    fn cutting_the_banner_lays_the_rows_out_again() {
        let mut history = History::new(80);
        history.banner_starts();
        rows(0, 2).into_iter().for_each(|entry| history.push(entry));
        history.banner_ends();
        let laid_out = history.epoch();
        history.cut_banner();
        assert_ne!(history.epoch(), laid_out);
    }
}
