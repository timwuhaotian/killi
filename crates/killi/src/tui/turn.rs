mod end;
mod keys;
mod output;
mod send;

pub(super) fn aside_question(text: &str) -> Option<String> {
    let rest = text.trim().strip_prefix("/btw")?;
    rest.starts_with(char::is_whitespace)
        .then(|| rest.trim().to_string())
        .filter(|q| !q.is_empty())
}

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

pub(super) fn take_sent(queued: &mut Vec<String>, waiting: usize) -> Vec<String> {
    queued
        .drain(..queued.len().saturating_sub(waiting))
        .collect()
}
