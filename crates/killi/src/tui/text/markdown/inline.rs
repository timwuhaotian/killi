use super::super::*;

/// `code`, **bold**, *italic*, ~~struck~~ and [links](url) inside a line.
pub(in crate::tui::text) fn inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('`')
            && let Some(end) = after.find('`')
        {
            out.push_str(&code(&after[..end]));
            rest = &after[end + 1..];
            continue;
        }
        if let Some(after) = rest.strip_prefix("**")
            && let Some(end) = after.find("**")
            && end > 0
        {
            out.push_str(&format!("{BOLD}{}{RESET}", &after[..end]));
            rest = &after[end + 2..];
            continue;
        }
        if let Some(after) = rest.strip_prefix("~~")
            && let Some(end) = after.find("~~")
            && end > 0
        {
            out.push_str(&format!("{STRIKE}{}{RESET}", &after[..end]));
            rest = &after[end + 2..];
            continue;
        }
        if let Some(after) = rest.strip_prefix('*')
            && !after.starts_with(['*', ' '])
            && let Some(end) = after.find('*')
            && end > 0
            && !after[..end].ends_with(' ')
        {
            out.push_str(&format!("{ITALIC}{}{RESET}", &after[..end]));
            rest = &after[end + 1..];
            continue;
        }
        if rest.starts_with('[')
            && let Some((label, url, used)) = link(rest)
        {
            if url.is_empty() || label == url {
                let shown = if url.is_empty() { label } else { url };
                out.push_str(&hyperlink(
                    url,
                    &format!("{LAGOON}{UNDERLINE}{shown}{RESET}"),
                ));
            } else {
                out.push_str(&hyperlink(
                    url,
                    &format!("{LAGOON}{UNDERLINE}{label}{RESET}"),
                ));
                out.push_str(&format!(" {DIM}({}){RESET}", hyperlink(url, url)));
            }
            rest = &rest[used..];
            continue;
        }
        let next = rest
            .char_indices()
            .skip(1)
            .find(|(_, c)| matches!(c, '`' | '*' | '~' | '['))
            .map_or(rest.len(), |(i, _)| i);
        out.push_str(&rest[..next]);
        rest = &rest[next..];
    }
    out
}

/// Inline code: text on a chip where 24-bit color can draw one softly, else in lagoon.
pub(in crate::tui::text) fn code(span: &str) -> String {
    if truecolor() {
        format!("{CHIP}{span}{RESET}")
    } else {
        format!("{LAGOON}{span}{RESET}")
    }
}

/// The label, the address and the bytes used by a `[label](url)` at the start of `text`.
fn link(text: &str) -> Option<(&str, &str, usize)> {
    let close = text.find("](")?;
    let label = &text[1..close];
    if label.contains('[') || label.is_empty() {
        return None;
    }
    let tail = &text[close + 2..];
    let end = tail.find(')')?;
    Some((label, &tail[..end], close + 2 + end + 1))
}
