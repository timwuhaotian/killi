//! The turn: what happens while the agent works, and how it ends.

mod end;
mod keys;
mod output;
mod send;

/// The question in `/btw <question>`, if that is what `text` is.
pub(super) fn aside_question(text: &str) -> Option<String> {
    let rest = text.trim().strip_prefix("/btw")?;
    rest.starts_with(char::is_whitespace)
        .then(|| rest.trim().to_string())
        .filter(|q| !q.is_empty())
}

/// Whether a reply says it left work undone, by the words replies use for that.
pub(super) fn leaves_something_for_later(text: &str) -> bool {
    let text = text.to_lowercase();
    [
        "for later",
        "follow-up",
        "follow up",
        "deferred",
        "left out",
        "not done",
        "out of scope",
        "didn't do",
        "后续",
        "待办",
        "留到",
        "之后再",
        "没有做",
        "未做",
    ]
    .iter()
    .any(|phrase| text.contains(phrase))
}

/// The queued messages the agent has taken, oldest first: all but the `waiting` ones still in
/// the steer queue.
pub(super) fn take_sent(queued: &mut Vec<String>, waiting: usize) -> Vec<String> {
    queued
        .drain(..queued.len().saturating_sub(waiting))
        .collect()
}
