use super::braces::{self, Budget};

const ENV_NAMES: &[&str] = &["HOME", "USER", "LOGNAME", "TMPDIR", "PWD"];

pub(crate) struct Word {
    pub text: String,

    pub unseen: bool,

    pub opaque: bool,
}

pub(super) type Char = (char, bool);

#[derive(Default)]
pub(super) struct Raw {
    pub chars: Vec<Char>,

    pub unknown: bool,
}

pub(crate) fn unquote_words(segment: &str) -> Option<Vec<String>> {
    Some(read(segment)?.into_iter().map(text).collect())
}

pub(super) fn words(segment: &str, budget: &mut Budget) -> Option<Vec<Word>> {
    Some(
        braces::expand(read(segment)?, budget)?
            .into_iter()
            .map(|word| Word {
                unseen: word.unknown || glob_flag(&word.chars),
                opaque: word.unknown || word.chars.iter().any(|&(c, quoted)| !quoted && is_glob(c)),
                text: text(word),
            })
            .collect(),
    )
}

fn text(word: Raw) -> String {
    word.chars.into_iter().map(|(c, _)| c).collect()
}

fn read(segment: &str) -> Option<Vec<Raw>> {
    let chars: Vec<char> = segment.chars().collect();
    let mut words: Vec<Raw> = Vec::new();
    let mut word = Raw::default();
    let mut in_word = false;

    let mut redirected = false;
    let finish =
        |words: &mut Vec<Raw>, word: &mut Raw, in_word: &mut bool, redirected: &mut bool| {
            if std::mem::take(in_word) {
                let word = std::mem::take(word);
                if !std::mem::take(redirected) {
                    words.push(word);
                }
            }
        };
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        match c {
            ' ' | '\t' => {
                finish(&mut words, &mut word, &mut in_word, &mut redirected);
                at += 1;
                continue;
            }

            '>' | '&' if redirected && !in_word => return None,
            '&' if chars.get(at + 1) == Some(&'>') => {
                finish(&mut words, &mut word, &mut in_word, &mut redirected);
                at = harmless_output(&chars, at + 2, true)?;
                continue;
            }
            ';' | '|' | '&' | '\n' | '(' | ')' => return None,
            '#' if !in_word => {
                at = (at..chars.len())
                    .find(|&i| chars[i] == '\n')
                    .unwrap_or(chars.len());
                continue;
            }
            '\\' => {
                match chars.get(at + 1) {
                    Some('\n') => {
                        at += 2;
                        continue;
                    }
                    Some(&next) => word.chars.push((next, true)),
                    None => word.chars.push(('\\', true)),
                }
                at += 2;
            }
            '\'' => {
                let close = (at + 1..chars.len()).find(|&i| chars[i] == '\'')?;
                word.chars
                    .extend(chars[at + 1..close].iter().map(|&c| (c, true)));
                at = close + 1;
            }
            '"' => at = double_quoted(&chars, at + 1, &mut word)?,
            '$' if chars.get(at + 1) == Some(&'\'') => {
                at = ansi_quoted(&chars, at + 2, &mut word.chars)?
            }
            '$' if chars.get(at + 1) == Some(&'"') => {
                at = double_quoted(&chars, at + 2, &mut word)?
            }
            '$' => at = dollar(&chars, at, &mut word, false)?,
            '`' => return None,
            '>' => {
                let fd = in_word && !redirected && is_fd(&word.chars);
                if fd {
                    if !matches!(word.chars[..], [('1' | '2', _)]) {
                        return None;
                    }
                    word = Raw::default();
                    in_word = false;
                }
                finish(&mut words, &mut word, &mut in_word, &mut redirected);
                at = harmless_output(&chars, at + 1, false)?;
                continue;
            }
            '<' => {
                match chars.get(at + 1) {
                    Some('(' | '>') => return None,
                    Some('<') if chars.get(at + 2) != Some(&'<') => return None,
                    _ => {}
                }
                if is_fd(&word.chars) {
                    word = Raw::default();
                    in_word = false;
                }
                finish(&mut words, &mut word, &mut in_word, &mut redirected);
                at += 1;
                while matches!(chars.get(at), Some('<' | '&')) {
                    at += 1;
                }
                redirected = true;
                continue;
            }
            _ => {
                word.chars.push((c, false));
                at += 1;
            }
        }
        in_word = true;
    }
    finish(&mut words, &mut word, &mut in_word, &mut redirected);
    Some(words)
}

fn is_fd(word: &[Char]) -> bool {
    !word.is_empty()
        && word
            .iter()
            .all(|&(c, quoted)| !quoted && c.is_ascii_digit())
}

fn harmless_output(chars: &[char], mut at: usize, both: bool) -> Option<usize> {
    let ends = |at: usize| matches!(chars.get(at), None | Some(' ' | '\t'));
    if !both && chars.get(at) == Some(&'&') {
        return (matches!(chars.get(at + 1), Some('1' | '2')) && ends(at + 2)).then_some(at + 2);
    }
    if chars.get(at) == Some(&'>') {
        at += 1;
    }
    while matches!(chars.get(at), Some(' ' | '\t')) {
        at += 1;
    }
    let end = at + "/dev/null".len();
    (chars.get(at..end)?.iter().copied().eq("/dev/null".chars()) && ends(end)).then_some(end)
}

fn double_quoted(chars: &[char], mut at: usize, word: &mut Raw) -> Option<usize> {
    loop {
        match *chars.get(at)? {
            '"' => return Some(at + 1),
            '\\' => match chars.get(at + 1) {
                Some('\n') => at += 2,
                Some(&next @ ('$' | '`' | '"' | '\\')) => {
                    word.chars.push((next, true));
                    at += 2;
                }
                _ => {
                    word.chars.push(('\\', true));
                    at += 1;
                }
            },
            '`' => return None,
            '$' if chars.get(at + 1) == Some(&'"') => {
                word.chars.push(('$', true));
                at += 1;
            }
            '$' => at = dollar(chars, at, word, true)?,
            c => {
                word.chars.push((c, true));
                at += 1;
            }
        }
    }
}

fn ansi_quoted(chars: &[char], mut at: usize, word: &mut Vec<Char>) -> Option<usize> {
    loop {
        match *chars.get(at)? {
            '\'' => return Some(at + 1),
            '\\' => {
                let decoded = match *chars.get(at + 1)? {
                    c @ ('\\' | '\'' | '"' | '?') => c,
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    'a' => '\x07',
                    'b' => '\x08',
                    'e' | 'E' => '\x1b',
                    'f' => '\x0c',
                    'v' => '\x0b',
                    _ => return None,
                };
                word.push((decoded, true));
                at += 2;
            }
            c => {
                word.push((c, true));
                at += 1;
            }
        }
    }
}

fn dollar(chars: &[char], at: usize, word: &mut Raw, quoted: bool) -> Option<usize> {
    let name_char = |c: &char| c.is_ascii_alphanumeric() || *c == '_';
    let (name, end) = match chars.get(at + 1) {
        Some('{') => {
            let close = (at + 2..chars.len()).find(|&i| chars[i] == '}')?;
            (&chars[at + 2..close], close + 1)
        }
        Some(c) if c.is_ascii_alphabetic() || *c == '_' => {
            let len = chars[at + 1..].iter().take_while(|c| name_char(c)).count();
            (&chars[at + 1..at + 1 + len], at + 1 + len)
        }
        Some('?' | '$' | '#' | '!') => {
            word.chars.push(('0', true));
            return Some(at + 2);
        }
        Some(c) if c.is_ascii_digit() || matches!(c, '(' | '[' | '@' | '*' | '-') => return None,
        _ => {
            word.chars.push(('$', quoted));
            return Some(at + 1);
        }
    };
    let name_text: String = name.iter().collect();
    if let Some(index) = name_text
        .strip_prefix("PIPESTATUS[")
        .and_then(|rest| rest.strip_suffix(']'))
        && !index.is_empty()
        && index.chars().all(|c| c.is_ascii_digit())
    {
        word.chars.push(('0', true));
        return Some(end);
    }
    let valid = name
        .first()
        .is_some_and(|c| c.is_ascii_alphabetic() || *c == '_')
        && name.iter().all(name_char)
        && name != ['_'];
    if !valid {
        return None;
    }
    let value = ENV_NAMES
        .contains(&name_text.as_str())
        .then(|| std::env::var(&name_text).unwrap_or_default())
        .filter(|value| {
            quoted
                || (name_text != "PWD"
                    && !value
                        .chars()
                        .any(|c| c.is_whitespace() || matches!(c, '*' | '?' | '[' | '{')))
        });
    match value {
        Some(value) => word.chars.extend(value.chars().map(|c| (c, true))),
        None => {
            word.chars.extend(chars[at..end].iter().map(|&c| (c, true)));
            word.unknown = true;
        }
    }
    Some(end)
}

fn glob_flag(word: &[Char]) -> bool {
    let Some(glob) = word.iter().position(|&(c, quoted)| !quoted && is_glob(c)) else {
        return false;
    };
    glob == 0 || word[0].0 == '-'
}

fn is_glob(c: char) -> bool {
    matches!(c, '*' | '?' | '[')
}
