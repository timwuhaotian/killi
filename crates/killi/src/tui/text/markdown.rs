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

pub enum Part {
    Row(String),
    Code(String),
    Table(Vec<String>),
}

#[derive(Default, Clone)]
pub struct Markdown {
    pub width: usize,
    in_code: bool,
    lang: Lang,
    table: Vec<String>,

    generation: u64,
}

impl Markdown {
    pub fn new(width: usize) -> Self {
        Self {
            width,
            ..Self::default()
        }
    }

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

    pub fn finish_parts(&mut self) -> Vec<Part> {
        self.generation += 1;
        if self.table.is_empty() {
            return Vec::new();
        }
        vec![Part::Table(std::mem::take(&mut self.table))]
    }

    pub fn end_message(&mut self) -> Vec<Part> {
        self.generation += 1;
        let parts = self.finish_parts();
        self.in_code = false;
        self.lang = Lang::Plain;
        parts
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn line(&mut self, line: &str) -> Vec<String> {
        let parts = self.parts(line);
        self.rows(parts)
    }

    pub fn finish(&mut self) -> Vec<String> {
        let parts = self.finish_parts();
        self.rows(parts)
    }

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
