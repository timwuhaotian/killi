use std::ops::Range;

pub(super) fn table_spans(text: &str) -> Vec<(String, Range<usize>)> {
    let mut spans = Vec::new();
    let mut open: Option<&'static str> = None;
    for (n, line) in text.lines().enumerate() {
        let mut rest = line;
        if let Some(delim) = open {
            let Some(at) = rest.find(delim) else { continue };
            rest = &rest[at + delim.len()..];
        } else if let Some(name) = header_name(line) {
            spans.push((name, n..n));
            continue;
        }
        open = open_multi(rest);
    }
    let mut end = text.lines().count();
    for (_, span) in spans.iter_mut().rev() {
        span.end = end;
        end = span.start;
    }
    spans
}

fn header_name(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    let bytes = trimmed.as_bytes();
    if bytes.first() != Some(&b'[') {
        return None;
    }
    let array = bytes.get(1) == Some(&b'[');
    let mut quote = None;
    let mut close = None;
    for (i, &c) in bytes.iter().enumerate().skip(usize::from(array) + 1) {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == b'"' || c == b'\'' => quote = Some(c),
            None if c == b']' => {
                close = Some(i);
                break;
            }
            _ => {}
        }
    }
    let close = close?;
    let mut after = trimmed[close + 1..].trim_start();
    if array {
        after = after.strip_prefix(']')?.trim_start();
    }
    if !after.is_empty() && !after.starts_with('#') {
        return None;
    }
    let name = trimmed[usize::from(array) + 1..close].trim();
    (!name.is_empty()).then(|| name.to_string())
}

fn open_multi(line: &str) -> Option<&'static str> {
    let bytes = line.as_bytes();
    let mut single = None;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if let Some(quote) = single {
            if quote == b'"' && c == b'\\' {
                i += 1;
            } else if c == quote {
                single = None;
            }
        } else {
            match c {
                b'#' => return None,
                b'"' | b'\'' => {
                    if bytes.get(i + 1) == Some(&c) && bytes.get(i + 2) == Some(&c) {
                        let delim: &'static str = if c == b'"' { "\"\"\"" } else { "'''" };
                        match line[i + 3..].find(delim) {
                            Some(at) => i += at + 3,
                            None => return Some(delim),
                        }
                    } else {
                        single = Some(c);
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    None
}

pub(super) fn table_of(spans: &[(String, Range<usize>)], line: usize) -> Option<&str> {
    spans
        .iter()
        .take_while(|(_, span)| span.start <= line)
        .last()
        .map(|(name, _)| name.as_str())
}

pub(super) fn line_key(line: &str) -> Option<&str> {
    let line = line.trim_start();
    if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
        return None;
    }
    let (key, _) = line.split_once('=')?;
    let first = key.split('.').next()?.trim();
    Some(first.trim_matches(|c| c == '"' || c == '\''))
}

pub(super) fn sets_key(line: &str, key: &str) -> bool {
    line.strip_prefix(key).is_some_and(|rest| {
        rest.is_empty()
            || rest.starts_with('=')
            || rest.chars().next().is_some_and(char::is_whitespace)
    })
}
