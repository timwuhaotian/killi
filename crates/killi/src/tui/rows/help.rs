use super::super::*;

/// `/help`: the commands, then the keys, each description wrapped under its own column.
pub(in crate::tui) fn help_rows(width: usize, enhanced: bool) -> Vec<String> {
    let mut rows = vec![format!(
        "{BOLD}Commands{RESET} {DIM}type / to search them and your skills{RESET}"
    )];
    let commands: Vec<(String, String, &str)> = COMMANDS
        .iter()
        .map(|c| {
            let aliases: String = c.aliases.iter().map(|a| format!(", /{a}")).collect();
            let args = if c.args.is_empty() {
                String::new()
            } else {
                format!(" {}", c.args)
            };
            (format!("/{}", c.name), format!("{aliases}{args}"), c.about)
        })
        .chain([(
            "/<skill>".to_string(),
            " [request]".to_string(),
            "Run a skill",
        )])
        .collect();
    let column = commands
        .iter()
        .map(|(name, rest, _)| text::width(name) + text::width(rest))
        .max()
        .unwrap_or(0);
    for (name, rest, about) in commands {
        let pad = " ".repeat(column - text::width(&name) - text::width(&rest));
        rows.extend(text::wrap_words_help(
            &format!("  {LAGOON}{name}{RESET}{DIM}{rest}{RESET}{pad}  {about}"),
            width,
            column + 4,
        ));
    }
    rows.push(String::new());
    rows.push(format!("{BOLD}Keys{RESET}"));
    let column = KEYS
        .iter()
        .map(|(key, _)| text::width(key))
        .max()
        .unwrap_or(0);
    for (key, about) in KEYS {
        let (key, about) = match *key {
            "Shift+Enter" if !enhanced => ("Ctrl+J", "new line; also \\ then Enter"),
            _ => (*key, *about),
        };
        rows.extend(text::wrap_words_help(
            &format!("  {BOLD}{key:<column$}{RESET}  {DIM}{about}{RESET}"),
            width,
            column + 4,
        ));
    }
    rows.push(String::new());
    rows
}

/// A recap as one block: its label, the text wrapped under it, and what asking for it cost.
pub(in crate::tui) fn recap_rows(text: &str, note: &str, width: usize) -> Vec<String> {
    wrap_words(
        &format!(
            "{BOLD}{LAGOON}recap{RESET} {} {DIM}· {note}{RESET}",
            text::sanitize_row(text)
        ),
        width,
        6,
    )
}

/// What the empty prompt says it takes, in fg-faint: the hint while the agent works, and the
/// usual one when it doesn't.
pub(in crate::tui) fn placeholder(busy: bool) -> &'static str {
    if busy {
        "a message for the next step · Ctrl+S sends it now · /btw asks on the side"
    } else {
        "ask, / for commands and skills, @ for files"
    }
}

/// A full-width line around the prompt, in lagoon when a mode has a `label`.
pub(in crate::tui) fn rule(label: Option<&str>, width: usize) -> String {
    match label {
        None => format!("{RULE}{}{RESET}", "─".repeat(width)),
        Some("") => format!("{LAGOON}{}{RESET}", "─".repeat(width)),
        Some(label) => {
            let rest = width.saturating_sub(text::width(label) + 4);
            format!(
                "{LAGOON}── {BOLD}{label}{RESET}{LAGOON} {}{RESET}",
                "─".repeat(rest)
            )
        }
    }
}

/// A full-width line with `title` on it in lagoon, above a list of choices.
pub(in crate::tui) fn title_rule(title: &str, width: usize) -> String {
    let rest = width.saturating_sub(text::width(title) + 4);
    format!(
        "{LAGOON}── {BOLD}{title}{RESET}{LAGOON} {}{RESET}",
        "─".repeat(rest)
    )
}

/// A row of key hints under a list: each `(rank, hint)` in its place, the lowest ranks left out
/// first when the window is too narrow, so what stays reads whole.
pub(in crate::tui) fn hint_row(hints: &[(u8, String)], width: usize) -> String {
    let mut keep: Vec<&(u8, String)> = hints.iter().filter(|(_, hint)| !hint.is_empty()).collect();
    let line = |keep: &[&(u8, String)]| {
        format!(
            "  {DIM}{}{RESET}",
            keep.iter()
                .map(|(_, hint)| hint.as_str())
                .collect::<Vec<_>>()
                .join(&dot())
        )
    };
    while keep.len() > 1 && text::width(&line(&keep)) > width {
        let lowest = keep.iter().map(|(rank, _)| *rank).min().unwrap_or(0);
        let at = keep
            .iter()
            .position(|(rank, _)| *rank == lowest)
            .unwrap_or(0);
        keep.remove(at);
    }
    fit(&line(&keep), width)
}

/// `items` in rows of at most `width` columns, a faint dot between them and never one split
/// across two rows.
pub(in crate::tui) fn wrap_items(items: &[String], width: usize) -> Vec<String> {
    let dot = format!(" {FAINT}·{RESET} ");
    let mut rows = Vec::new();
    let mut row = String::new();
    for item in items {
        let joined = if row.is_empty() {
            item.clone()
        } else {
            format!("{row}{dot}{item}")
        };
        if row.is_empty() || text::width(&joined) <= width {
            row = joined;
        } else {
            rows.push(std::mem::replace(&mut row, item.clone()));
        }
    }
    rows.push(row);
    rows.iter().map(|row| fit(row, width)).collect()
}
