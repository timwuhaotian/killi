use super::*;

mod highlight;
mod inline;
mod lang;
mod table;

pub use highlight::highlight;
#[cfg(test)]
pub(in crate::tui::text) use inline::code;
pub(in crate::tui::text) use inline::inline;
pub use lang::Lang;
pub use table::render_table;

/// What a line of Markdown adds: a styled row, a code row the width wraps with no indent of
/// its own, or a finished table, left as its source rows so it can be laid out for any width.
pub enum Part {
    Row(String),
    Code(String),
    Table(Vec<String>),
}

/// Styles complete lines of Markdown as they arrive. It remembers whether a code block is
/// open, and holds back table rows until the table ends, so the columns can line up.
#[derive(Default, Clone)]
pub struct Markdown {
    /// The terminal's width, for rules and tables; zero until the UI sets it.
    pub width: usize,
    in_code: bool,
    lang: Lang,
    table: Vec<String>,
    /// Bumped on every styling step, so a cached preview knows the state it was made from.
    generation: u64,
}

impl Markdown {
    pub fn new(width: usize) -> Self {
        Self {
            width,
            ..Self::default()
        }
    }

    /// What `line` adds. A table row adds nothing until a line that isn't one follows.
    pub fn parts(&mut self, line: &str) -> Vec<Part> {
        self.generation += 1;
        let trimmed = line.trim_start();
        if !self.in_code && is_table_row(trimmed) {
            self.table.push(trimmed.to_string());
            return Vec::new();
        }
        let mut parts = self.finish_parts();
        if let Some(part) = self.block(line, trimmed) {
            parts.push(part);
        }
        parts
    }

    /// The table still being held, at the end of the text or a blank line.
    pub fn finish_parts(&mut self) -> Vec<Part> {
        self.generation += 1;
        if self.table.is_empty() {
            return Vec::new();
        }
        vec![Part::Table(std::mem::take(&mut self.table))]
    }

    /// The message is over: lays out the table still being held, and closes an unclosed
    /// fence, so the next message doesn't inherit this one's code styling.
    pub fn end_message(&mut self) -> Vec<Part> {
        self.generation += 1;
        let parts = self.finish_parts();
        self.in_code = false;
        self.lang = Lang::Plain;
        parts
    }

    /// How many styling steps went into the state: a preview styled from it is fresh while
    /// this, its text and its width are unchanged.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The rows `line` adds, a table laid out for `width`.
    pub fn line(&mut self, line: &str) -> Vec<String> {
        let parts = self.parts(line);
        self.rows(parts)
    }

    /// The rows of the table still being held, laid out for `width`.
    pub fn finish(&mut self) -> Vec<String> {
        let parts = self.finish_parts();
        self.rows(parts)
    }

    /// The rows the parts take, laid out for `width`. Zero until the UI sets it, and a width too
    /// narrow to wrap leaves a code row whole rather than a column per character.
    pub(super) fn rows(&self, parts: Vec<Part>) -> Vec<String> {
        parts
            .into_iter()
            .flat_map(|part| match part {
                Part::Row(row) => vec![row],
                Part::Code(row) if self.width < 8 => vec![row],
                Part::Code(row) => wrap(&row, self.width),
                Part::Table(rows) => render_table(&rows, self.width),
            })
            .collect()
    }

    /// The row a line becomes; None for a code fence with nothing to say (no language, or the
    /// one that closes the block), so the block starts and ends on its code.
    fn block(&mut self, line: &str, trimmed: &str) -> Option<Part> {
        if let Some(info) = trimmed.strip_prefix("```") {
            let lang = info
                .trim()
                .split(|c: char| c.is_whitespace() || c == ',')
                .next()
                .unwrap_or("");
            self.in_code = !self.in_code;
            self.lang = if self.in_code {
                Lang::of(lang)
            } else {
                Lang::Plain
            };
            let label = if self.in_code { lang } else { "" };
            return (!label.is_empty()).then(|| Part::Row(format!("{DIM}{label}{RESET}")));
        }
        if self.in_code {
            // No indent: a code row is often the one thing in a reply the user copies (a link,
            // a key, a command), and what a copy of it takes has to be the code alone.
            let code = match self.lang {
                Lang::Plain => line.to_string(),
                lang => highlight(lang, line),
            };
            return Some(Part::Code(code));
        }
        if let Some((level, rest)) = heading(trimmed) {
            let color = if level <= 2 {
                LAGOON.to_string()
            } else {
                String::new()
            };
            return Some(Part::Row(format!("{BOLD}{color}{}{RESET}", inline(rest))));
        }
        if let Some(rest) = trimmed.strip_prefix("> ") {
            return Some(Part::Row(format!(
                "{FAINT}│{RESET} {DIM}{}{RESET}",
                inline(rest)
            )));
        }
        let indent = &line[..line.len() - trimmed.len()];
        for bullet in ["- ", "* ", "+ "] {
            if let Some(rest) = trimmed.strip_prefix(bullet) {
                let (mark, rest) = match rest {
                    r if r.starts_with("[ ] ") => ("☐", &r[4..]),
                    r if r.starts_with("[x] ") || r.starts_with("[X] ") => ("☑", &r[4..]),
                    r => (if indent.is_empty() { "•" } else { "◦" }, r),
                };
                return Some(Part::Row(format!("{indent}{mark} {}", inline(rest))));
            }
        }
        let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && trimmed[digits..].starts_with(". ") {
            return Some(Part::Row(format!(
                "{indent}{DIM}{}.{RESET} {}",
                &trimmed[..digits],
                inline(&trimmed[digits + 2..])
            )));
        }
        if matches!(trimmed, "---" | "***" | "___") {
            return Some(Part::Row(format!(
                "{RULE}{}{RESET}",
                "─".repeat(self.width.clamp(10, 60))
            )));
        }
        Some(Part::Row(inline(line)))
    }
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let hashes = line.chars().take_while(|&c| c == '#').count();
    (1..=6)
        .contains(&hashes)
        .then(|| line[hashes..].strip_prefix(' '))
        .flatten()
        .map(|rest| (hashes, rest))
}

fn is_table_row(line: &str) -> bool {
    line.starts_with('|') && line[1..].contains('|')
}
