//! Styled terminal text: display width, wrapping, and a line-at-a-time Markdown styler that
//! works while text is still streaming in.

use std::borrow::Cow;
use std::sync::OnceLock;

pub const RESET: &str = "\x1b[0m";
pub const BOLD: &str = "\x1b[1m";
pub const ITALIC: &str = "\x1b[3m";
pub const UNDERLINE: &str = "\x1b[4m";
pub const STRIKE: &str = "\x1b[9m";
/// Reverse video on and off, around selected text.
pub const REVERSE: &str = "\x1b[7m";
pub const NOT_REVERSE: &str = "\x1b[27m";

/// Opens an OSC 8 hyperlink to `url`: the label that follows is clickable in terminals
/// that take hyperlinks (Terminal, iTerm2, Ghostty, WezTerm, VS Code), plain underlined
/// text where they don't.
pub fn link_open(url: &str) -> String {
    format!("\x1b]8;;{url}\x1b\\")
}

/// Whether `NO_COLOR` asks for no colors.
pub fn no_color() -> bool {
    static NO_COLOR: OnceLock<bool> = OnceLock::new();
    *NO_COLOR.get_or_init(|| std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()))
}

/// `line` as it goes to the terminal: without its colors when `NO_COLOR` is set, keeping
/// bold, dim and the other text styles.
pub fn plain(line: &str) -> Cow<'_, str> {
    if no_color() {
        strip_colors(line)
    } else {
        Cow::Borrowed(line)
    }
}

fn strip_colors(line: &str) -> Cow<'_, str> {
    if !line.contains("\x1b[") {
        return Cow::Borrowed(line);
    }
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find("\x1b[") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find(|c: char| c.is_ascii_alphabetic()) else {
            out.push_str(&rest[start..]);
            return Cow::Owned(out);
        };
        let (params, kind) = (&after[..end], after.as_bytes()[end] as char);
        rest = &after[end + 1..];
        if kind != 'm' {
            out.push_str(&format!("\x1b[{params}{kind}"));
            continue;
        }
        let kept = without_colors(params);
        if !kept.is_empty() {
            out.push_str(&format!("\x1b[{kept}m"));
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// The SGR parameters left once every foreground and background color is dropped.
fn without_colors(params: &str) -> String {
    if params.is_empty() {
        return "0".into();
    }
    let mut kept = Vec::new();
    let mut parts = params.split(';');
    while let Some(part) = parts.next() {
        match part {
            "38" | "48" => match parts.next() {
                Some("5") => {
                    parts.next();
                }
                Some("2") => {
                    parts.by_ref().take(3).for_each(drop);
                }
                _ => {}
            },
            _ if matches!(
                part.parse::<u32>(),
                Ok(30..=39 | 40..=49 | 90..=97 | 100..=107)
            ) => {}
            _ => kept.push(part),
        }
    }
    kept.join(";")
}

mod link;
mod markdown;
mod sgr;
mod theme;
mod wrap;

pub use link::{LINK_CLOSE, hyperlink};
pub(crate) use link::{escape_len, is_link_close, is_link_open};
pub use markdown::{Lang, Markdown, Part, highlight as highlight_code, render_table};
pub use sgr::{
    ADD, BRANCH, CHIP, DANGER, DEL, DIM, EFFORT, FAINT, FIN, LAGOON, RULE, SELECT, Sgr, TINT,
    TOKENS, WARN,
};
pub(in crate::tui::text) use sgr::{CALL, KEYWORD, NUMBER, STRING, TYPE};
pub use theme::{THEMES, init_theme, is_light, reads_ground, set_theme, skin_name, truecolor};
pub use wrap::{
    Sanitizer, breaks_between, ellipsize, hanging_indent, sanitize, sanitize_row, width, wrap,
    wrap_words, wrap_words_help,
};

#[cfg(test)]
use markdown::{code, inline};

#[cfg(test)]
use super::palette::{self, Ground, Role};

#[cfg(test)]
use theme::{Theme, theme_for};

#[cfg(test)]
mod tests;
