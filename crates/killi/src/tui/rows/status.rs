use super::super::*;

const SNAPSHOT_WORDS: [&str; 4] = ["chiaroscuro", "contrapposto", "illuminating", "perspective"];

const WORD_FRAMES: usize = 100;

pub(in crate::tui) fn snapshot_word(seq: usize, frame: usize) -> String {
    SNAPSHOT_WORDS[(seq + frame / WORD_FRAMES) % SNAPSHOT_WORDS.len()].to_string()
}

fn interrupt_hint(elapsed: Duration) -> String {
    format!(
        "{BOLD}{}{RESET} {FAINT}·{RESET} {LAGOON}Esc{RESET} {DIM}to interrupt{RESET}",
        clock(elapsed)
    )
}

pub(in crate::tui) fn snapshot_rows(
    seq: usize,
    frame: usize,
    elapsed: Duration,
    out: &str,
) -> Vec<String> {
    vec![format!(
        "{} {FAINT}·{RESET} {TOKENS}{out}{RESET} {FAINT}·{RESET} {}",
        banner::steady_island(frame, &snapshot_word(seq, frame)),
        interrupt_hint(elapsed)
    )]
}

pub(in crate::tui) fn working_rows(
    frame: usize,
    elapsed: Duration,
    action: &str,
    detail: &str,
    out: &str,
    width: usize,
) -> Vec<String> {
    let head = banner::working_island(frame, action);
    let tail = format!(
        " {FAINT}·{RESET} {TOKENS}{out}{RESET} {FAINT}·{RESET} {}",
        interrupt_hint(elapsed)
    );

    let room = width.saturating_sub(text::width(&head) + text::width(&tail));
    let detail = match (detail.is_empty(), room) {
        (false, 8..) => format!(" {}", clip(detail, room - 1)),
        _ => String::new(),
    };
    vec![format!("{head}{detail}{tail}")]
}

pub(in crate::tui) fn queued_row(queued: &str) -> String {
    format!(
        "{FIN}❯{RESET} {DIM}{} (sent at the next step · Ctrl+S sends it now){RESET}",
        text::sanitize(queued).replace('\n', " ")
    )
}
