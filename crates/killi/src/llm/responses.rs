//! OpenAI Responses, stateless: `store: false`, with encrypted reasoning replayed each turn.

use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use serde_json::{Map, Value, json};

use super::{
    Delta, ErrorKind, Failure, Prepared, Reply, StreamParser, ToolCall, cap_output,
    classify_stream_error, content_text, inverted_names, json_arguments, omitted_image,
    session_name, system_text, truncate, wire_id_value, wire_name,
};
use crate::config::{Plan, ResolvedModel, Thinking};

pub(super) fn prepare(
    model: &ResolvedModel,
    messages: &[Value],
    tools: &[Value],
    cache_key: &str,
) -> Result<Prepared> {
    let (system, history) = system_text(messages);
    let wire = |name: &Value| {
        let name = name.as_str().unwrap_or_default();
        Value::String(wire_name(&model.tool_names, name))
    };
    let mut body = Map::new();
    body.insert("model".into(), model.model.clone().into());
    body.insert("stream".into(), true.into());
    body.insert("store".into(), false.into());
    if !system.is_empty() {
        body.insert("instructions".into(), system.into());
    }
    body.insert(
        "input".into(),
        convert_input(history, model.images, &model.tool_names, &model.alias).into(),
    );
    let tools: Vec<Value> = tools
        .iter()
        .map(|tool| {
            let f = &tool["function"];
            json!({"type": "function", "name": wire(&f["name"]), "description": f["description"], "parameters": f["parameters"], "strict": false})
        })
        .collect();
    body.insert("prompt_cache_key".into(), cache_key.into());
    // A ChatGPT plan turns `max_output_tokens` away.
    if let Some(max) = model
        .max_output
        .filter(|_| model.plan != Some(Plan::ChatGpt))
    {
        body.insert(
            "max_output_tokens".into(),
            cap_output(model, messages, &tools, max)
                .clamp(16, 131_072)
                .into(),
        );
    }
    body.insert("tools".into(), tools.into());
    match &model.thinking {
        Thinking::Off => {}
        Thinking::On => {
            body.insert("reasoning".into(), json!({"summary": "auto"}));
        }
        Thinking::Effort(effort) => {
            body.insert(
                "reasoning".into(),
                json!({"effort": effort, "summary": "auto"}),
            );
        }
    }
    if model.thinking != Thinking::Off {
        body.insert("include".into(), json!(["reasoning.encrypted_content"]));
    }
    let mut headers = vec![("content-type".into(), "application/json".into())];
    // A plan's token is added as each attempt is sent, since it is refreshed as it expires.
    if model.plan.is_none() {
        headers.push(("authorization".into(), format!("Bearer {}", model.api_key)));
    }
    Ok(Prepared {
        url: format!("{}/responses", model.base_url),
        body: serde_json::to_vec(&body)?,
        headers,
    })
}

fn convert_input(
    history: &[Value],
    images: bool,
    tool_names: &BTreeMap<String, String>,
    origin: &str,
) -> Vec<Value> {
    let wire = |name: &Value| {
        let name = name.as_str().unwrap_or_default();
        Value::String(wire_name(tool_names, name))
    };
    let mut input = Vec::new();
    for message in history {
        match message["role"].as_str() {
            Some("assistant") => {
                let text = message["content"].as_str().filter(|t| !t.is_empty());
                let calls = message["tool_calls"]
                    .as_array()
                    .filter(|calls| !calls.is_empty());
                // A reply with no text and no calls is dropped rather than replayed as a bare
                // reasoning item: the API rejects reasoning without its required following
                // item right before the next user message.
                if text.is_some() || calls.is_some() {
                    for item in message["reasoning_items"].as_array().into_iter().flatten() {
                        if item["type"] == "reasoning"
                            && item["killi_origin"] == origin
                            && replayable_reasoning(item)
                        {
                            let mut item = item.clone();
                            if let Some(object) = item.as_object_mut() {
                                object.remove("killi_origin");
                                // ChatGPT returns this output-only field but rejects it in input.
                                object.remove("status");
                            }
                            input.push(item);
                        }
                    }
                    if let Some(text) = text {
                        input.push(json!({"role": "assistant", "content": text}));
                    }
                    for call in calls.into_iter().flatten() {
                        let arguments = call["function"]["arguments"].as_str().unwrap_or_default();
                        input.push(json!({
                            "type": "function_call",
                            "call_id": wire_id_value(&call["id"]),
                            "name": wire(&call["function"]["name"]),
                            "arguments": json_arguments(arguments),
                        }));
                    }
                }
            }
            Some("tool") => {
                input.push(json!({"type": "function_call_output", "call_id": wire_id_value(&message["tool_call_id"]), "output": content_text(message)}));
            }
            Some(role) => match &message["content"] {
                Value::Array(parts) => {
                    let content: Vec<Value> = parts
                        .iter()
                        .filter_map(|part| match part["type"].as_str() {
                            Some("text") => Some(json!({"type": "input_text", "text": part["text"]})),
                            Some("image_url") => Some(match images {
                                true => json!({"type": "input_image", "image_url": part["image_url"]["url"]}),
                                false => omitted_image("input_text"),
                            }),
                            _ => None,
                        })
                        .collect();
                    input.push(json!({"role": role, "content": content}));
                }
                other => {
                    input.push(json!({"role": role, "content": other.as_str().unwrap_or_default()}))
                }
            },
            None => {}
        }
    }
    input
}

/// The error a failed event carries. A provider puts it beside the type, under `error`,
/// or under `response.error`; the code that says what went wrong sits inside it, and a
/// code read from the wrong place is an empty one — which reads as "try again".
fn failed_error(event: &Value) -> Value {
    let error = &event["error"];
    if error.is_object() {
        return error.clone();
    }
    let response_error = &event["response"]["error"];
    if response_error.is_object() {
        return response_error.clone();
    }
    event.clone()
}

/// A reasoning item can only be replayed under `store: false` when it carries its encrypted
/// content; summary text alone is kept for gateways that accept it.
fn replayable_reasoning(item: &Value) -> bool {
    item.get("encrypted_content").is_some()
        || item["summary"].as_array().is_some_and(|summary| {
            summary
                .iter()
                .any(|part| part["text"].as_str().is_some_and(|text| !text.is_empty()))
        })
}

#[derive(Default)]
pub(super) struct Parser {
    /// Output index of each function call, to route argument deltas.
    calls: HashMap<u64, usize>,
    /// The provider's `tool_names` inverted: the name the API sends back to the session's name.
    names: BTreeMap<String, String>,
    /// The model whose caller owns encrypted reasoning emitted by this stream.
    origin: String,
    terminal: bool,
}

impl Parser {
    pub(super) fn new(model: &ResolvedModel) -> Self {
        Self {
            names: inverted_names(&model.tool_names),
            origin: model.alias.clone(),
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
        let index = event["output_index"].as_u64().unwrap_or(0);
        match event["type"].as_str() {
            Some("response.refusal.delta") => {
                if event["delta"].as_str().is_some_and(|text| !text.is_empty()) {
                    return Err(Failure::refused("provider refused the request".into()));
                }
            }
            Some("response.output_text.delta") => {
                let text = event["delta"].as_str().unwrap_or_default();
                reply.text.push_str(text);
                on_delta(Delta::Text(text));
            }
            Some("response.reasoning_summary_text.delta") => {
                let text = event["delta"].as_str().unwrap_or_default();
                reply.reasoning.push_str(text);
                on_delta(Delta::Reasoning(text));
            }
            Some("response.output_item.added") if event["item"]["type"] == "function_call" => {
                let item = &event["item"];
                let name = item["name"].as_str().unwrap_or_default();
                let ours = session_name(&self.names, name);
                reply.tool_calls.push(ToolCall {
                    id: item["call_id"].as_str().unwrap_or_default().to_string(),
                    name: ours,
                    arguments: String::new(),
                    extra_content: None,
                });
                self.calls.insert(index, reply.tool_calls.len() - 1);
            }
            Some("response.function_call_arguments.delta") => {
                if let Some(&i) = self.calls.get(&index) {
                    let text = event["delta"].as_str().unwrap_or_default();
                    reply.tool_calls[i].arguments.push_str(text);
                    on_delta(Delta::Tool(text));
                }
            }
            Some("response.output_item.done") => {
                let item = &event["item"];
                match item["type"].as_str() {
                    Some("reasoning") => {
                        let mut item = item.clone();
                        item["killi_origin"] = self.origin.clone().into();
                        reply.reasoning_items.push(item);
                    }
                    Some("function_call") => {
                        if let (Some(&i), Some(arguments)) =
                            (self.calls.get(&index), item["arguments"].as_str())
                        {
                            reply.tool_calls[i].arguments = arguments.to_string();
                        }
                    }
                    _ => {}
                }
            }
            Some("response.completed" | "response.incomplete") => {
                self.terminal = true;
                let response = &event["response"];
                let usage = &response["usage"];
                let count = |pointer: &str| usage.pointer(pointer).and_then(Value::as_u64);
                reply.usage.prompt = count("/input_tokens").unwrap_or(0);
                let cached = count("/input_tokens_details/cached_tokens");
                reply.usage.cached = cached.unwrap_or(0);
                reply.usage.cache_reported = cached.is_some();
                reply.usage.completion = count("/output_tokens").unwrap_or(0);
                reply.usage.reasoning =
                    count("/output_tokens_details/reasoning_tokens").unwrap_or(0);
                let incomplete = event["type"] == "response.incomplete";
                let reason = response["incomplete_details"]["reason"].as_str();
                if incomplete && reason != Some("max_output_tokens") {
                    let message = format!(
                        "response incomplete: {}",
                        reason.unwrap_or("unknown reason")
                    );
                    return Err(if reason == Some("content_filter") {
                        Failure::refused(message)
                    } else {
                        Failure::transient(message)
                    });
                }
                reply.finish_reason = Some(
                    if incomplete {
                        "length"
                    } else if reply.tool_calls.is_empty() {
                        "stop"
                    } else {
                        "tool_calls"
                    }
                    .to_string(),
                );
            }
            Some("response.failed" | "error") => {
                let error = failed_error(event);
                let message = format!(
                    "provider error mid-stream: {}",
                    truncate(&error.to_string(), 2000)
                );
                let code = [&error["code"], &event["code"]]
                    .into_iter()
                    .find(|code| code.as_str().is_some_and(|code| !code.is_empty()));
                return Err(classify_stream_error(code, &message));
            }
            _ => {}
        }
        Ok(())
    }

    fn finish(&mut self, reply: &mut Reply) -> Result<(), Failure> {
        if self.terminal {
            reply.repair_call_arguments();
            Ok(())
        } else {
            Err(Failure::of(
                ErrorKind::BadResponse,
                None,
                true,
                "Responses stream ended without a terminal response event".into(),
            ))
        }
    }
}

#[cfg(test)]
mod tests;
