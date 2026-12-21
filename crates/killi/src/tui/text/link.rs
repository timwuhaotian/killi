use super::link_open;

pub const LINK_CLOSE: &str = "\x1b]8;;\x1b\\";

fn safe_link(url: &str) -> bool {
    (url.starts_with("http://") || url.starts_with("https://"))
        && !url
            .bytes()
            .any(|b| b <= 0x20 || b == 0x7f || b == 0x1b || b == 0x07)
}

pub fn hyperlink(url: &str, styled: &str) -> String {
    if safe_link(url) {
        format!("{}{styled}{LINK_CLOSE}", link_open(url))
    } else {
        styled.to_string()
    }
}

pub(crate) fn is_link_open(seq: &str) -> bool {
    seq.starts_with("\x1b]8;;") && seq != LINK_CLOSE
}

pub(crate) fn is_link_close(seq: &str) -> bool {
    seq == LINK_CLOSE
}

pub(crate) fn escape_len(text: &str) -> usize {
    debug_assert!(text.starts_with('\x1b'));
    let after = &text[1..];
    let Some(second) = after.chars().next() else {
        return 1;
    };
    match second {
        '[' => {
            let mut len = 1 + second.len_utf8();
            let mut rest = &after[second.len_utf8()..];
            loop {
                let Some(c) = rest.chars().next() else {
                    return text.len();
                };
                if ('\x30'..='\x3f').contains(&c) || ('\x20'..='\x2f').contains(&c) {
                    len += c.len_utf8();
                    rest = &rest[c.len_utf8()..];
                } else if ('\x40'..='\x7e').contains(&c) {
                    return len + c.len_utf8();
                } else {
                    return len;
                }
            }
        }
        ']' | 'P' | 'X' | '^' | '_' => {
            let mut len = 1 + second.len_utf8();
            let mut rest = &after[second.len_utf8()..];
            loop {
                let Some(c) = rest.chars().next() else {
                    return text.len();
                };
                if c == '\x07' {
                    return len + 1;
                }
                if c == '\x1b' && rest[1..].starts_with('\\') {
                    return len + 2;
                }
                if c.is_control() {
                    return len;
                }
                len += c.len_utf8();
                rest = &rest[c.len_utf8()..];
            }
        }
        _ => 1 + second.len_utf8(),
    }
}
