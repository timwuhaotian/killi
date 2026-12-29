use super::*;

pub(super) const NEAR_REPEAT_WARN_AT: u32 = 3;

#[derive(Default)]
pub(super) struct NearRepeats {
    counts: HashMap<u64, u32>,
    reasoning: Option<(u64, u32)>,

    reads: HashMap<String, (Vec<(usize, usize)>, u32)>,
}

impl NearRepeats {
    pub(super) fn clear(&mut self) {
        self.reasoning = None;
        self.counts.clear();
        self.reads.clear();
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.reasoning.is_none() && self.counts.is_empty() && self.reads.is_empty()
    }

    pub(super) fn note_reasoning(&mut self, fingerprint: Option<u64>) -> u32 {
        self.reasoning = fingerprint.map(|hash| {
            let count = match self.reasoning {
                Some((previous, count)) if previous == hash => count + 1,
                _ => 1,
            };
            (hash, count)
        });
        self.reasoning.map_or(0, |(_, count)| count)
    }

    pub(super) fn forget_reads(&mut self) {
        self.reads.clear();
    }

    pub(super) fn note(&mut self, call: &ToolCall, output: &tools::Output) -> bool {
        if call.name == "read" {
            let Some(path) = parse_args(call)
                .ok()
                .and_then(|args| args["path"].as_str().map(str::to_string))
            else {
                return false;
            };
            let Some((first, last)) = tools::files::read_span(&output.brief) else {
                return false;
            };
            let (spans, count) = self.reads.entry(path).or_default();
            let seen: usize = spans
                .iter()
                .map(|&(a, b)| (b.min(last) + 1).saturating_sub(a.max(first)))
                .sum();
            spans.push((first, last));
            if seen * 2 < last + 1 - first {
                return false;
            }
            *count += 1;
            return *count == NEAR_REPEAT_WARN_AT;
        }
        let Some(key) = near_key(call) else {
            return false;
        };
        let threshold = if call.name == "bash" {
            NEAR_BASH_WARN_AT
        } else {
            NEAR_REPEAT_WARN_AT
        };
        let count = self.counts.entry(key).or_insert(0);
        *count += 1;
        *count == threshold
    }
}

pub(super) const NEAR_BASH_WARN_AT: u32 = 3;

const OUTPUT_FILTERS: [&str; 12] = [
    "tail", "head", "grep", "rg", "awk", "sed", "wc", "sort", "uniq", "cat", "less", "more",
];

pub(super) fn near_key(call: &ToolCall) -> Option<u64> {
    let args = parse_args(call).ok()?;
    let target: Cow<str> = match call.name.as_str() {
        "grep" | "glob" => {
            let path = args["path"]
                .as_str()
                .filter(|path| !path.is_empty())
                .unwrap_or(".");
            let text = |key: &str| args[key].as_str().unwrap_or_default().to_string();
            format!("{path}\0{}\0{}", text("pattern"), text("glob")).into()
        }
        "bash" => base_command(args["command"].as_str()?)?.into(),
        _ => return None,
    };
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    (&call.name, target.as_ref()).hash(&mut hasher);
    if call.name == "grep" {
        tools::uint(&args, "offset").unwrap_or(0).hash(&mut hasher);
    }
    Some(hasher.finish())
}

fn base_command(command: &str) -> Option<String> {
    let mut base = String::new();
    for (i, segment) in pipe_segments(command.trim()).into_iter().enumerate() {
        if i > 0 {
            let first = segment.split_whitespace().next().unwrap_or_default();
            if OUTPUT_FILTERS.contains(&first) {
                break;
            }
            base.push('|');
        }
        base.push_str(strip_redirects(segment).trim());
    }
    let base = base.trim();
    (!base.is_empty()).then(|| base.to_string())
}

fn pipe_segments(command: &str) -> Vec<&str> {
    let bytes = command.as_bytes();
    let mut segments = Vec::new();
    let mut start = 0;
    let mut quote = None;
    let mut escaped = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            escaped = false;
        } else if let Some(q) = quote {
            if b == b'\\' && q != b'\'' {
                escaped = true;
            } else if b == q {
                quote = None;
            }
        } else {
            match b {
                b'\'' | b'"' | b'`' => quote = Some(b),
                b'\\' => escaped = true,
                b'|' if bytes.get(i + 1) != Some(&b'|') => {
                    segments.push(&command[start..i]);
                    i += usize::from(bytes.get(i + 1) == Some(&b'&'));
                    start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    segments.push(&command[start..]);
    segments
}

fn strip_redirects(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut out = String::new();
    let mut copied = 0;
    let mut quote = None;
    let mut escaped = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            escaped = false;
        } else if let Some(q) = quote {
            if b == b'\\' && q != b'\'' {
                escaped = true;
            } else if b == q {
                quote = None;
            }
        } else if b == b'>' {
            let mut start = i;
            while start > copied
                && !bytes[start - 1].is_ascii_whitespace()
                && !matches!(bytes[start - 1], b'|' | b';' | b'&' | b'(' | b')' | b'<')
            {
                start -= 1;
            }
            if start == i || !bytes[start..i].iter().all(u8::is_ascii_digit) {
                start = i;
            }
            if start > copied && bytes[start - 1] == b'&' {
                start -= 1;
            }
            let mut end = i + 1;
            if bytes.get(end) == Some(&b'>') {
                end += 1;
            }
            end = match bytes.get(end) {
                Some(&b'&') => {
                    let mut j = end + 1;
                    while j < bytes.len() && bytes[j].is_ascii_digit() {
                        j += 1;
                    }
                    if j > end + 1 {
                        j
                    } else {
                        redirect_target(bytes, end + 1)
                    }
                }
                _ => redirect_target(bytes, end),
            };
            out.push_str(&segment[copied..start]);
            copied = end;
            i = end;
            continue;
        } else {
            match b {
                b'\'' | b'"' | b'`' => quote = Some(b),
                b'\\' => escaped = true,
                _ => {}
            }
        }
        i += 1;
    }
    out.push_str(&segment[copied..]);
    out
}

fn redirect_target(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    match bytes.get(i) {
        Some(&q @ (b'\'' | b'"')) => {
            i += 1;
            while i < bytes.len() && bytes[i] != q {
                i += usize::from(bytes[i] == b'\\' && q == b'"') + 1;
            }
            (i + 1).min(bytes.len())
        }
        _ => {
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                i += 1;
            }
            i
        }
    }
}
