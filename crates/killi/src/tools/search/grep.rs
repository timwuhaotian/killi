use std::borrow::Cow;
use std::fmt::Write;

use super::*;

#[derive(PartialEq)]
enum Mode {
    Content,
    Files,
    Count,
}

fn match_ranges(
    regex: &Regex,
    text: &str,
    last_line: usize,
) -> impl Iterator<Item = (usize, usize)> {
    let mut starts = vec![0];
    starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
    let line_of = move |offset: usize| starts.partition_point(|&s| s <= offset).saturating_sub(1);
    regex.find_iter(text).map(move |m| {
        let first = line_of(m.start()).min(last_line);
        (
            first,
            line_of(m.end().saturating_sub(1).max(m.start())).clamp(first, last_line),
        )
    })
}

#[derive(Default)]
struct SkippedLarge {
    count: usize,
    examples: Vec<String>,
}

impl SkippedLarge {
    fn record(&mut self, cwd: &Path, path: &Path) {
        self.count += 1;
        if self.examples.len() < 3 {
            self.examples
                .push(path.strip_prefix(cwd).unwrap_or(path).display().to_string());
        }
    }

    fn note(&self) -> Option<String> {
        (self.count > 0).then(|| {
            format!(
                "Skipped {} file{} over {} MB: {}{} — search them with bash (`rg`/`grep`).",
                self.count,
                if self.count == 1 { "" } else { "s" },
                MAX_FILE_SIZE / (1024 * 1024),
                self.examples.join(", "),
                if self.count > self.examples.len() {
                    " …"
                } else {
                    ""
                }
            )
        })
    }
}

fn text_reader(path: &Path) -> io::Result<Option<BufReader<File>>> {
    let mut reader = BufReader::new(File::open(path)?);
    if is_binary(reader.fill_buf()?) {
        return Ok(None);
    }
    Ok(Some(reader))
}

fn next_line<'b>(
    reader: &mut impl BufRead,
    buf: &'b mut Vec<u8>,
) -> io::Result<Option<Cow<'b, str>>> {
    buf.clear();
    if reader.read_until(b'\n', buf)? == 0 {
        return Ok(None);
    }
    if buf.last() == Some(&b'\n') {
        buf.pop();
        if buf.last() == Some(&b'\r') {
            buf.pop();
        }
    }
    Ok(Some(String::from_utf8_lossy(buf)))
}

struct PreviousLine {
    number: usize,
    text: String,
    matched: bool,
}

impl PreviousLine {
    fn new(number: usize, text: String, matched: bool) -> Self {
        let text = if text.len() > MAX_MATCH_LINE {
            format!("{}… [truncated]", truncate(&text, MAX_MATCH_LINE))
        } else {
            text
        };
        Self {
            number,
            text,
            matched,
        }
    }
}

struct Block {
    text: String,
    named: bool,
}

impl Block {
    fn new(first: usize, context: usize, printed: Option<usize>) -> Self {
        let from = first.saturating_sub(context);
        let mut text = String::new();
        if context > 0 && printed.is_some_and(|p| from > p + 1) {
            text.push_str("--\n");
        }
        Self {
            text,
            named: printed.is_some_and(|p| from <= p),
        }
    }

    fn line(&mut self, path: &str, line: &PreviousLine) {
        let sep = if line.matched { ':' } else { '-' };
        let number = line.number + 1;
        if self.named {
            let _ = writeln!(self.text, "{sep}{number}{sep} {}", line.text);
        } else {
            self.named = true;
            let _ = writeln!(self.text, "{path}{sep}{number}{sep} {}", line.text);
        }
    }
}

fn multiline_content(
    text: &str,
    regex: &Regex,
    context: usize,
    path: &str,
    page: &mut Page,
) -> Result<(), Stop> {
    let mut printed = None;
    let mut start = 0;
    let lines: Vec<_> = text.lines().collect();
    let mut ranges = match_ranges(regex, text, lines.len() - 1).peekable();
    while let Some((first, last)) = ranges.next() {
        let selected = page.select()?;
        let next = ranges.peek().map_or(lines.len(), |r| r.0);
        let context_end = (last + context + 1).min(next);
        if !selected {
            start = context_end;
            continue;
        }
        let end = context_end.max(last + 1);
        let mut chunk = Block::new(first, context, printed);
        let from = first.saturating_sub(context).max(start);
        for (number, text) in lines.iter().enumerate().take(end).skip(from) {
            let line = PreviousLine::new(
                number,
                (*text).to_string(),
                (first..=last).contains(&number),
            );
            chunk.line(path, &line);
            if chunk.text.len() > MAX_BYTES {
                break;
            }
        }
        page.emit(&chunk.text)?;
        start = end;
        printed = Some(last + context);
    }
    Ok(())
}

pub(super) fn stream_content(
    reader: &mut impl BufRead,
    regex: &Regex,
    context: usize,
    path: &str,
    page: &mut Page,
) -> io::Result<FileResult> {
    let mut buf = Vec::new();
    let mut previous = VecDeque::new();
    let mut pending: Option<Block> = None;
    let mut printed = None;
    let mut through = None;
    let mut number = 0;
    let stop = loop {
        let Some(text) = next_line(reader, &mut buf)? else {
            break pending.and_then(|chunk| page.emit(&chunk.text).err());
        };
        let matched = regex.is_match(&text);
        if matched {
            if let Some(chunk) = pending.take()
                && let Err(stop) = page.emit(&chunk.text)
            {
                break Some(stop);
            }
            through = Some(number + context);
            match page.select() {
                Err(stop) => break Some(stop),
                Ok(false) => previous.clear(),
                Ok(true) => {
                    let mut chunk = Block::new(number, context, printed);
                    for line in previous.drain(..) {
                        chunk.line(path, &line);
                    }
                    chunk.line(path, &PreviousLine::new(number, text.into_owned(), true));
                    printed = through;
                    pending = Some(chunk);
                }
            }
        } else if through.is_some_and(|end| number <= end) {
            if let Some(chunk) = pending.as_mut() {
                chunk.line(path, &PreviousLine::new(number, text.into_owned(), false));
            }
        } else if context > 0 {
            previous.push_back(PreviousLine::new(number, text.into_owned(), false));
            if previous.len() > context {
                previous.pop_front();
            }
        }
        if through == Some(number)
            && let Some(chunk) = pending.take()
            && let Err(stop) = page.emit(&chunk.text)
        {
            break Some(stop);
        }
        number += 1;
    };
    Ok(FileResult { matches: 0, stop })
}

fn stream_matches(
    reader: &mut impl BufRead,
    regex: &Regex,
    files_only: bool,
) -> io::Result<FileResult> {
    let mut buf = Vec::new();
    let mut matches = 0;
    while let Some(line) = next_line(reader, &mut buf)? {
        if regex.is_match(&line) {
            matches += 1;
            if files_only {
                break;
            }
        }
    }
    Ok(FileResult {
        matches,
        stop: None,
    })
}

pub(super) struct Page {
    skip: u64,
    limit: usize,
    pub(super) shown: usize,
    pub(super) out: String,
    truncated: bool,
}

impl Page {
    pub(super) fn new(skip: u64, limit: usize) -> Self {
        Self {
            skip,
            limit,
            shown: 0,
            out: String::new(),
            truncated: false,
        }
    }

    fn select(&mut self) -> Result<bool, Stop> {
        if self.skip > 0 {
            self.skip -= 1;
            return Ok(false);
        }
        if self.truncated {
            return Err(Stop::Bytes);
        }
        if self.shown == self.limit {
            return Err(Stop::Limit);
        }
        Ok(true)
    }

    fn emit(&mut self, text: &str) -> Result<(), Stop> {
        if self.out.len() + text.len() > MAX_BYTES {
            if self.shown != 0 {
                return Err(Stop::Bytes);
            }
            let prefix = truncate(text, MAX_BYTES);
            let end = prefix.rfind('\n').map_or(prefix.len(), |i| i + 1);
            self.out.push_str(&prefix[..end]);
            self.truncated = true;
        } else {
            self.out.push_str(text);
        }
        self.shown += 1;
        Ok(())
    }

    fn file(&mut self, mode: &Mode, path: &str, count: usize) -> Result<(), Stop> {
        if count == 0 || !self.select()? {
            return Ok(());
        }
        if *mode == Mode::Files {
            self.emit(&format!("{path}\n"))
        } else {
            self.emit(&format!("{path}:{count}\n"))
        }
    }
}

pub(super) fn grep_blocking(cwd: &Path, root: &Path, args: &Value) -> Output {
    let Some(pattern) = args.get("pattern").and_then(Value::as_str) else {
        return Output::error("grep needs `pattern`.");
    };
    let flag = |key: &str| args.get(key).and_then(Value::as_bool).unwrap_or(false);
    let multiline = flag("multiline");
    let regex = match RegexBuilder::new(pattern)
        .case_insensitive(flag("ignore_case"))
        .multi_line(multiline)
        .dot_matches_new_line(multiline)
        .build()
    {
        Ok(regex) => regex,
        Err(e) => return Output::error(format!("Invalid regex: {e}")),
    };
    let mode = match args.get("output").and_then(Value::as_str) {
        Some("files") => Mode::Files,
        Some("count") => Mode::Count,
        _ => Mode::Content,
    };
    let context = super::uint(args, "context").map_or(0, |c| c.min(MAX_CONTEXT) as usize);
    let limit = super::uint(args, "limit").map_or(DEFAULT_MATCHES, |l| l.max(1) as usize);
    let walk = match walker(root, args.get("glob").and_then(Value::as_str)) {
        Ok(walk) => walk,
        Err(message) => return Output::error(message),
    };

    let offset = super::uint(args, "offset").unwrap_or(0);
    let mut page = Page::new(offset, limit);
    let mut stopped = None;
    let mut notes = Vec::new();
    let mut errors = SearchErrors::default();
    let mut skipped = SkippedLarge::default();
    let mut scanned_files = 0;
    let mut scanned_bytes = 0_u64;
    let mut scan_limited = false;
    for entry in walk {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                let path = walk_error_path(&error).unwrap_or(root).to_path_buf();
                errors.record(cwd, &path, error);
                continue;
            }
        };
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        let metadata = match entry.metadata() {
            Ok(metadata) => metadata,
            Err(error) => {
                errors.record(cwd, entry.path(), error);
                continue;
            }
        };
        if metadata.len() > MAX_FILE_SIZE {
            skipped.record(cwd, entry.path());
            continue;
        }
        if scanned_files == MAX_SCAN_FILES
            || scanned_bytes.saturating_add(metadata.len()) > MAX_SCAN_BYTES
        {
            scan_limited = true;
            break;
        }
        scanned_files += 1;
        scanned_bytes += metadata.len();
        let shown_path = entry
            .path()
            .strip_prefix(cwd)
            .unwrap_or(entry.path())
            .display()
            .to_string();
        if multiline {
            let bytes = match std::fs::read(entry.path()) {
                Ok(bytes) => bytes,
                Err(error) => {
                    errors.record(cwd, entry.path(), error);
                    continue;
                }
            };
            if is_binary(&bytes) {
                continue;
            }
            let text = String::from_utf8_lossy(&bytes);
            if text.is_empty() {
                continue;
            }
            let result = if mode == Mode::Content {
                multiline_content(&text, &regex, context, &shown_path, &mut page)
            } else {
                let count = if mode == Mode::Files {
                    usize::from(regex.is_match(&text))
                } else {
                    regex.find_iter(&text).count()
                };
                page.file(&mode, &shown_path, count)
            };
            if let Err(stop) = result {
                stopped = Some(stop);
                break;
            }
            continue;
        }
        let mut reader = match text_reader(entry.path()) {
            Ok(Some(reader)) => reader,
            Ok(None) => continue,
            Err(error) => {
                errors.record(cwd, entry.path(), error);
                continue;
            }
        };
        let result = if mode == Mode::Content {
            stream_content(&mut reader, &regex, context, &shown_path, &mut page)
        } else {
            stream_matches(&mut reader, &regex, mode == Mode::Files)
        };
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                errors.record(cwd, entry.path(), error);
                continue;
            }
        };
        if let Some(stop) = result.stop {
            stopped = Some(stop);
            break;
        }
        if mode != Mode::Content
            && let Err(stop) = page.file(&mode, &shown_path, result.matches)
        {
            stopped = Some(stop);
            break;
        }
    }
    let shown = page.shown;
    let mut out = page.out;
    if let Some(stop) = stopped {
        let cap = match stop {
            Stop::Limit if mode == Mode::Content => format!("{limit} matches"),
            Stop::Limit => format!("{limit} files"),
            Stop::Bytes => "50KB".into(),
        };
        notes.push(format!(
            "{cap} limit reached. Use offset={} to continue.",
            offset + shown as u64
        ));
    }
    if page.truncated {
        notes.push("One match exceeded 50KB and was truncated; use read for its full text.".into());
    }
    if scan_limited {
        notes.push(format!("Search incomplete: internal scan work limit reached ({MAX_SCAN_FILES} files or 1GiB); narrow the pattern or path."));
    }
    if let Some(note) = skipped.note() {
        notes.push(note);
    }
    if let Some(note) = errors.note() {
        notes.push(note);
    }
    let incomplete = scan_limited || errors.count > 0 || skipped.count > 0;
    if shown == 0 {
        let mut text = "No matches found.".to_string();
        if !notes.is_empty() {
            text.push_str(&format!("\n[{}]", notes.join(" ")));
        }
        return if incomplete {
            Output::error(text)
        } else {
            Output::ok(text)
        };
    }
    if !notes.is_empty() {
        out.push_str(&format!("[{}]", notes.join(" ")));
    }
    let brief = match mode {
        Mode::Content => format!("{shown} match{}", if shown == 1 { "" } else { "es" }),
        _ => format!("{shown} file{}", if shown == 1 { "" } else { "s" }),
    };
    Output::ok(out.trim_end().to_string()).brief(brief)
}
