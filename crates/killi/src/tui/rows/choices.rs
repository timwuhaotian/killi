use super::super::*;

/// Rows for a list of (name, note) choices, `visible` at a time around `selected`, the names
/// in a column at most `column` wide and the notes dimmed beside them.
pub(in crate::tui) fn choice_rows(
    options: &[(&str, &str)],
    selected: usize,
    visible: usize,
    width: usize,
    column: usize,
) -> Vec<String> {
    let start = selected
        .saturating_sub(visible / 2)
        .min(options.len() - visible);
    let shown = &options[start..start + visible];
    let column = shown
        .iter()
        .map(|(name, _)| text::width(name))
        .max()
        .unwrap_or(0)
        .clamp(12, column.max(12));
    shown
        .iter()
        .enumerate()
        .map(|(i, (name, note))| {
            let name = clip(name, column);
            let pad = " ".repeat(column.saturating_sub(text::width(&name)));
            let note = note.split_whitespace().collect::<Vec<_>>().join(" ");
            if start + i == selected {
                let line = fit(
                    &format!(
                        "{SELECT}{LAGOON}❯ {RESET}{SELECT}{BOLD}{name}{RESET}{SELECT}{pad}  {note}"
                    ),
                    width,
                );
                let fill = " ".repeat(width.saturating_sub(text::width(&line)));
                format!("{line}{SELECT}{fill}{RESET}")
            } else {
                fit(&format!("  {name}{pad}  {DIM}{note}{RESET}"), width)
            }
        })
        .collect()
}

/// Rows for an `ask_user_question` call: one wrapped block per option, so a long option
/// takes the rows it needs instead of being cut with an ellipsis. The selected block sits
/// on the select stripe to the window's edge; continuation rows hang under the option's
/// text. `visible` options show at a time around `selected`, like `choice_rows`.
pub(in crate::tui) fn ask_rows(
    names: &[String],
    selected: usize,
    visible: usize,
    width: usize,
) -> Vec<String> {
    if names.is_empty() || width == 0 {
        return Vec::new();
    }
    let visible = visible.clamp(1, names.len());
    let start = selected
        .saturating_sub(visible / 2)
        .min(names.len() - visible);
    names[start..start + visible]
        .iter()
        .enumerate()
        .flat_map(|(i, name)| {
            if start + i == selected {
                wrap_words(
                    &format!("{SELECT}{LAGOON}❯ {RESET}{SELECT}{BOLD}{name}{RESET}"),
                    width,
                    5,
                )
                .into_iter()
                .map(|row| {
                    let fill = " ".repeat(width.saturating_sub(text::width(&row)));
                    format!("{row}{SELECT}{fill}{RESET}")
                })
                .collect::<Vec<_>>()
            } else {
                wrap_words(&format!("  {name}"), width, 5)
            }
        })
        .collect()
}

/// What the user typed as their message block: tinted rows the width of the window.
pub(in crate::tui) fn prompt_rows(prompt: &str, width: usize) -> Vec<String> {
    let prompt = text::sanitize(prompt);
    let mut rows = Vec::new();
    let mut first = true;
    // The band is what sets the message apart; with no colors the words are bold instead.
    let weight = if text::no_color() { BOLD } else { "" };
    for line in prompt.lines() {
        for row in text::wrap_words(line, width.saturating_sub(3), 0) {
            let lead = if std::mem::take(&mut first) {
                format!("{FIN}{BOLD}❯{RESET}{TINT}")
            } else {
                " ".to_string()
            };
            let pad = " ".repeat(width.saturating_sub(3 + text::width(&row)));
            rows.push(format!("{TINT} {lead} {weight}{row}{pad}{RESET}"));
        }
    }
    rows
}

/// A question the model asks, as rows: the `?` mark on its first line, each of its lines
/// wrapped under the mark, so a multi-line question reads as its lines and not as one row
/// the line breaks run over.
pub(in crate::tui) fn question_rows(text: &str, width: usize) -> Vec<String> {
    text::sanitize(text)
        .lines()
        .enumerate()
        .flat_map(|(n, line)| {
            let mark = if n == 0 {
                format!("{BOLD}{FIN}?{RESET} ")
            } else {
                String::new()
            };
            wrap_words(&format!("{mark}{BOLD}{FIN}{line}{RESET}"), width, 2)
        })
        .collect()
}

/// A /btw question and its answer as one block: the question, the answer hung off the output
/// gutter like a tool's output, and `note` last, so it reads as set aside from the conversation.
pub(in crate::tui) fn aside_rows(
    tag: &str,
    question: &str,
    answer: &str,
    note: &str,
    width: usize,
) -> Vec<String> {
    let question = question.split_whitespace().collect::<Vec<_>>().join(" ");
    let head = if question.is_empty() {
        format!("{BOLD}{FIN}{tag}{RESET}")
    } else {
        format!("{BOLD}{FIN}{tag}{RESET} {BOLD}{question}{RESET}")
    };
    let mut rows = wrap_words(&head, width, 4);
    let gutter = format!("  {FAINT}│{RESET}");
    let inner = width.saturating_sub(4);
    let mut markdown = Markdown::new(inner);
    let mut styled: Vec<String> = answer
        .lines()
        .flat_map(|line| markdown.line(line))
        .collect();
    styled.extend(markdown.finish());
    while styled.last().is_some_and(|row| text::width(row) == 0) {
        styled.pop();
    }
    for row in styled {
        if text::width(&row) == 0 {
            rows.push(gutter.clone());
            continue;
        }
        for wrapped in wrap_words(&row, inner, text::hanging_indent(&row)) {
            rows.push(format!("{gutter} {wrapped}"));
        }
    }
    rows.push(gutter.clone());
    for wrapped in wrap_words(note, inner, 0) {
        rows.push(format!("{gutter} {DIM}{wrapped}{RESET}"));
    }
    rows
}
