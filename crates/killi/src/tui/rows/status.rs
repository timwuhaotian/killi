use super::super::*;

const SNAPSHOT_WORDS: [&str; 4] = ["chiaroscuro", "contrapposto", "illuminating", "perspective"];

const WORD_FRAMES: usize = 100;

pub(in crate::tui) fn snapshot_word(seq: usize, frame: usize) -> &'static str {
    SNAPSHOT_WORDS[(seq + frame / WORD_FRAMES) % SNAPSHOT_WORDS.len()]
}

pub(in crate::tui) fn working_row(
    frame: usize,
    elapsed: Duration,
    action: &str,
    detail: &str,
    out: &str,
    tps: Option<u64>,
    width: usize,
) -> String {
    let time = clock(elapsed);
    let key = format!(" {LAGOON}Esc{RESET}");
    let compact = format!(" {DIM}{time}{RESET}{key}");
    let compact_width = text::width(&compact);
    let mut island = banner::working_island(frame, action, width.saturating_sub(compact_width));
    let room = width.saturating_sub(text::width(&island));
    let output = match tps {
        Some(tps) => format!(" {TOKENS}{out} · {tps} t/s{RESET}"),
        None => format!(" {TOKENS}{out}{RESET}"),
    };
    let full = format!(
        "{output}{}{time} {FAINT}·{RESET}{key} {DIM}to interrupt{RESET}",
        dot()
    );
    if let Some(left) = room.checked_sub(text::width(&full)) {
        if !detail.is_empty() && left >= 10 {
            island.push_str(&format!(" {} {FAINT}·{RESET}", clip(detail, left - 3)));
        }
        island.push_str(&full);
    } else if let Some(left) = room.checked_sub(compact_width) {
        if text::width(&output) < left {
            island.push_str(&output);
            island.push(' ');
        }
        island.push_str(&compact);
    } else if text::width(&key) <= room {
        island.push_str(&key);
    } else {
        return fit(&island, width);
    }
    island
}

pub(in crate::tui) fn queued_row(queued: &str) -> String {
    format!(
        "{FIN}❯{RESET} {DIM}{} (sent at the next step · Ctrl+S sends it now){RESET}",
        text::sanitize(queued).replace('\n', " ")
    )
}
