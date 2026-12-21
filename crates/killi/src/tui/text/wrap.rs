use super::*;

use unicode_width::UnicodeWidthChar;

pub fn width(text: &str) -> usize {
    let mut columns = 0;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '\x1b' {
            rest = &rest[escape_len(rest)..];
            continue;
        }
        columns += c.width().unwrap_or(0);
        rest = &rest[c.len_utf8()..];
    }
    columns
}

const TAB: usize = 4;

pub fn sanitize(text: &str) -> Cow<'_, str> {
    if !text.chars().any(|c| c.is_control() && c != '\n') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut column = 0;
    sanitize_body(text, &mut column, &mut out);
    Cow::Owned(out)
}

pub fn sanitize_row(text: &str) -> Cow<'_, str> {
    let clean = sanitize(text);
    if !clean.contains('\n') {
        return clean;
    }
    Cow::Owned(clean.replace('\n', " ⏎ "))
}

fn sanitize_body<'a>(mut text: &'a str, column: &mut usize, out: &mut String) -> &'a str {
    while let Some(c) = text.chars().next() {
        let after = &text[c.len_utf8()..];
        match c {
            '\t' => {
                let spaces = TAB - *column % TAB;
                out.push_str(&" ".repeat(spaces));
                *column += spaces;
                text = after;
            }
            '\n' => {
                out.push('\n');
                *column = 0;
                text = after;
            }
            '\x1b' => match after.chars().next() {
                None => return text,

                Some('[') => {
                    let mut rest = &after[1..];
                    text = loop {
                        match rest.chars().next() {
                            Some(c)
                                if ('\x30'..='\x3f').contains(&c)
                                    || ('\x20'..='\x2f').contains(&c) =>
                            {
                                rest = &rest[c.len_utf8()..]
                            }
                            Some(c) if ('\x40'..='\x7e').contains(&c) => {
                                break &rest[c.len_utf8()..];
                            }
                            Some(_) => break rest,
                            None => return text,
                        }
                    };
                }

                Some(opener @ (']' | 'P' | 'X' | '^' | '_')) => {
                    let mut rest = &after[opener.len_utf8()..];
                    text = loop {
                        match rest.chars().next() {
                            Some(c) if c == '\x07' => break &rest[c.len_utf8()..],
                            Some(c) if c == '\x1b' && rest[1..].starts_with('\\') => {
                                break &rest[2..];
                            }
                            Some(c) if c.is_control() => break rest,
                            Some(c) => rest = &rest[c.len_utf8()..],
                            None => return text,
                        }
                    };
                }
                Some(second) => text = &after[second.len_utf8()..],
            },
            c if c.is_control() => text = after,
            c => {
                out.push(c);
                *column += c.width().unwrap_or(0);
                text = after;
            }
        }
    }
    ""
}

#[derive(Default)]
pub struct Sanitizer {
    held: String,
    column: usize,
}

impl Sanitizer {
    pub fn push(&mut self, delta: &str) -> String {
        self.held.push_str(delta);
        let mut out = String::with_capacity(self.held.len());
        let rest = sanitize_body(&self.held, &mut self.column, &mut out);
        self.held = rest.to_string();
        out
    }

    pub fn finish(&mut self) -> String {
        let held = std::mem::take(&mut self.held);
        self.column = 0;
        let mut out = String::new();
        let mut column = 0;
        sanitize_body(&held, &mut column, &mut out);
        out
    }
}

pub fn wrap(line: &str, max: usize) -> Vec<String> {
    let max = max.max(1);
    if width(line) <= max {
        return vec![line.to_string()];
    }
    let mut rows = Vec::new();
    let mut row = String::new();
    let mut row_width = 0;
    let mut active = String::new();
    let mut link: Option<String> = None;
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        if c == '\x1b' {
            let len = escape_len(rest);
            let (seq, tail) = rest.split_at(len);
            if seq == RESET {
                active.clear();
            } else if is_link_close(seq) {
                link = None;
            } else if is_link_open(seq) {
                link = Some(seq.to_string());
            } else {
                active.push_str(seq);
            }
            row.push_str(seq);
            rest = tail;
            continue;
        }
        let w = c.width().unwrap_or(0);
        if row_width + w > max {
            if link.is_some() {
                row.push_str(LINK_CLOSE);
            }
            row.push_str(RESET);
            rows.push(std::mem::take(&mut row));
            row.push_str(&active);
            if let Some(open) = &link {
                row.push_str(open);
            }
            row_width = 0;
        }
        row.push(c);
        rest = &rest[c.len_utf8()..];
        row_width += w;
    }
    rows.push(row);
    rows
}

pub fn wrap_words(line: &str, max: usize, indent: usize) -> Vec<String> {
    let max = max.max(1);
    wrap_words_with(line, max, indent.min(max / 2))
}

pub fn wrap_words_help(line: &str, max: usize, indent: usize) -> Vec<String> {
    let max = max.max(1);
    wrap_words_with(line, max, indent.min(max.saturating_sub(16)))
}

fn wrap_words_with(line: &str, max: usize, hanging: usize) -> Vec<String> {
    if width(line) <= max {
        return vec![line.to_string()];
    }
    let mut rows = Rows {
        rows: Vec::new(),
        row: String::new(),
        width: 0,
        active: String::new(),
        link: None,
        indent: hanging,
        max,
    };
    let mut word: Vec<(String, usize)> = Vec::new();
    let mut spaces = 0;
    let mut placed = false;

    let mut before = None;
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        if c == '\x1b' {
            let len = escape_len(rest);
            let (seq, tail) = rest.split_at(len);
            word.push((seq.to_string(), 0));
            rest = tail;
        } else if c == ' ' {
            if rows.place(&std::mem::take(&mut word), spaces, placed) {
                spaces = 0;
                placed = true;
            }
            spaces += 1;
            rest = &rest[1..];
        } else {
            if before.is_some_and(|b| breaks_between(b, c))
                && rows.place(&std::mem::take(&mut word), spaces, placed)
            {
                spaces = 0;
                placed = true;
            }
            word.push((c.to_string(), c.width().unwrap_or(0)));
            rest = &rest[c.len_utf8()..];
        }
        if c != '\x1b' {
            before = (c != ' ').then_some(c);
        }
    }
    rows.place(&word, spaces, placed);
    rows.finish()
}

pub fn breaks_between(a: char, b: char) -> bool {
    const NO_START: &str = "，。、；：？！）》」』】〉〕］｝”’…—·～";
    const NO_END: &str = "（《「『【〈〔［｛“‘";
    (a.width() == Some(2) || b.width() == Some(2)) && !NO_START.contains(b) && !NO_END.contains(a)
}

struct Rows {
    rows: Vec<String>,
    row: String,
    width: usize,

    active: String,

    link: Option<String>,
    indent: usize,
    max: usize,
}

impl Rows {
    fn place(&mut self, word: &[(String, usize)], spaces: usize, placed: bool) -> bool {
        let wide: usize = word.iter().map(|(_, w)| w).sum();
        if wide == 0 {
            word.iter().for_each(|(s, _)| self.push(s, 0));
            return false;
        }
        if placed && self.width + spaces + wide > self.max {
            self.break_row();
        } else {
            let spaces = spaces.min(self.max.saturating_sub(self.width));
            self.push(&" ".repeat(spaces), spaces);
        }
        for (s, w) in word {
            if self.width + w > self.max && self.width > self.indent {
                self.break_row();
            }
            self.push(s, *w);
        }
        true
    }

    fn push(&mut self, s: &str, w: usize) {
        if s.starts_with('\x1b') {
            if s == RESET {
                self.active.clear();
            } else if is_link_close(s) {
                self.link = None;
            } else if is_link_open(s) {
                self.link = Some(s.to_string());
            } else {
                self.active.push_str(s);
            }
        }
        self.row.push_str(s);
        self.width += w;
    }

    fn break_row(&mut self) {
        if self.link.is_some() {
            self.row.push_str(LINK_CLOSE);
        }
        if !self.active.is_empty() {
            self.row.push_str(RESET);
        }
        self.rows.push(std::mem::take(&mut self.row));
        self.row = format!("{}{}", " ".repeat(self.indent), self.active);
        if let Some(open) = &self.link {
            self.row.push_str(open);
        }
        self.width = self.indent;
    }

    fn finish(mut self) -> Vec<String> {
        self.rows.push(self.row);
        self.rows
    }
}

pub fn hanging_indent(line: &str) -> usize {
    let mut plain = String::new();
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        if c == '\x1b' {
            rest = &rest[escape_len(rest)..];
        } else {
            plain.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    let text = plain.trim_start_matches(' ');
    let lead = plain.len() - text.len();
    let marker = ["• ", "◦ ", "☐ ", "☑ ", "│ ", "▏ "]
        .iter()
        .find(|m| text.starts_with(**m))
        .map(|_| 2)
        .or_else(|| {
            let digits = text.chars().take_while(char::is_ascii_digit).count();
            (digits > 0 && text[digits..].starts_with(". ")).then_some(digits + 2)
        });
    lead + marker.unwrap_or(0)
}

pub fn ellipsize(text: &str, max: usize) -> String {
    if width(text) <= max {
        return text.to_string();
    }
    if max == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    let mut styled = false;
    let mut linked = false;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if c == '\x1b' {
            let len = escape_len(rest);
            let (seq, tail) = rest.split_at(len);
            if seq == RESET {
                styled = false;
            } else if is_link_close(seq) {
                linked = false;
            } else if is_link_open(seq) {
                linked = true;
            } else {
                styled = true;
            }
            out.push_str(seq);
            rest = tail;
            continue;
        }
        let w = c.width().unwrap_or(0);
        if used + w > max - 1 {
            break;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
        used += w;
    }
    out.push('…');
    if linked {
        out.push_str(LINK_CLOSE);
    }
    if styled {
        out.push_str(RESET);
    }
    out
}
