use super::super::*;

/// The words shown while the turn's opening snapshot (the undo point taken on a blocking
/// thread) runs, so the internal word never shows: long Renaissance words, one per turn,
/// each held whole for a while before the next takes its place.
const SNAPSHOT_WORDS: [&str; 4] = ["chiaroscuro", "contrapposto", "illuminating", "perspective"];
/// Tenths of a second each snapshot word holds: a backstop for a snapshot outliving turns,
/// since the word normally advances once per snapshot, not on a timer.
const WORD_FRAMES: usize = 100;

/// The snapshot word `seq` snapshots in and `frame` tenths of a second into the turn: one
/// whole Renaissance word, advancing one per turn like Claude Code's spinner verbs.
pub(in crate::tui) fn snapshot_word(seq: usize, frame: usize) -> String {
    SNAPSHOT_WORDS[(seq + frame / WORD_FRAMES) % SNAPSHOT_WORDS.len()].to_string()
}

/// The elapsed time and the interrupt hint, set off after the action on the working line.
fn interrupt_hint(elapsed: Duration) -> String {
    format!(
        "{BOLD}{}{RESET} {FAINT}·{RESET} {LAGOON}Esc{RESET} {DIM}to interrupt{RESET}",
        clock(elapsed)
    )
}

/// The working line while the snapshot runs: the island of the whole snapshot word in the
/// logo's gradient, then the turn's output count, the elapsed time and the interrupt hint.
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

/// The working line: the island of the turn's action word (`thinking`, `writing`, …), what it
/// is doing after it, then the turn's output count,
/// the elapsed time and the interrupt hint. While a failed request waits to be retried
/// the action word counts that wait down instead, since nothing is working then.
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
    // The detail gives way first: the count and the hint stay whole at any width.
    let room = width.saturating_sub(text::width(&head) + text::width(&tail));
    let detail = match (detail.is_empty(), room) {
        (false, 8..) => format!(" {}", clip(detail, room - 1)),
        _ => String::new(),
    };
    vec![format!("{head}{detail}{tail}")]
}

/// A message queued while the agent works, saying Ctrl+S can send it now instead of
/// waiting for the next step.
pub(in crate::tui) fn queued_row(queued: &str) -> String {
    format!(
        "{FIN}❯{RESET} {DIM}{} (sent at the next step · Ctrl+S sends it now){RESET}",
        text::sanitize(queued).replace('\n', " ")
    )
}
