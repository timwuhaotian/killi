use super::*;
use std::fmt::Write;

const EARLIER: &str = "Earlier user requests: ";
const INCOMPLETE: &str = "Some omitted request text could not be saved or retrieved.";

pub(super) fn render(ctx: &tools::Context, old: &[Value]) -> (String, String) {
    let prompts = crate::session::user_prompts(old);
    let mut remaining = KEPT_PROMPTS_CHARS;
    let mut start = prompts.len();
    for prompt in prompts.iter().rev() {
        let size = prompt.chars().take(KEPT_PROMPT_CHARS).count();
        if size > remaining {
            break;
        }
        remaining -= size;
        start -= 1;
    }
    let (omitted, kept) = prompts.split_at(start);
    let header = old
        .get(1)
        .filter(|message| message["role"] == "user")
        .and_then(|message| message["content"].as_str())
        .filter(|text| text.starts_with(crate::session::COMPACTED_MARK))
        .and_then(|text| text.split_once("<user-requests>"))
        .filter(|(header, _)| !header.contains("<summary>"))
        .map_or("", |(header, _)| header);
    let mut incomplete = header.lines().any(|line| line == INCOMPLETE);
    let mut archive = header
        .lines()
        .find_map(|line| line.strip_prefix(EARLIER))
        .map(PathBuf::from);
    if let Some(path) = &archive
        && !local_archive(ctx, path)
    {
        archive = None;
        incomplete = true;
    }
    if !omitted.is_empty() {
        match save_omitted(ctx, archive.as_deref(), omitted) {
            Some(path) => archive = Some(path),
            None => incomplete = true,
        }
    }
    let mut requests = String::new();
    for prompt in kept {
        let saved = cut_at(prompt).and_then(|_| {
            let saved = tools::spill(ctx, "request", prompt);
            incomplete |= saved.is_none();
            saved
        });
        let text = kept_prompt(prompt, saved.as_deref());
        let _ = writeln!(requests, "<request>\n{text}\n</request>");
    }
    let mut note = String::new();
    if let Some(path) = archive {
        let _ = write!(
            note,
            "\n{EARLIER}{}\nRead this {} for the omitted requests.",
            path.display(),
            if is_index(&path) {
                "list of files"
            } else {
                "file"
            }
        );
    }
    if incomplete {
        let _ = write!(note, "\n{INCOMPLETE}");
    }
    (note, requests)
}

fn is_index(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("request-index-"))
}

fn local_archive(ctx: &tools::Context, path: &Path) -> bool {
    path.parent() == Some(ctx.spill_dir.as_path())
        && (is_index(path)
            || path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("requests-")))
        && path.symlink_metadata().is_ok_and(|meta| meta.is_file())
}

fn save_omitted(
    ctx: &tools::Context,
    previous: Option<&Path>,
    omitted: &[String],
) -> Option<PathBuf> {
    let mut text = String::new();
    for prompt in omitted {
        let _ = writeln!(text, "<request>\n{prompt}\n</request>");
    }
    let batch = tools::spill(ctx, "requests", &text)?;
    let Some(previous) = previous else {
        return Some(batch);
    };
    let mut index = if is_index(previous) {
        std::fs::read_to_string(previous).ok()?
    } else {
        format!("{}\n", previous.display())
    };
    let _ = writeln!(index, "{}", batch.display());
    tools::spill(ctx, "request-index", &index)
}
