//! The live area and the status line: the rows killi draws under the conversation.

use super::*;

/// The status line's parts fitted to `width`; see `App::status_line`. The model and mode stand
/// at the left and the figures at the right edge, in groups three spaces apart. Each kind of
/// figure has its own color: the effort, the tokens and the branch; the meter is lagoon, and
/// warn from 80%. None when even the shortest layout runs past the window.
pub(super) fn status_layout(head: &str, status: &Status, width: usize) -> Option<String> {
    let warn = status
        .window
        .is_some_and(|window| near_full(status.context, window));
    let figure = |text: String| if warn { tint(WARN, &text) } else { text };
    let context = |bar: bool| match (status.window, bar) {
        (Some(window), true) => format!(
            "ctx {} {}",
            gauge(status.context, window),
            figure(format!("{}/{}", short(status.context), short(window)))
        ),
        (Some(window), false) => format!(
            "ctx {}",
            figure(format!("{}/{}", short(status.context), short(window)))
        ),
        (None, _) => format!("ctx {}", short(status.context)),
    };
    let percent = match status.window {
        Some(window) => format!(
            "ctx {}",
            figure(format!("{}%", status.context * 100 / window.max(1)))
        ),
        None => format!("ctx {}", short(status.context)),
    };
    let tokens = |cache: bool| {
        if status.prompt == 0 {
            return None;
        }
        let count = |n: String| tint(TOKENS, &n);
        let cached = status.cached * 100 / status.prompt.max(1);
        Some(match cache {
            true => format!(
                "{} in{dot}{} cached{dot}{} out",
                count(short(status.prompt)),
                count(format!("{cached}%")),
                count(short(status.completion)),
                dot = dot()
            ),
            false => format!(
                "{} in{dot}{} out",
                count(short(status.prompt)),
                count(short(status.completion)),
                dot = dot()
            ),
        })
    };
    let branch = |max: usize| {
        status.branch.as_ref().map(|branch| {
            let branch = clip(branch, max);
            match branch.strip_suffix('*') {
                Some(name) => format!("{}{}", tint(BRANCH, &format!("⎇ {name}")), tint(WARN, "*")),
                None => tint(BRANCH, &format!("⎇ {branch}")),
            }
        })
    };
    let layouts = [
        (context(true), tokens(true), branch(usize::MAX)),
        (context(true), tokens(false), branch(usize::MAX)),
        (context(true), None, branch(usize::MAX)),
        (context(false), None, branch(usize::MAX)),
        (percent.clone(), None, branch(16)),
        (percent.clone(), None, None),
    ];
    for (context, tokens, branch) in layouts {
        let figures: Vec<String> = [Some(context), tokens, branch]
            .into_iter()
            .flatten()
            .collect();
        let right = figures.join("   ");
        let used = text::width(head) + text::width(&right);
        if used + 3 <= width {
            return Some(format!(
                "{DIM}{head}{}{right}{RESET}",
                " ".repeat(width - used)
            ));
        }
    }
    None
}

mod live;
mod prompt;
mod status;
