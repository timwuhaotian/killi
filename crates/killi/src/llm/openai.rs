use std::collections::BTreeMap;

use anyhow::Result;
use serde::Serialize;
use serde_json::{Value, json};

use super::{
    Delta, ErrorKind, Failure, MAX_STREAMED_CALLS, Prepared, Reply, StreamParser, ToolCall, Usage,
    arguments_valid, cap_output, classify_stream_error, inverted_names, omitted_image,
    session_name, truncate, wire_name,
};
use crate::config::{ResolvedModel, Thinking};

pub const REASONING_KEYS: [&str; 3] = ["reasoning_content", "reasoning_details", "reasoning"];

#[derive(Serialize)]
struct Request<'a> {
    model: &'a str,
    messages: &'a [Value],
    tools: &'a [Value],
    stream: bool,
    stream_options: StreamOptions,

    #[serde(skip_serializing_if = "Option::is_none")]
    prompt_cache_key: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_completion_tokens: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_effort: Option<&'a str>,
}

#[derive(Serialize)]
struct StreamOptions {
    include_usage: bool,
}

pub(super) fn prepare(
    model: &ResolvedModel,
    messages: &[Value],
    tools: &[Value],
    cache_key: &str,
) -> Result<Prepared> {
    let max_output = model
        .max_output
        .map(|n| cap_output(model, messages, tools, n).clamp(1, 131_072));
    let mut messages = replay_history(messages);
    repair_call_arguments(&mut messages);
    if !model.capabilities.image_in {
        omit_images(&mut messages);
    }
    if model.cache_control {
        mark_cache_breakpoints(&mut messages);
    }
    map_history_calls(&mut messages, &model.tool_names);
    let gemini = gemini::is_gemini(&model.base_url);
    gemini::prepare_calls(&mut messages, gemini);
    let completion_style = model.model.starts_with("gpt-5")
        || (model.model.starts_with('o')
            && model.model[1..].starts_with(|c: char| c.is_ascii_digit()));

    let has_reasoning = || {
        messages
            .iter()
            .any(|m| REASONING_KEYS.iter().any(|k| m.get(*k).is_some()))
    };
    let reasoning_effort = match &model.thinking {
        Thinking::Effort(effort) => Some(effort.as_str()),
        Thinking::On if has_reasoning() => Some("medium"),
        Thinking::On | Thinking::Off => None,
    };
    let tools = map_tools(tools, &model.tool_names);
    let request = Request {
        model: &model.model,
        messages: &messages,
        tools: &tools,
        stream: true,
        stream_options: StreamOptions {
            include_usage: true,
        },
        prompt_cache_key: (!gemini).then_some(cache_key),
        max_tokens: max_output.filter(|_| !completion_style),
        max_completion_tokens: max_output.filter(|_| completion_style),
        reasoning_effort,
    };
    let mut headers = vec![("content-type".into(), "application/json".into())];
    if !model.api_key.is_empty() {
        headers.push((
            "authorization".into(),
            format!("Bearer {}", model.api_key),
        ));
    }
    Ok(Prepared {
        url: format!("{}/chat/completions", model.base_url),
        body: serde_json::to_vec(&request)?,
        headers,
    })
}

fn mark_cache_breakpoints(messages: &mut [Value]) {
    let last = messages.len().saturating_sub(1);
    for (i, message) in messages.iter_mut().enumerate() {
        if i == last || (i == 0 && message["role"] == "system") {
            mark_content(message);
        }
    }
}

fn mark_content(message: &mut Value) {
    let mark = json!({"type": "ephemeral"});
    match &mut message["content"] {
        Value::String(text) if !text.is_empty() => {
            message["content"] =
                json!([{"type": "text", "text": text.clone(), "cache_control": mark}]);
        }
        Value::Array(blocks) => {
            if let Some(block) = blocks.iter_mut().rev().find(|b| b["type"] == "text") {
                block["cache_control"] = mark;
            }
        }
        _ => {}
    }
}

fn omit_images(messages: &mut [Value]) {
    for message in messages.iter_mut() {
        let Some(parts) = message.get_mut("content").and_then(Value::as_array_mut) else {
            continue;
        };
        for part in parts.iter_mut() {
            if part["type"] == "image_url" {
                *part = omitted_image("text");
            }
        }
    }
}

fn replay_history(messages: &[Value]) -> Vec<Value> {
    messages
        .iter()
        .map(|message| {
            let mut message = message.clone();
            if let Some(object) = message.as_object_mut()
                && let Some(items) = object.remove("reasoning_items")
            {
                let details: Vec<Value> = items
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|item| {
                        !matches!(
                            item["type"].as_str(),
                            Some("reasoning" | "thinking" | "redacted_thinking")
                        )
                    })
                    .map(|item| {
                        let mut item = item.clone();

                        if matches!(item["type"].as_str(), Some("summary" | "encrypted"))
                            && let Some(object) = item.as_object_mut()
                        {
                            object.remove("index");
                        }
                        item
                    })
                    .collect();
                if !details.is_empty() {
                    object.insert("reasoning_details".into(), details.into());
                }
            }
            message
        })
        .collect()
}

fn repair_call_arguments(messages: &mut [Value]) {
    for call in messages
        .iter_mut()
        .filter_map(|message| message.get_mut("tool_calls"))
        .filter_map(Value::as_array_mut)
        .flatten()
    {
        if let Some(arguments) = call["function"]["arguments"].as_str()
            && !arguments_valid(arguments)
        {
            call["function"]["arguments"] = json!("{}");
        }
    }
}

fn map_history_calls(messages: &mut [Value], tool_names: &BTreeMap<String, String>) {
    for call in messages
        .iter_mut()
        .filter_map(|message| message.get_mut("tool_calls"))
        .filter_map(Value::as_array_mut)
        .flatten()
    {
        if let Some(name) = call["function"]["name"].as_str() {
            call["function"]["name"] = json!(wire_name(tool_names, name));
        }
    }
}

fn map_tools(tools: &[Value], tool_names: &BTreeMap<String, String>) -> Vec<Value> {
    tools
        .iter()
        .map(|tool| {
            let mut tool = tool.clone();
            if let Some(name) = tool["function"]["name"].as_str() {
                tool["function"]["name"] = json!(wire_name(tool_names, name));
            }
            tool
        })
        .collect()
}

#[derive(Default)]
pub(super) struct Parser {
    done: bool,

    call_slots: Vec<(u64, usize)>,

    names: BTreeMap<String, String>,
}

impl Parser {
    pub(super) fn new(tool_names: &BTreeMap<String, String>) -> Self {
        Self {
            names: inverted_names(tool_names),
            ..Parser::default()
        }
    }
}

impl StreamParser for Parser {
    fn event(
        &mut self,
        event: &Value,
        reply: &mut Reply,
        on_delta: &mut dyn FnMut(Delta),
    ) -> Result<(), Failure> {
        if let Some(error) = event.get("error").filter(|e| !e.is_null()) {
            let code = error
                .get("code")
                .filter(|code| !code.is_null())
                .or_else(|| error.get("type"));
            return Err(classify_stream_error(
                code,
                &format!(
                    "provider error mid-stream: {}",
                    truncate(&error.to_string(), 2000)
                ),
            ));
        }
        if let Some(usage) = event.get("usage").filter(|u| u.is_object()) {
            reply.usage = parse_usage(usage);
        }
        let Some(choice) = event.get("choices").and_then(|c| c.get(0)) else {
            return Ok(());
        };
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
            reply.finish_reason = Some(reason.to_string());
        }
        let Some(delta) = choice.get("delta") else {
            return Ok(());
        };
        if delta
            .get("refusal")
            .and_then(Value::as_str)
            .is_some_and(|text| !text.is_empty())
        {
            return Err(Failure::refused("provider refused the request".into()));
        }
        if let Some(text) = delta.get("content").and_then(Value::as_str) {
            reply.text.push_str(text);
            on_delta(Delta::Text(text));
        }
        for key in REASONING_KEYS {
            if let Some(text) = delta.get(key).and_then(Value::as_str) {
                reply.reasoning.push_str(text);
                reply.reasoning_key.get_or_insert(key);
                on_delta(Delta::Reasoning(text));
                break;
            }
        }
        for detail in delta
            .get("reasoning_details")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            merge_reasoning_detail(reply, detail);
        }
        if let Some(object) = delta.as_object() {
            for key in object.keys() {
                if !matches!(key.as_str(), "role" | "content" | "refusal" | "tool_calls")
                    && !REASONING_KEYS.contains(&key.as_str())
                {
                    reply.note_unread(key);
                }
            }
        }
        for call in delta
            .get("tool_calls")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let index = call.get("index").and_then(Value::as_u64);
            let id = call
                .get("id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty());
            let named = call
                .pointer("/function/name")
                .and_then(Value::as_str)
                .is_some_and(|name| !name.is_empty());

            let latest = reply.tool_calls.len().checked_sub(1);
            let known = match index {
                Some(index) => self
                    .call_slots
                    .iter()
                    .rev()
                    .find(|(seen, _)| *seen == index)
                    .map(|(_, slot)| *slot)
                    .filter(|slot| {
                        let current = &reply.tool_calls[*slot];

                        let whole = id.is_none()
                            && !current.name.is_empty()
                            && serde_json::from_str::<Value>(&current.arguments)
                                .is_ok_and(|args| args.is_object());
                        !named
                            || (!whole
                                && id.is_none_or(|id| current.id.is_empty() || current.id == id))
                    }),
                None => match id {
                    Some(id) => reply
                        .tool_calls
                        .iter()
                        .position(|call| call.id == id)
                        .or(latest.filter(|_| !named)),
                    None => latest,
                },
            };
            let slot = match known {
                Some(slot) => slot,
                None if reply.tool_calls.len() < MAX_STREAMED_CALLS => {
                    let slot = reply.tool_calls.len();
                    reply.tool_calls.push(ToolCall::default());
                    if let Some(index) = index {
                        self.call_slots.retain(|(seen, _)| *seen != index);
                        self.call_slots.push((index, slot));
                    }
                    slot
                }
                None => continue,
            };
            let slot = &mut reply.tool_calls[slot];
            if let Some(id) = id
                && slot.id.is_empty()
            {
                slot.id = id.to_string();
            }
            if let Some(extra) = call.get("extra_content").filter(|extra| !extra.is_null()) {
                slot.extra_content.get_or_insert_with(|| extra.clone());
            }
            if let Some(function) = call.get("function") {
                if let Some(name) = function.get("name").and_then(Value::as_str)
                    && slot.name != name
                {
                    slot.name.push_str(name);
                }
                if let Some(arguments) = function.get("arguments").and_then(Value::as_str) {
                    slot.arguments.push_str(arguments);
                    on_delta(Delta::Tool(arguments));
                }
            }
        }
        Ok(())
    }

    fn done(&mut self) {
        self.done = true;
    }

    fn finish(&mut self, reply: &mut Reply) -> Result<(), Failure> {
        for call in &mut reply.tool_calls {
            call.name = session_name(&self.names, &call.name);
        }
        if !self.done && reply.finish_reason.is_none() {
            return Err(Failure::of(
                ErrorKind::BadResponse,
                None,
                true,
                "OpenAI stream ended without finish_reason or [DONE]".into(),
            ));
        }
        let before = reply.tool_calls.len();
        reply.tool_calls.retain(|call| !call.name.is_empty());
        if reply.tool_calls.len() < before
            && reply.tool_calls.is_empty()
            && reply.text.trim().is_empty()
        {
            return Err(Failure::of(
                ErrorKind::BadResponse,
                None,
                true,
                format!(
                    "provider streamed {} tool call(s) without names",
                    before - reply.tool_calls.len()
                ),
            ));
        }
        reply.repair_call_arguments();
        Ok(())
    }
}

fn merge_reasoning_detail(reply: &mut Reply, detail: &Value) {
    let same_type = |item: &Value| item["type"] == detail["type"];
    let position = detail
        .get("index")
        .and_then(Value::as_u64)
        .and_then(|index| {
            reply
                .reasoning_items
                .iter()
                .position(|item| same_type(item) && item["index"].as_u64() == Some(index))
        })
        .or_else(|| {
            detail.get("id").and_then(Value::as_str).and_then(|id| {
                reply
                    .reasoning_items
                    .iter()
                    .position(|item| same_type(item) && item["id"].as_str() == Some(id))
            })
        })
        .or_else(|| {
            if detail.get("index").and_then(Value::as_u64).is_none()
                && detail.get("id").and_then(Value::as_str).is_none()
            {
                reply.reasoning_items.iter().rposition(same_type)
            } else {
                None
            }
        });
    let Some(position) = position else {
        reply.reasoning_items.push(detail.clone());
        return;
    };
    let Some(current) = reply.reasoning_items[position].as_object_mut() else {
        reply.reasoning_items[position] = detail.clone();
        return;
    };
    for (key, value) in detail.as_object().into_iter().flatten() {
        let append = matches!(
            key.as_str(),
            "text" | "summary" | "data" | "encrypted_content" | "signature"
        );
        if append
            && let (Some(Value::String(text)), Some(delta)) = (current.get_mut(key), value.as_str())
        {
            text.push_str(delta);
        } else {
            current.insert(key.clone(), value.clone());
        }
    }
}

fn parse_usage(usage: &Value) -> Usage {
    let num = |v: Option<&Value>| v.and_then(Value::as_u64).unwrap_or(0);

    let cached = [
        usage.pointer("/prompt_tokens_details/cached_tokens"),
        usage.get("prompt_cache_hit_tokens"),
        usage.get("cached_tokens"),
    ]
    .into_iter()
    .filter_map(|field| field.and_then(Value::as_u64))
    .max();
    Usage {
        prompt: num(usage.get("prompt_tokens")),
        cached: cached.unwrap_or(0),
        cache_reported: cached.is_some(),
        completion: num(usage.get("completion_tokens")),
        reasoning: num(usage.pointer("/completion_tokens_details/reasoning_tokens")),
    }
}

mod gemini;

#[cfg(test)]
mod tests;
