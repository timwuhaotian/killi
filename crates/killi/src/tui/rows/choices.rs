use super::super::*;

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

pub(in crate::tui) fn prompt_rows(prompt: &str, width: usize) -> Vec<String> {
    let prompt = text::sanitize(prompt);
    let mut rows = Vec::new();
    let mut first = true;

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
