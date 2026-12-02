use std::fs;

use serde_json::Value;

use super::{Context, MAX_BYTES, MAX_LINES, Output, is_binary, resolve};
use crate::llm::truncate;

pub(super) mod atomic_write;
mod image;

pub(super) use image::read_image;
pub use image::{image_type, image_url_async};

const MAX_LINE_CHARS: usize = 2000;
/// Larger text files are not read whole: the file, its decoded copy and its lines would take
/// several times its size in memory. `bash` can read part of one (`sed -n`, `tail`).
pub(super) const MAX_READ: u64 = 10 * 1024 * 1024;

pub async fn read(ctx: &Context, args: &Value) -> Output {
    let Some(path) = args.get("path").and_then(Value::as_str) else {
        return Output::error("read needs `path`.");
    };
    let full = resolve(ctx, path);
    let meta = match fs::metadata(&full) {
        Ok(meta) => meta,
        Err(e) => return Output::error(format!("Could not read {path}: {e}")),
    };
    if meta.is_dir() {
        return Output::error(format!("{path} is a directory; use glob to list it."));
    }
    if !meta.file_type().is_file() {
        return Output::error(format!(
            "{path} is not a regular file (a device, FIFO or socket may block, or never end). Use bash (e.g. `cat`) to read it."
        ));
    }
    if meta.len() > MAX_READ {
        return Output::error(format!(
            "{path} is {} MB, too large to read whole. Search or read part of it with bash (`rg`/`grep`, `sed -n '1000,1100p'`, `head`, `tail`).",
            meta.len() / (1024 * 1024)
        ));
    }
    if let Some(media_type) = image_type(&full) {
        return read_image(ctx, path, &full, media_type).await;
    }
    let bytes = match fs::read(&full) {
        Ok(bytes) => bytes,
        Err(e) => return Output::error(format!("Could not read {path}: {e}")),
    };
    if is_binary(&bytes) {
        return Output::error(format!(
            "{path} is a binary file ({} bytes); not shown.",
            bytes.len()
        ));
    }
    let text = TextFile::decode(bytes).text;
    if text.is_empty() {
        return Output::ok("(empty file)");
    }

    let lines = || text.split_terminator('\n');
    let total = lines().count();
    let offset = super::uint(args, "offset").unwrap_or(1).max(1) as usize;
    if offset > total {
        return Output::error(format!(
            "Offset {offset} is beyond the end of {path} ({total} lines)."
        ));
    }
    let limit = super::uint(args, "limit").map_or(MAX_LINES, |l| (l as usize).clamp(1, MAX_LINES));

    let mut out = String::new();
    let mut entry = String::new();
    let mut last = offset - 1;
    let mut hit_bytes = false;
    for (i, line) in lines().enumerate().skip(offset - 1).take(limit) {
        entry.clear();
        if line.len() > MAX_LINE_CHARS {
            use std::fmt::Write;
            let _ = writeln!(
                entry,
                "{}\t{}… [line truncated: {} chars]",
                i + 1,
                truncate(line, MAX_LINE_CHARS),
                line.len()
            );
        } else {
            use std::fmt::Write;
            let _ = writeln!(entry, "{}\t{line}", i + 1);
        }
        if !out.is_empty() && out.len() + entry.len() > MAX_BYTES {
            hit_bytes = true;
            break;
        }
        out.push_str(&entry);
        last = i + 1;
    }
    let brief = match (offset, total) {
        (1, 1) => "1 line".to_string(),
        (1, _) if last == total => format!("{total} lines"),
        _ => format!("lines {offset}-{last} of {total}"),
    };
    if last < total {
        let why = if hit_bytes { " (50KB limit)" } else { "" };
        out.push_str(&format!(
            "[Showing lines {offset}-{last} of {total}{why}. Use offset={} to continue.]",
            last + 1
        ));
    }
    Output::ok(out).brief(brief)
}

/// The first and last line a text `read` returned, from the brief it wrote above; None for
/// anything else (an error, an image, an empty file).
pub fn read_span(brief: &str) -> Option<(usize, usize)> {
    if brief == "1 line" {
        return Some((1, 1));
    }
    if let Some(total) = brief.strip_suffix(" lines") {
        return Some((1, total.parse().ok()?));
    }
    let (range, _) = brief.strip_prefix("lines ")?.split_once(" of ")?;
    let (first, last) = range.split_once('-')?;
    Some((first.parse().ok()?, last.parse().ok()?))
}

pub fn write(ctx: &Context, args: &Value) -> Output {
    let (Some(path), Some(content)) = (
        args.get("path").and_then(Value::as_str),
        args.get("content").and_then(Value::as_str),
    ) else {
        return Output::error("write needs `path` and `content`.");
    };
    let full = resolve(ctx, path);
    let existed = full.exists();
    if let Some(parent) = full.parent()
        && let Err(e) = fs::create_dir_all(parent)
    {
        return Output::error(format!("Could not create {}: {e}", parent.display()));
    }
    if let Err(e) = atomic_write::write(&full, content.as_bytes()) {
        return Output::error(format!("Could not write {path}: {e}"));
    }
    let verb = if existed { "Overwrote" } else { "Created" };
    let lines = content.lines().count();
    Output::ok(format!("{verb} {path} ({}).", super::count(lines, "line"))).brief(format!(
        "{} {}",
        verb.to_lowercase(),
        super::count(lines, "line")
    ))
}

/// A text file as read and edit see it: BOM removed, and CRLF shown as LF when every line
/// ends in CRLF, so both tools work on the same view and writes restore the original form.
pub struct TextFile {
    pub text: String,
    bom: bool,
    crlf: bool,
}

impl TextFile {
    pub fn decode(bytes: Vec<u8>) -> Self {
        let raw = match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
        };
        let (bom, raw) = match raw.strip_prefix('\u{feff}') {
            Some(rest) => (true, rest.to_string()),
            None => (false, raw),
        };
        let mut newlines = 0;
        let mut all_crlf = true;
        for (i, _) in raw.match_indices('\n') {
            newlines += 1;
            if i == 0 || raw.as_bytes()[i - 1] != b'\r' {
                all_crlf = false;
            }
        }
        let crlf = newlines > 0 && all_crlf;
        let text = if crlf { raw.replace("\r\n", "\n") } else { raw };
        Self { text, bom, crlf }
    }

    pub fn encode(&self, text: &str) -> String {
        let body = if self.crlf {
            text.replace('\n', "\r\n")
        } else {
            text.to_string()
        };
        if self.bom {
            format!("\u{feff}{body}")
        } else {
            body
        }
    }
}

#[cfg(test)]
mod tests;
