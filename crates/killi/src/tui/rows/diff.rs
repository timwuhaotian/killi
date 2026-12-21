use super::super::*;

pub(in crate::tui) fn diff_rows(lines: &[String], width: usize, lang: text::Lang) -> Vec<String> {
    lines
        .iter()
        .map(|line| diff_row(line, width, text::truecolor(), lang))
        .collect()
}

pub(in crate::tui) fn diff_row(
    line: &str,
    width: usize,
    stripes: bool,
    lang: text::Lang,
) -> String {
    let Some((head, text)) = line
        .split_once('\t')
        .filter(|(head, _)| head.len() > 1 && head.is_char_boundary(1))
    else {
        return fit(
            &format!("  {FAINT}│{RESET} {DIM}{}{RESET}", text::sanitize(line)),
            width,
        );
    };
    let (sign, number) = head.split_at(1);
    let text = text::sanitize(text);
    let ink = match sign {
        "+" => LAGOON.to_string(),
        "-" => DANGER.to_string(),
        _ => DIM.to_string(),
    };
    let ground = match sign {
        "+" if stripes => Some(ADD.to_string()),
        "-" if stripes => Some(DEL.to_string()),
        _ => None,
    };

    let styled = |base: &str| {
        if lang.rich() {
            text::highlight_code(lang, &text).replace(RESET, &format!("{RESET}{base}"))
        } else {
            text.to_string()
        }
    };
    let Some(ground) = ground else {
        let text = styled(&ink);
        return fit(
            &format!("  {FAINT}│{RESET} {DIM}{number:>4}{RESET} {ink}{sign} {text}{RESET}"),
            width,
        );
    };
    let text = styled(&ground);
    let row = fit(
        &format!(
            "  {FAINT}│{RESET}{ground} {DIM}{number:>4}{RESET}{ground} {ink}{sign}{RESET}{ground} {text}"
        ),
        width,
    );
    format!(
        "{row}{ground}{}{RESET}",
        " ".repeat(width.saturating_sub(text::width(&row)))
    )
}

pub(in crate::tui) fn hidden_row(count: usize, which: &str, teach: bool) -> String {
    let key = if teach { " · Ctrl+O" } else { "" };
    format!(
        "  {FAINT}│ … {count} {which} line{}{key}{RESET}",
        if count == 1 { "" } else { "s" }
    )
}

pub(in crate::tui) fn is_bookkeeping(summary: &str, is_error: bool) -> bool {
    !is_error && (summary == "todo_write" || summary.starts_with("todo_write "))
}

pub(in crate::tui) fn tool_text(summary: &str) -> String {
    match summary.strip_prefix("bash") {
        Some(rest) if rest.is_empty() || rest.starts_with(' ') => format!("${rest}"),
        _ => summary.to_string(),
    }
}

pub(in crate::tui) fn tool_icon(name: &str) -> &'static str {
    match name {
        "read" => "▤",
        "write" => "✎",
        "edit" => "±",
        "bash" => "›",
        "task_output" => "↳",
        "task_stop" => "■",
        "agent_message" => "→",
        "grep" => "⌕",
        "glob" => "✱",
        "fetch_url" => "↓",
        "web_search" => "◎",
        "todo_write" => "☑",
        "later" => "⇢",
        "memory" => "◆",
        "ask_user_question" => "?",
        "exit_plan_mode" => "↗",
        "agent" => "♙",
        "agent_swarm" => "⁙",
        "skill" => "✦",
        "advisor" => "☼",
        "computer" => "▣",
        _ if name.starts_with("mcp__") => "⌘",
        "mcp" => "⌘",
        _ => "◇",
    }
}
pub(in crate::tui) fn tool_summary(summary: &str, live: bool) -> String {
    let (name, rest) = match summary.split_once(' ') {
        Some((name, args)) => (name, format!(" {args}")),
        None => (summary, String::new()),
    };
    let head = match live {
        true => format!("{BOLD}{LAGOON}"),
        false => BOLD.to_string(),
    };
    match name {
        "$" => {
            let line = rest.strip_prefix(' ').unwrap_or(&rest);
            let (label, line) = match line.split_once(' ') {
                Some((first, tail)) if first.starts_with('[') && first.ends_with(']') => {
                    (format!("{first} "), tail)
                }
                _ => (String::new(), line),
            };
            match line.split_once(' ') {
                Some((cmd, args)) => format!("{LAGOON}${RESET} {label}{head}{cmd}{RESET} {args}"),
                None if line.is_empty() && label.is_empty() => format!("{LAGOON}${RESET}"),
                None if line.is_empty() => format!("{LAGOON}${RESET} {}", label.trim_end()),
                None => format!("{LAGOON}${RESET} {label}{head}{line}{RESET}"),
            }
        }
        "read" | "write" | "edit" => format!("{head}{name}{RESET}{}", path_style(&rest)),
        _ => format!("{head}{name}{RESET}{rest}"),
    }
}

fn path_style(rest: &str) -> String {
    let (space, path) = rest.split_at(rest.len() - rest.trim_start().len());
    match path.rsplit_once('/') {
        Some((dir, file)) if !file.is_empty() => format!("{space}{DIM}{dir}/{RESET}{file}"),
        _ => rest.to_string(),
    }
}
