use anyhow::{Result, bail};
use serde_json::Value;

use crate::config::NewModel;

use super::{
    API_VERSION, EDITOR_PLUGIN_VERSION, EDITOR_VERSION, EXCHANGE_USER_AGENT, INTEGRATION_ID,
};

pub(crate) fn headers(agent: bool, vision: bool) -> Vec<(&'static str, &'static str)> {
    let mut headers = vec![
        ("user-agent", EXCHANGE_USER_AGENT),
        ("editor-version", EDITOR_VERSION),
        ("editor-plugin-version", EDITOR_PLUGIN_VERSION),
        ("copilot-integration-id", INTEGRATION_ID),
        ("x-github-api-version", API_VERSION),
        ("openai-intent", "conversation-edits"),
        ("x-initiator", if agent { "agent" } else { "user" }),
    ];
    if vision {
        headers.push(("copilot-vision-request", "true"));
    }
    headers
}

pub(super) async fn list_models(http: &reqwest::Client, api: &str, token: &str) -> Result<Vec<NewModel>> {
    let mut request = http
        .get(format!("{api}/models"))
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {token}"));
    for (name, value) in headers(false, false) {
        request = request.header(name, value);
    }
    let response = request.send().await?;
    let status = response.status();
    let body = response.bytes().await?;
    if !status.is_success() {
        bail!(
            "HTTP {status}: {}",
            body_excerpt(&body)
        );
    }
    let catalog: Value = serde_json::from_slice(&body)?;
    Ok(models_from(&catalog))
}

pub(super) fn body_excerpt(body: &[u8]) -> String {
    crate::llm::truncate(&String::from_utf8_lossy(body), 300).to_string()
}

pub(super) fn models_from(catalog: &Value) -> Vec<NewModel> {
    let mut models = Vec::new();
    for entry in catalog["data"].as_array().into_iter().flatten() {
        let Some(id) = entry["id"].as_str().filter(|id| !id.is_empty()) else {
            continue;
        };
        if entry["policy"]["state"] == "disabled"
            || entry["model_picker_enabled"].as_bool() == Some(false)
        {
            continue;
        }
        let endpoints: Option<Vec<&str>> = entry["supported_endpoints"]
            .as_array()
            .map(|list| list.iter().filter_map(Value::as_str).collect());
        let Some(protocol) = protocol_for(id, endpoints.as_deref()) else {
            continue;
        };
        let supports = &entry["capabilities"]["supports"];
        let limits = &entry["capabilities"]["limits"];
        let efforts: Vec<String> = supports["reasoning_effort"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|effort| *effort != "none")
            .map(String::from)
            .collect();
        let thinking = !efforts.is_empty()
            || supports["adaptive_thinking"].as_bool() == Some(true)
            || supports["max_thinking_budget"]
                .as_u64()
                .is_some_and(|budget| budget > 0);
        let images = supports["vision"].as_bool() == Some(true)
            || limits["vision"]["supported_media_types"]
                .as_array()
                .is_some_and(|types| {
                    types
                        .iter()
                        .filter_map(Value::as_str)
                        .any(|media| media.starts_with("image/"))
                });
        models.push(NewModel {
            id: id.to_string(),
            protocol: Some(protocol),
            context: limits["max_context_window_tokens"]
                .as_u64()
                .or_else(|| limits["max_prompt_tokens"].as_u64()),
            output: limits["max_output_tokens"].as_u64(),
            images,
            thinking,
            tools: supports["tool_calls"].as_bool().unwrap_or(true),
            efforts,
            ..NewModel::default()
        });
    }
    models
}

fn protocol_for(id: &str, endpoints: Option<&[&str]>) -> Option<&'static str> {
    if let Some(endpoints) = endpoints {
        if endpoints
            .iter()
            .any(|endpoint| matches!(*endpoint, "/v1/messages" | "/messages"))
        {
            return Some("anthropic");
        }
        if endpoints.contains(&"/responses") {
            return Some("openai_responses");
        }
        if endpoints.contains(&"/chat/completions") {
            return Some("openai");
        }
        return None;
    }
    let id = id.to_ascii_lowercase();
    if id.starts_with("claude") {
        Some("anthropic")
    } else if id.starts_with("gpt-5") || id.starts_with("grok-") || id.starts_with("mai-code-") {
        Some("openai_responses")
    } else {
        Some("openai")
    }
}

