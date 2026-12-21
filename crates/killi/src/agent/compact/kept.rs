use super::*;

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

const CUT_NOTE: &str = "\n[… ";

pub(in crate::agent) fn cut_at(prompt: &str) -> Option<usize> {
    let (end, _) = prompt.char_indices().nth(KEPT_PROMPT_CHARS)?;
    let rest = &prompt[end..];
    let noted = rest.starts_with(CUT_NOTE) && rest.ends_with(']') && !rest[1..].contains('\n');
    (!noted).then_some(end)
}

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

pub(in crate::agent) fn estimate_tokens(messages: &[Value]) -> u64 {
    messages.iter().fold(0_u64, |total, message| {
        total
            .saturating_add(estimate_chars(message).div_ceil(2))
            .saturating_add(4)
    })
}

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
