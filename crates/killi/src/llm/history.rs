//! History read in its stored OpenAI chat form: the system message, message text, and tool-call arguments.

use super::*;

/// The system prompt: the first message, which is always the system message.
pub(super) fn system_text(messages: &[Value]) -> (&str, &[Value]) {
    match messages.first() {
        Some(first) if first["role"] == "system" => (
            first["content"].as_str().unwrap_or_default(),
            &messages[1..],
        ),
        _ => ("", messages),
    }
}

/// A message's text, whether `content` is a string or a list of parts.
pub(super) fn content_text(message: &Value) -> String {
    match &message["content"] {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|p| p["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// A tool-call id as an API that only accepts `[A-Za-z0-9_-]{1,64}` must get it. History keeps
/// each id exactly as its provider sent it, since some carry state in it that must come back
/// intact; an id that already fits is sent unchanged, and any other becomes its allowed
/// characters cut short plus a hash of the whole id, so two ids never become one and a call
/// and its result map alike on every request.
pub(super) fn wire_id(id: &str) -> String {
    let fits = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if (1..=64).contains(&id.len()) && id.chars().all(fits) {
        return id.to_string();
    }
    let digest = ring::digest::digest(&ring::digest::SHA256, id.as_bytes());
    let hash: String = digest.as_ref()[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let prefix: String = id
        .chars()
        .map(|c| if fits(c) { c } else { '_' })
        .take(47)
        .collect();
    format!("{prefix}_{hash}")
}

/// The `wire_id` of a JSON id; a missing id stays missing.
pub(super) fn wire_id_value(id: &Value) -> Value {
    id.as_str().map_or(Value::Null, |id| wire_id(id).into())
}

/// Tool-call arguments as a JSON object, or an empty object when they aren't one.
pub(super) fn arguments_object(arguments: &str) -> Value {
    match serde_json::from_str::<Value>(arguments) {
        Ok(value @ Value::Object(_)) => value,
        _ => Value::Object(Default::default()),
    }
}

/// Whether tool-call arguments are JSON an API accepts back. A provider can end a streamed
/// call without ever sending arguments, and the empty string is not valid JSON.
pub(super) fn arguments_valid(arguments: &str) -> bool {
    serde_json::from_str::<Value>(arguments).is_ok()
}

/// Tool-call arguments as they go back to a provider: as stored when valid, `{}` when not,
/// so a broken stored call can't fail every later request with the same 400.
pub(super) fn json_arguments(arguments: &str) -> &str {
    if arguments_valid(arguments) {
        arguments
    } else {
        "{}"
    }
}
