use super::super::*;

/// One line of code with comments, strings, numbers and keywords colored; a rich language
/// (see `Lang::rich`) also gets its types, calls, lifetimes and attributes colored. State
/// never crosses a line, so a block comment or string spanning lines colors each on its own.
pub fn highlight(lang: Lang, line: &str) -> String {
    if lang == Lang::Diff {
        let color = match line.chars().next() {
            Some('+') if !line.starts_with("+++") => LAGOON.to_string(),
            Some('-') if !line.starts_with("---") => DANGER.to_string(),
            _ => DIM.to_string(),
        };
        return format!("{color}{line}{RESET}");
    }
    let comment = match lang {
        Lang::Rust | Lang::Js | Lang::Go => Some("//"),
        Lang::Py | Lang::Sh | Lang::Config => Some("#"),
        _ => None,
    };
    let quotes: &[char] = match lang {
        Lang::Rust | Lang::Json => &['"'],
        Lang::Js | Lang::Go => &['"', '\'', '`'],
        _ => &['"', '\''],
    };
    let words = lang.keywords();
    let types = lang.types();
    let rich = lang.rich();
    let chars: Vec<char> = line.chars().collect();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let at = |i: usize| chars.get(i).copied();
    let word_end = |from: usize| {
        chars[from..]
            .iter()
            .position(|&ch| !is_word(ch))
            .map_or(chars.len(), |p| from + p)
    };
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if let Some(marker) = comment
            && chars[i..].iter().take(marker.len()).collect::<String>() == marker
        {
            out.push_str(&format!(
                "{DIM}{}{RESET}",
                chars[i..].iter().collect::<String>()
            ));
            break;
        }
        if rich && c == '/' && at(i + 1) == Some('*') {
            let mut end = i + 2;
            while end + 1 < chars.len() && !(chars[end] == '*' && chars[end + 1] == '/') {
                end += 1;
            }
            let end = (end + 2).min(chars.len());
            out.push_str(&format!(
                "{DIM}{}{RESET}",
                chars[i..end].iter().collect::<String>()
            ));
            i = end;
            continue;
        }
        if lang == Lang::Rust
            && c == '#'
            && (at(i + 1) == Some('[') || (at(i + 1) == Some('!') && at(i + 2) == Some('[')))
        {
            let mut depth = 0usize;
            let mut end = i;
            while end < chars.len() {
                match chars[end] {
                    '[' => depth += 1,
                    ']' => {
                        depth -= 1;
                        if depth == 0 {
                            end += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                end += 1;
            }
            out.push_str(&format!(
                "{KEYWORD}{}{RESET}",
                chars[i..end].iter().collect::<String>()
            ));
            i = end;
            continue;
        }
        if lang == Lang::Js && c == '@' && at(i + 1).is_some_and(is_word) {
            let end = word_end(i + 1);
            out.push_str(&format!(
                "{KEYWORD}{}{RESET}",
                chars[i..end].iter().collect::<String>()
            ));
            i = end;
            continue;
        }
        if lang == Lang::Rust && c == '\'' {
            let end = word_end(i + 1);
            if at(i + 1) == Some('\\') || (end == i + 2 && at(end) == Some('\'')) {
                let mut close = i + 1;
                while close < chars.len() && chars[close] != '\'' {
                    close += if chars[close] == '\\' { 2 } else { 1 };
                }
                let close = (close + 1).min(chars.len());
                out.push_str(&format!(
                    "{STRING}{}{RESET}",
                    chars[i..close].iter().collect::<String>()
                ));
                i = close;
            } else if end > i + 1 {
                out.push_str(&format!(
                    "{TYPE}{}{RESET}",
                    chars[i..end].iter().collect::<String>()
                ));
                i = end;
            } else {
                out.push(c);
                i += 1;
            }
            continue;
        }
        if quotes.contains(&c) {
            let mut end = i + 1;
            while end < chars.len() && chars[end] != c {
                end += if chars[end] == '\\' { 2 } else { 1 };
            }
            let end = (end + 1).min(chars.len());
            out.push_str(&format!(
                "{STRING}{}{RESET}",
                chars[i..end].iter().collect::<String>()
            ));
            i = end;
            continue;
        }
        if c.is_ascii_digit() && (i == 0 || !is_word(chars[i - 1])) {
            let end = chars[i..]
                .iter()
                .position(|&ch| !(ch.is_alphanumeric() || ch == '.' || ch == '_'))
                .map_or(chars.len(), |p| i + p);
            out.push_str(&format!(
                "{NUMBER}{}{RESET}",
                chars[i..end].iter().collect::<String>()
            ));
            i = end;
            continue;
        }
        if is_word(c) {
            let end = word_end(i);
            let word: String = chars[i..end].iter().collect();
            if lang == Lang::Rust && matches!(word.as_str(), "r" | "br") {
                let mut open = end;
                while at(open) == Some('#') {
                    open += 1;
                }
                if at(open) == Some('"') {
                    let hashes = open - end;
                    let mut close = open + 1;
                    let raw_end = loop {
                        match chars[close..].iter().position(|&ch| ch == '"') {
                            Some(found) => {
                                close += found;
                                let after = chars[close + 1..]
                                    .iter()
                                    .take(hashes)
                                    .take_while(|&&ch| ch == '#')
                                    .count();
                                if after == hashes {
                                    break close + 1 + hashes;
                                }
                                close += 1;
                            }
                            None => break chars.len(),
                        }
                    };
                    out.push_str(&format!(
                        "{STRING}{}{RESET}",
                        chars[i..raw_end].iter().collect::<String>()
                    ));
                    i = raw_end;
                    continue;
                }
            }
            let called = rich
                && (at(end) == Some('(')
                    || lang == Lang::Rust
                        && at(end) == Some('!')
                        && matches!(at(end + 1), Some('(' | '[' | '{')));
            if words.contains(&word.as_str()) {
                out.push_str(&format!("{KEYWORD}{word}{RESET}"));
            } else if rich
                && (types.contains(&word.as_str())
                    || word.chars().next().is_some_and(char::is_uppercase))
            {
                out.push_str(&format!("{TYPE}{word}{RESET}"));
            } else if called {
                out.push_str(&format!("{CALL}{word}{RESET}"));
            } else {
                out.push_str(&word);
            }
            i = end;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}
