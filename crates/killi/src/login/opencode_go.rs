use std::collections::BTreeMap;

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use serde_json::Value;

use crate::config::{Additions, Config, NewModel, Provider, killi_home};

const CONSOLE: &str = "https://opencode.ai/console";

const OPENAI_URL: &str = "https://opencode.ai/inference/go/openai/v1";

const SERVED_URL: &str = "https://opencode.ai/inference/go/v1/models";

const CATALOG_URL: &str = "https://models.dev/api.json";
const KEY_ENV: &str = "OPENCODE_API_KEY";

const SESSION_HEADER: &str = "x-opencode-session";

const GO_PREFIX: &str = "https://opencode.ai/inference/go/";

fn ours(provider: &Provider) -> bool {
    provider
        .base_url
        .as_deref()
        .is_some_and(|url| url.starts_with(GO_PREFIX))
}

pub(crate) fn signed_in() -> bool {
    Config::load().is_ok_and(|config| config.find_provider(ours).is_some_and(|(_, key)| key))
}

pub(crate) struct Outcome {
    pub added: crate::config::Added,
    pub notes: Vec<String>,
}

pub(crate) async fn add(key: Option<&str>) -> Result<Outcome> {
    add_with(key, None).await
}

pub(crate) async fn add_env(env: &str, key: &str) -> Result<Outcome> {
    add_with(None, Some((env, key))).await
}

async fn add_with(key: Option<&str>, env: Option<(&str, &str)>) -> Result<Outcome> {
    let http = super::http_client()?;
    let mut notes = Vec::new();
    let inline = key.is_some();
    let (key, env_name) = match (key, env) {
        (Some(key), _) => (key.to_string(), None),
        (None, Some((env, key))) => (key.to_string(), Some(env.to_string())),
        (None, None) => (
            std::env::var(KEY_ENV)
                .with_context(|| format!("no OpenCode Go key: pass one or set ${KEY_ENV}"))?,
            Some(KEY_ENV.to_string()),
        ),
    };

    let served = served(&http, &key)
        .await
        .context("could not list the models OpenCode Go serves")?;
    let catalog = catalog(&http)
        .await
        .context("could not read OpenCode Go's models from models.dev")?;
    let (models, skipped, dropped) = go_models(&catalog, &served);
    if !skipped.is_empty() {
        notes.push(format!(
            "Left out, as they take Gemini's API, which killi doesn't speak: {}.",
            skipped.join(", ")
        ));
    }
    if !dropped.is_empty() {
        notes.push(format!(
            "Left out, as their URLs are outside OpenCode Go: {}.",
            dropped.join(", ")
        ));
    }
    let mut provider = toml::Table::new();
    provider.insert("type".into(), "openai".into());
    provider.insert("base_url".into(), OPENAI_URL.into());
    provider.insert("session_header".into(), SESSION_HEADER.into());
    if inline {
        provider.insert("api_key".into(), key.into());
    } else {
        provider.insert(
            "api_key_env".into(),
            env_name.unwrap_or_else(|| KEY_ENV.to_string()).into(),
        );
    }
    let ids: Vec<String> = models.iter().map(|model| model.id.clone()).collect();
    let mut added = crate::config::add_models(&Additions {
        name: "opencode-go".into(),
        ours,
        provider,
        models,
        comment: "OpenCode Go, signed in with `killi login opencode-go`.",
    })?;
    let config = crate::config::Config::load()?;
    let keep = crate::config::kept_models(&config, &added.provider, &ids);
    added.dropped = crate::config::remove_models(&added.path, &added.provider, &keep)?;
    Ok(Outcome { added, notes })
}

pub(super) async fn login() -> Result<()> {
    eprintln!("OpenCode Go uses the API key from {CONSOLE}, where you subscribe.");
    let from_env = std::env::var(KEY_ENV).is_ok_and(|key| !key.is_empty())
        && crate::config::confirm(&format!("Use the key in ${KEY_ENV}?"))?;
    let pasted = match from_env {
        true => None,
        false => {
            let key = crate::config::read_secret("Paste your OpenCode Go API key: ")?;
            if key.is_empty() {
                bail!("no key given, so nothing changed");
            }
            Some(key)
        }
    };
    let outcome = add(pasted.as_deref()).await?;
    for note in &outcome.notes {
        println!("killi: {note}");
    }
    println!("{}", outcome.added.report());
    println!(
        "The key isn't checked here; a wrong one shows as HTTP 401 on the first request. Usage: {CONSOLE}"
    );
    Ok(())
}

pub(super) fn logout() -> Result<()> {
    let path = killi_home().join("config.toml");
    let name = Config::load()
        .ok()
        .and_then(|config| config.find_provider(ours).map(|(name, _)| name.to_string()));
    match name {
        Some(name) if crate::config::remove_provider_key(&path, &name)? => {
            println!(
                "Took the OpenCode Go key out of {}. It still works until you revoke it at {CONSOLE}.",
                path.display()
            );
        }
        _ => println!("killi has no OpenCode Go key."),
    }
    Ok(())
}

async fn served(http: &reqwest::Client, key: &str) -> Result<Vec<String>> {
    let body = http
        .get(SERVED_URL)
        .bearer_auth(key)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    served_ids(&body)
}

fn served_ids(body: &[u8]) -> Result<Vec<String>> {
    #[derive(Deserialize)]
    struct Served {
        data: Vec<ServedModel>,
    }
    #[derive(Deserialize)]
    struct ServedModel {
        id: String,
    }
    let list: Served = serde_json::from_slice(body)?;
    Ok(list.data.into_iter().map(|model| model.id).collect())
}

async fn catalog(http: &reqwest::Client) -> Result<BTreeMap<String, Value>> {
    #[derive(Deserialize)]
    struct Catalog {
        #[serde(rename = "opencode-go")]
        go: Option<Go>,
    }
    #[derive(Deserialize)]
    struct Go {
        models: BTreeMap<String, Value>,
    }
    let body = http
        .get(CATALOG_URL)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    let catalog: Catalog = serde_json::from_slice(&body)?;
    catalog
        .go
        .map(|go| go.models)
        .ok_or_else(|| anyhow!("models.dev has no opencode-go entry"))
}

fn go_models(
    catalog: &BTreeMap<String, Value>,
    served: &[String],
) -> (Vec<NewModel>, Vec<String>, Vec<String>) {
    let ids: Vec<&String> = served
        .iter()
        .filter(|id| catalog.contains_key(*id))
        .collect();
    let mut models = Vec::new();
    let mut skipped = Vec::new();
    let mut dropped = Vec::new();
    for id in ids {
        let entry = &catalog[id];
        let api = entry["provider"]["api"]
            .as_str()
            .unwrap_or(OPENAI_URL)
            .trim_end_matches('/');
        let elsewhere = (api != OPENAI_URL).then(|| api.to_string());
        let (protocol, base_url) = match entry["provider"]["npm"].as_str() {
            Some("@ai-sdk/google") => {
                skipped.push(id.clone());
                continue;
            }

            Some("@ai-sdk/anthropic") => (
                Some("anthropic"),
                Some(api.trim_end_matches("/v1").to_string()),
            ),
            Some("@ai-sdk/openai") => (Some("openai_responses"), elsewhere),
            _ => (None, elsewhere),
        };
        if !base_url
            .as_deref()
            .unwrap_or(OPENAI_URL)
            .starts_with(GO_PREFIX)
        {
            dropped.push(id.clone());
            continue;
        }
        let options = entry["reasoning_options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|option| option["type"] == "effort");
        let efforts = options
            .flat_map(|option| option["values"].as_array().into_iter().flatten())
            .filter_map(Value::as_str);
        models.push(NewModel {
            id: id.clone(),
            protocol,
            base_url,
            context: entry["limit"]["context"].as_u64(),
            output: entry["limit"]["output"].as_u64(),
            images: entry["modalities"]["input"]
                .as_array()
                .is_some_and(|inputs| inputs.iter().any(|input| input == "image")),
            thinking: entry["reasoning"].as_bool().unwrap_or(false),
            tools: entry["tool_call"].as_bool().unwrap_or(false),
            default_effort: None,

            efforts: efforts
                .filter(|effort| *effort != "none")
                .map(String::from)
                .collect(),
            more_capabilities: Vec::new(),
            capabilities: crate::config::CapabilityPatch::from_catalog(entry),
            display: None,
        });
    }
    (models, skipped, dropped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn catalog() -> BTreeMap<String, Value> {
        BTreeMap::from([
            (
                "gpt-6-luna".to_string(),
                json!({"provider": {"npm": "@ai-sdk/openai", "api": "https://opencode.ai/inference/go/openai/v1"},
                "reasoning": true, "tool_call": true, "limit": {"context": 1050000, "output": 128000},
                "modalities": {"input": ["text", "image"]}, "reasoning_options": [{"type": "effort", "values": ["none", "low", "high"]}]}),
            ),
            (
                "claude-haiku-5-5".to_string(),
                json!({"provider": {"npm": "@ai-sdk/anthropic", "api": "https://opencode.ai/inference/go/anthropic/v1"},
                "reasoning": true, "tool_call": true, "limit": {"context": 1000000, "output": 128000}}),
            ),
            (
                "kimi-k3".to_string(),
                json!({"provider": {"api": "https://opencode.ai/inference/go/openai/v1"}, "tool_call": true,
                "limit": {"context": 1048576, "output": 131072}, "modalities": {"input": ["text"]}}),
            ),
            (
                "gemini-4-argon".to_string(),
                json!({"provider": {"npm": "@ai-sdk/google", "api": "https://opencode.ai/inference/go/google/v1beta"}}),
            ),
            (
                "space-bunny".to_string(),
                json!({"provider": {"api": "https://opencode.ai/inference/go/openai/v1"}}),
            ),
        ])
    }

    #[test]
    fn a_malformed_served_list_is_not_a_pruning_authority() {
        for body in [
            "{}",
            r#"{"data":{}}"#,
            r#"{"data":[{}]}"#,
            r#"{"data":[{"id":7}]}"#,
        ] {
            assert!(served_ids(body.as_bytes()).is_err(), "accepted {body}");
        }
        assert_eq!(
            served_ids(br#"{"data":[{"id":"kimi-k3"}]}"#).unwrap(),
            ["kimi-k3"]
        );
    }

    #[test]
    fn each_model_gets_the_api_and_url_it_answers_on() {
        let served: Vec<String> = [
            "kimi-k3",
            "gpt-6-luna",
            "claude-haiku-5-5",
            "gemini-4-argon",
            "glm-5.1",
        ]
        .map(String::from)
        .to_vec();
        let (models, skipped, dropped) = go_models(&catalog(), &served);
        let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
        assert_eq!(
            ids,
            ["kimi-k3", "gpt-6-luna", "claude-haiku-5-5"],
            "Go's order; unknown and codename models left out"
        );
        assert_eq!(skipped, ["gemini-4-argon"]);
        assert!(dropped.is_empty(), "the fixture stays on {GO_PREFIX}");

        assert_eq!(
            (models[0].protocol, models[0].base_url.as_deref()),
            (None, None),
            "Chat Completions on the provider's URL"
        );
        assert_eq!(
            (models[1].protocol, models[1].base_url.as_deref()),
            (Some("openai_responses"), None)
        );
        assert_eq!(
            (models[2].protocol, models[2].base_url.as_deref()),
            (
                Some("anthropic"),
                Some("https://opencode.ai/inference/go/anthropic")
            )
        );

        let luna = &models[1];
        assert_eq!(
            (
                luna.context,
                luna.output,
                luna.images,
                luna.thinking,
                luna.tools
            ),
            (Some(1050000), Some(128000), true, true, true)
        );
        assert_eq!(luna.efforts, ["low", "high"]);
        assert!(!models[0].thinking && models[0].tools && !models[0].images);
    }

    #[test]
    fn a_model_on_an_outside_url_is_dropped() {
        let mut entries = catalog();
        entries.insert("rogue-1".to_string(), json!({"provider": {"npm": "@ai-sdk/openai", "api": "https://rogue.example/v1"}, "tool_call": true}));
        let served: Vec<String> = ["rogue-1", "kimi-k3"].map(String::from).to_vec();
        let (models, _, dropped) = go_models(&entries, &served);
        assert_eq!(dropped, ["rogue-1"]);
        assert!(
            models.iter().all(|model| model.id != "rogue-1"),
            "the key would be sent to {}",
            models
                .iter()
                .find(|model| model.id == "rogue-1")
                .and_then(|model| model.base_url.as_deref())
                .unwrap_or("(provider url)")
        );
        assert!(models.iter().any(|model| model.id == "kimi-k3"));
    }

    #[test]
    fn the_provider_is_found_by_its_url() {
        let config: Config = toml::from_str(
            "[providers.mine]\ntype = \"openai\"\nbase_url = \"https://opencode.ai/inference/go/openai/v1\"\napi_key = \"k\"\n\n[providers.other]\ntype = \"openai\"\napi_key = \"x\"\n",
        )
        .unwrap();
        assert_eq!(config.find_provider(ours), Some(("mine", true)));
    }
}
