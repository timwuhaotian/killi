use std::collections::BTreeMap;

use super::*;

pub(super) fn system_text(messages: &[Value]) -> (&str, &[Value]) {
    match messages.first() {
        Some(first) if first["role"] == "system" => (
            first["content"].as_str().unwrap_or_default(),
            &messages[1..],
        ),
        _ => ("", messages),
    }
}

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

pub(super) fn wire_id_value(id: &Value) -> Value {
    id.as_str().map_or(Value::Null, |id| wire_id(id).into())
}

pub(super) const MAX_STREAMED_CALLS: usize = 128;

pub(super) fn inverted_names(tool_names: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    tool_names
        .iter()
        .map(|(ours, wire)| (wire.clone(), ours.clone()))
        .collect()
}

pub(super) fn wire_name(tool_names: &BTreeMap<String, String>, name: &str) -> String {
    tool_names
        .get(name)
        .cloned()
        .unwrap_or_else(|| name.to_string())
}

pub(super) fn session_name(names: &BTreeMap<String, String>, wire: &str) -> String {
    names.get(wire).cloned().unwrap_or_else(|| wire.to_string())
}

pub(super) fn omitted_image(text_type: &str) -> Value {
    json!({"type": text_type, "text": IMAGE_OMITTED})
}

pub(super) fn image_url(part: &Value) -> Option<&str> {
    part["image_url"]["url"].as_str()
}

pub(super) fn arguments_object(arguments: &str) -> Value {
    match serde_json::from_str::<Value>(arguments) {
        Ok(value @ Value::Object(_)) => value,
        _ => Value::Object(Default::default()),
    }
}

pub(super) fn arguments_valid(arguments: &str) -> bool {
    serde_json::from_str::<Value>(arguments).is_ok()
}

pub(super) fn json_arguments(arguments: &str) -> &str {
    if arguments_valid(arguments) {
        arguments
    } else {
        "{}"
    }
}
