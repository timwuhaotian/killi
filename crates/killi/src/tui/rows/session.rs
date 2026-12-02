use super::super::*;

pub(in crate::tui) fn first_sentence(text: &str) -> String {
    let text = text.trim().replace('\n', " ");
    let end = text.find(['.', '。', '!', '?']).map_or(text.len(), |i| {
        i + text[i..].chars().next().map_or(1, char::len_utf8)
    });
    crate::llm::truncate(&text[..end], 100).to_string()
}

/// A banner label, dimmed and padded so the values beside it line up.
pub(in crate::tui) fn label(name: &str) -> String {
    format!("{DIM}{name:<6}{RESET} ")
}

/// The banner's rows under the model and folder, in the same column: the instruction files and
/// what they cost, saved memory, skills, MCP servers, a custom prompt and what is noted for
/// later.
pub(in crate::tui) fn overview_rows(overview: &Overview) -> Vec<String> {
    let mut rows = Vec::new();
    if !overview.instructions.is_empty() {
        let names: Vec<String> = overview
            .instructions
            .iter()
            .map(|path| tilde(path))
            .collect();
        rows.push(format!(
            "{}{} {DIM}·{RESET} {TOKENS}~{}{RESET} {DIM}tokens{RESET}",
            label("rules"),
            names.join(", "),
            short(overview.instruction_tokens as u64)
        ));
    }
    if overview.memory > 0 {
        rows.push(format!(
            "{}{} saved {DIM}·{RESET} {LAGOON}/memory{RESET}",
            label("memory"),
            overview.memory
        ));
    }
    if overview.skills > 0 {
        rows.push(format!("{}{}", label("skills"), overview.skills));
    }
    if !overview.mcp.is_empty() {
        rows.push(format!("{}{}", label("mcp"), overview.mcp.join(", ")));
    }
    if overview.custom_prompt {
        rows.push(format!(
            "{}custom {DIM}· [prompt] in config.toml{RESET}",
            label("prompt")
        ));
    }
    if overview.later > 0 {
        rows.push(format!(
            "{}{} noted {DIM}·{RESET} {LAGOON}/later{RESET}",
            label("later"),
            overview.later
        ));
    }
    rows
}

/// The keys worth knowing, each in lagoon with what it does dimmed beside it. Shift+Enter
/// starts a new line only when the terminal speaks the kitty keyboard protocol; Ctrl+J does.
pub(in crate::tui) fn key_hints(enhanced: bool) -> Vec<String> {
    let newline = if enhanced { "Shift+Enter" } else { "Ctrl+J" };
    [
        ("/", "commands and skills"),
        ("@", "files"),
        (newline, "new line"),
        ("Shift+Tab", "plan mode"),
        ("Esc", "interrupts"),
    ]
    .iter()
    .map(|(key, what)| format!("{LAGOON}{key}{RESET} {DIM}{what}{RESET}"))
    .collect()
}

/// `path` cut from the left to fit `room` columns, at a folder boundary where there is one:
/// `…/code/killi`, not `…hnet.com.sg/code/killi`.
pub(in crate::tui) fn shorten_path(path: &str, room: usize) -> String {
    if text::width(path) <= room {
        return path.to_string();
    }
    let tail: String = path
        .chars()
        .rev()
        .take(room.saturating_sub(1))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    match tail.find('/') {
        Some(at) => format!("…{}", &tail[at..]),
        None => format!("…{tail}"),
    }
}

/// `path` with the home folder as `~`.
pub(in crate::tui) fn tilde(path: &Path) -> String {
    match path.strip_prefix(crate::config::home()) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// The text `/session` copies: enough for another agent to find the log and know how to
/// read it, with the session's numbers and prompts so the reader knows what it is looking at.
#[allow(clippy::too_many_arguments)]
pub(in crate::tui) fn handoff(
    id: &str,
    log: &Path,
    cwd: &str,
    model: &str,
    effort: &str,
    prompts: &[String],
    stats: &crate::agent::Stats,
    later: Option<(PathBuf, usize)>,
) -> String {
    let usage = &stats.usage;
    let cached = usage.cached * 100 / usage.prompt.max(1);
    let plural = |n: usize, word: &str| crate::tools::count(n, word);
    let mut out = vec![
        format!("killi session {id} · {cwd}"),
        format!("log: {}", log.display()),
        format!(
            "{model} · effort {effort} · {} · {} · {} · {} in, {cached}% cached · {} out",
            plural(prompts.len(), "prompt"),
            plural(stats.requests as usize, "request"),
            plural(stats.tool_calls as usize, "tool call"),
            short(usage.prompt),
            short(usage.completion)
        ),
    ];
    if let Some((path, open)) = later {
        out.push(format!(
            "later: {} ({open} open: what the agent noted to do later)",
            path.display()
        ));
    }
    for (i, prompt) in prompts.iter().enumerate() {
        out.push(format!(
            "{}. {}",
            i + 1,
            crate::llm::truncate(
                &prompt.split_whitespace().collect::<Vec<_>>().join(" "),
                160
            )
        ));
    }
    out.push(
        "The log is JSON lines, one record per `type`: `session` (cwd, model, effort, tools), every `message` exactly as sent \
         (user, assistant with tool_calls, tool results; a tool result's `tool` has is_error, brief and ms), `usage` after each \
         request (prompt, cached, completion and reasoning tokens, finish_reason, ms), `model` when the model or effort \
         changed, and `compaction`. Every record has a `ts` in ms. \
         `scripts/sessions.py` in the killi repo summarizes logs and flags what to fix."
            .to_string(),
    );
    out.join("\n")
}
