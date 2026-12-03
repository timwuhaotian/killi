//! What a compaction keeps as it was: the newest steps that fit a budget, and the user's
//! requests, whole or cut with a note; and the size estimate a compaction is planned by.

use super::*;

/// Where the steps a compaction keeps word for word begin: the earliest assistant message
/// from which the rest of the history fits `budget` estimated tokens, so every kept call has
/// its result and the summary is followed by a reply, as providers expect. None when not even
/// the last step fits, or a call is still unanswered.
pub(in crate::agent) fn tail_start(messages: &[Value], budget: u64) -> Option<usize> {
    if !unanswered(messages).is_empty() {
        return None;
    }
    let mut size = 0_u64;
    let mut start = None;
    for (index, message) in messages.iter().enumerate().skip(1).rev() {
        size = size.saturating_add(estimate_tokens(std::slice::from_ref(message)));
        if size > budget {
            break;
        }
        if message["role"] == "assistant" {
            start = Some(index);
        }
    }
    start
}

/// A kept message as it follows the summary: whole, but with `strip` set, without its signed
/// thinking blocks. A signature binds a block to the history that produced it, which the
/// compaction just replaced, and an API that checks it rejects the request; Anthropic's
/// guidance for a compaction that keeps its tail is to drop them and keep the text and the
/// calls, which only a Claude whose thinking is adaptive allows. A budget-mode Claude and
/// Anthropic-compatible providers like Kimi reject the request without the replayed
/// reasoning, so they keep it. Reasoning in the other dialects is not bound to what came
/// before it and stays as stored.
pub(super) fn without_bound_thinking(message: &Value, strip: bool) -> Value {
    let mut message = message.clone();
    if !strip {
        return message;
    }
    let Some(object) = message.as_object_mut() else {
        return message;
    };
    let emptied = object
        .get_mut("reasoning_items")
        .and_then(Value::as_array_mut)
        .is_some_and(|items| {
            items.retain(|item| {
                !matches!(
                    item["type"].as_str(),
                    Some("thinking" | "redacted_thinking")
                )
            });
            items.is_empty()
        });
    if emptied {
        object.remove("reasoning_items");
    }
    message
}

/// How the note that ends a cut request starts.
const CUT_NOTE: &str = "\n[… ";

/// Where a kept request is cut: None when it fits, and when an earlier compaction already cut
/// it. Its last line is then that cut's note, which a second cut would replace with a count of
/// the note's own characters.
pub(in crate::agent) fn cut_at(prompt: &str) -> Option<usize> {
    let (end, _) = prompt.char_indices().nth(KEPT_PROMPT_CHARS)?;
    let rest = &prompt[end..];
    let noted = rest.starts_with(CUT_NOTE) && rest.ends_with(']') && !rest[1..].contains('\n');
    (!noted).then_some(end)
}

/// A request as a compaction keeps it: whole, or cut with a note of how much was cut and,
/// when the whole text was saved, the file that holds it.
pub(in crate::agent) fn kept_prompt(prompt: &str, saved: Option<&Path>) -> String {
    let Some(end) = cut_at(prompt) else {
        return prompt.to_string();
    };
    let saved = saved.map_or_else(String::new, |path| {
        format!("; the whole request is saved at {}", path.display())
    });
    format!(
        "{}{CUT_NOTE}{} characters cut{saved}]",
        &prompt[..end],
        prompt[end..].chars().count()
    )
}

/// A conservative character-based estimate for history appended since the last usage report.
/// The billed fixed prefix stays in `stats.context`; this estimates only the new suffix. An
/// inline image counts as `IMAGE_TOKEN_RESERVE`, not its base64: a 300 KB screenshot bills
/// about 1.5k tokens, and counted as text it compacted conversations of 8k tokens.
pub(in crate::agent) fn estimate_tokens(messages: &[Value]) -> u64 {
    messages.iter().fold(0_u64, |total, message| {
        total
            .saturating_add(estimate_chars(message).div_ceil(2))
            .saturating_add(4)
    })
}

/// Characters of `value` serialized, with each inline image's data replaced by its reserve.
fn estimate_chars(value: &Value) -> u64 {
    match value {
        Value::String(text) if text.starts_with("data:") && text.contains(";base64,") => {
            IMAGE_TOKEN_RESERVE * 2
        }
        Value::Array(values) => values.iter().fold(2, |total, value| {
            total
                .saturating_add(estimate_chars(value))
                .saturating_add(1)
        }),
        Value::Object(values) => values.iter().fold(2, |total, (key, value)| {
            total
                .saturating_add(key.chars().count() as u64)
                .saturating_add(4)
                .saturating_add(estimate_chars(value))
        }),
        other => other.to_string().chars().count() as u64,
    }
}
