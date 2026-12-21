mod anthropic;
mod command;
mod custom;
mod edit;
mod gemini;
mod grok;
mod guide;
mod import;
mod kimi;
mod mimo;
mod minimax;
mod models;
mod muse;
mod qwen;
mod resolve;
mod stepfun;
mod unisound;
mod yaml;
mod zai;

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::Result;
use serde::Deserialize;

pub use anthropic::{ABOUT as ANTHROPIC_ABOUT, add as add_anthropic, ours as anthropic_ours};
pub use command::command_guide_if_first;
pub(crate) use command::{confirm, read_line, read_secret, select};
pub use custom::{
    ABOUT as CUSTOM_ABOUT, add as add_custom, name as custom_name, served as custom_served,
    suggested_name as custom_suggested_name,
};
pub use edit::{
    remove_models, remove_provider_key, set_advisor_model, set_backup_model, set_image, set_mode,
    set_model_effort, set_search, set_swarm, set_swarm_parallel, set_ui_theme, set_verbosity,
};
pub use gemini::{ABOUT as GEMINI_ABOUT, add as add_gemini, ours as gemini_ours};
pub use grok::{
    ABOUT as GROK_ABOUT, BASE_URL as GROK_BASE_URL, add as add_grok, models as grok_models,
    ours as grok_ours,
};
pub use guide::{init, start_if_missing};
pub use import::import_command;
pub use kimi::{ABOUT as KIMI_ABOUT, add as add_kimi, ours as kimi_ours};
pub use mimo::{ABOUT as MIMO_ABOUT, add as add_mimo, ours as mimo_ours};
pub use minimax::{ABOUT as MINIMAX_ABOUT, add as add_minimax, ours as minimax_ours};
pub(crate) use models::kept_models;
pub use models::{Added, Additions, NewModel, add_models};
pub use muse::{ABOUT as MUSE_ABOUT, add as add_muse, ours as muse_ours};
pub use qwen::{ABOUT as QWEN_ABOUT, add as add_qwen, ours as qwen_ours};
pub use stepfun::{ABOUT as STEPFUN_ABOUT, add as add_stepfun, ours as stepfun_ours};
pub use unisound::{ABOUT as UNISOUND_ABOUT, add as add_unisound, ours as unisound_ours};
pub use zai::{ABOUT as ZAI_ABOUT, add as add_zai, ours as zai_ours};

use edit::{KEY_FIELDS, set_default_model, with_provider_fields};
use guide::prompt_section;
use models::toml_int;
use yaml::read_yaml;

#[cfg(test)]
use command::{agree, create_command_link, rows, valid_command_name};
#[cfg(test)]
use guide::{starting_config, template};
#[cfg(test)]
use import::{
    import_claude_from, import_codex_from, import_gemini_from, import_omp_from,
    import_opencode_from, import_pi_from,
};
#[cfg(test)]
use models::{with_additions, with_models};

#[derive(Debug, Default, Deserialize)]
pub struct Config {
    pub default_model: Option<String>,

    pub backup_model: Option<String>,

    pub advisor_model: Option<String>,
    #[serde(default)]
    pub providers: BTreeMap<String, Provider>,
    #[serde(default)]
    pub models: BTreeMap<String, Model>,
    #[serde(default)]
    pub thinking: ThinkingConfig,
    #[serde(default)]
    pub agent: AgentConfig,
    #[serde(default)]
    pub skills: SkillsConfig,
    #[serde(default)]
    pub hooks: crate::hooks::HooksConfig,
    #[serde(default)]
    pub mcp: McpConfig,
    #[serde(default)]
    pub prompt: PromptConfig,
    #[serde(default)]
    pub ui: UiConfig,
    #[serde(default)]
    pub search: SearchConfig,
    #[serde(default)]
    pub image: ImageConfig,

    #[serde(default)]
    pub models_filter: ModelsFilter,
}

pub type ModelsFilter = BTreeMap<String, ProviderFilter>;

#[derive(Debug, Default, Clone, Deserialize)]
pub struct ProviderFilter {
    #[serde(default)]
    pub include: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
}

impl ProviderFilter {
    pub fn allows(&self, alias: &str) -> bool {
        let id = alias.split_once('/').map_or(alias, |(_, id)| id);
        !self
            .exclude
            .iter()
            .any(|pattern| matches(pattern, alias, id))
            && (self.include.is_empty()
                || self
                    .include
                    .iter()
                    .any(|pattern| matches(pattern, alias, id)))
    }
}

fn matches(pattern: &str, alias: &str, id: &str) -> bool {
    [alias, id]
        .iter()
        .any(|value| match pattern.strip_suffix('*') {
            Some(prefix) => value.starts_with(prefix),
            None => pattern == *value,
        })
}

#[derive(Debug, Default, Clone, Deserialize)]
pub struct SearchConfig {
    pub provider: Option<String>,

    pub url: Option<String>,
    pub api_key: Option<String>,
    pub api_key_env: Option<String>,
}

impl SearchConfig {
    pub fn settings(&self) -> crate::tools::SearchSettings {
        crate::tools::SearchSettings {
            provider: self.provider.clone().unwrap_or_default(),
            url: self.url.clone(),
            api_key: self
                .api_key
                .clone()
                .or_else(|| {
                    self.api_key_env
                        .as_deref()
                        .and_then(|name| std::env::var(name).ok())
                })
                .filter(|key| !key.is_empty()),
        }
    }
}

#[derive(Debug, Default, Clone, Deserialize)]
pub struct ImageConfig {
    pub base_url: Option<String>,

    pub model: Option<String>,
    pub api_key: Option<String>,
    pub api_key_env: Option<String>,

    pub size: Option<String>,
}

impl ImageConfig {
    pub fn settings(&self) -> crate::image::Settings {
        crate::image::Settings {
            base_url: self.base_url.clone().unwrap_or_default(),
            model: self.model.clone().unwrap_or_default(),
            size: self.size.clone().unwrap_or_default(),
            api_key: self
                .api_key
                .clone()
                .or_else(|| {
                    self.api_key_env
                        .as_deref()
                        .and_then(|name| std::env::var(name).ok())
                })
                .filter(|key| !key.is_empty()),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct UiConfig {
    pub theme: Option<String>,

    pub fullscreen: Option<bool>,

    pub recap: Option<bool>,
}

#[derive(Debug, Default, Clone, Deserialize)]
pub struct PromptConfig {
    pub system: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct McpConfig {
    #[serde(default)]
    pub eager: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct AgentConfig {
    pub compact_at: Option<u64>,

    #[serde(default)]
    pub plan_allow: Vec<String>,

    pub notify_after: Option<u64>,

    pub notify: Option<bool>,

    pub swarm_parallel: Option<usize>,

    pub subagent_timeout: Option<u64>,

    pub swarm: Option<bool>,

    pub verbosity: Option<crate::verbosity::Verbosity>,

    pub mode: Option<ModeLine>,

    pub peers: Option<bool>,

    pub max_steps: Option<u32>,

    pub max_steps_interactive: Option<u32>,
}

pub(crate) const DEFAULT_MAX_STEPS: u32 = 200;

pub(crate) const DEFAULT_SWARM_PARALLEL: usize = 8;

pub(crate) const DEFAULT_SUBAGENT_TIMEOUT_MINUTES: u64 = 30;

pub(crate) const DEFAULT_NOTIFY_AFTER_SECONDS: u64 = 10;

pub(crate) const DEFAULT_COMPACT_AT: u64 = 256_000;

pub(crate) const DEFAULT_RECAP: bool = true;

impl AgentConfig {
    pub fn max_steps(&self) -> Option<u32> {
        Some(self.max_steps.unwrap_or(DEFAULT_MAX_STEPS)).filter(|n| *n > 0)
    }

    pub fn max_steps_interactive(&self) -> Option<u32> {
        self.max_steps_interactive.filter(|n| *n > 0)
    }

    pub fn swarm_on(&self) -> bool {
        self.swarm.unwrap_or(true)
    }

    pub fn peers_on(&self) -> bool {
        self.peers.unwrap_or(true)
    }

    pub fn verbosity(&self) -> crate::verbosity::Verbosity {
        match (self.verbosity, self.mode) {
            (Some(verbosity), _) => verbosity,
            (None, Some(ModeLine::Legacy(verbosity))) => verbosity,
            _ => Default::default(),
        }
    }

    pub fn mode(&self) -> crate::mode::Mode {
        match self.mode {
            Some(ModeLine::Work(mode)) => mode,
            _ => Default::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModeLine {
    Work(crate::mode::Mode),
    Legacy(crate::verbosity::Verbosity),
}

impl<'de> Deserialize<'de> for ModeLine {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        if let Some(mode) = crate::mode::Mode::parse(&name) {
            return Ok(ModeLine::Work(mode));
        }
        if let Some(verbosity) = crate::verbosity::Verbosity::parse(&name) {
            return Ok(ModeLine::Legacy(verbosity));
        }
        Err(serde::de::Error::custom(format!(
            "unknown mode `{name}`, expected `focus` or `orchestrate`"
        )))
    }
}

#[derive(Debug, Default, Deserialize)]
pub struct SkillsConfig {
    #[serde(default)]
    pub dirs: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct Provider {
    #[serde(rename = "type")]
    pub kind: String,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub api_key_env: Option<String>,
    #[serde(default)]
    pub custom_headers: BTreeMap<String, String>,

    #[serde(default)]
    pub tool_names: BTreeMap<String, String>,

    pub session_header: Option<String>,

    pub ca_file: Option<String>,
}

impl Provider {
    fn key(&self) -> Option<String> {
        match (&self.api_key, &self.api_key_env) {
            (_, Some(var)) => std::env::var(var).ok(),
            (Some(key), None) => Some(key.clone()),
            (None, None) => None,
        }
        .filter(|key| !key.is_empty())
    }
}

#[derive(Debug, Deserialize)]
pub struct Model {
    pub provider: String,
    pub model: String,
    pub max_context_size: Option<u64>,
    pub max_output_size: Option<u64>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    pub protocol: Option<String>,

    pub base_url: Option<String>,

    #[serde(default)]
    pub cache_control: bool,
    pub default_effort: Option<String>,
    #[serde(default)]
    pub support_efforts: Vec<String>,

    #[serde(default)]
    pub display_name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
pub struct ThinkingConfig {
    pub enabled: Option<bool>,
}

#[derive(Clone)]
pub struct ResolvedModel {
    pub alias: String,
    pub model: String,
    pub display_name: Option<String>,
    pub protocol: Protocol,
    pub base_url: String,
    pub api_key: String,
    pub headers: BTreeMap<String, String>,

    pub tool_names: BTreeMap<String, String>,

    pub session_header: Option<String>,

    pub ca_file: Option<String>,
    pub max_output: Option<u64>,
    pub context_window: Option<u64>,
    pub images: bool,
    pub thinking: Thinking,

    pub cache_control: bool,

    pub plan: Option<Plan>,
}

impl ResolvedModel {
    pub fn unconfigured() -> Self {
        Self {
            alias: String::new(),
            model: String::new(),
            display_name: None,
            protocol: Protocol::OpenAi,
            base_url: String::new(),
            api_key: String::new(),
            headers: Default::default(),
            tool_names: Default::default(),
            session_header: None,
            ca_file: None,
            max_output: None,
            context_window: None,
            images: false,
            thinking: Thinking::Off,
            cache_control: false,
            plan: None,
        }
    }
}

impl std::fmt::Debug for ResolvedModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let key = if self.api_key.is_empty() {
            "unset".to_string()
        } else {
            format!("<redacted {} chars>", self.api_key.len())
        };
        f.debug_struct("ResolvedModel")
            .field("alias", &self.alias)
            .field("model", &self.model)
            .field("display_name", &self.display_name)
            .field("protocol", &self.protocol)
            .field("base_url", &self.base_url)
            .field("api_key", &key)
            .field("headers", &self.headers)
            .field("tool_names", &self.tool_names)
            .field("session_header", &self.session_header)
            .field("ca_file", &self.ca_file)
            .field("max_output", &self.max_output)
            .field("context_window", &self.context_window)
            .field("images", &self.images)
            .field("thinking", &self.thinking)
            .field("cache_control", &self.cache_control)
            .field("plan", &self.plan)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Plan {
    ChatGpt,

    Grok,
}

impl Plan {
    pub fn of(kind: &str) -> Option<Plan> {
        match kind {
            "chatgpt" => Some(Plan::ChatGpt),
            "grok" => Some(Plan::Grok),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Protocol {
    OpenAi,

    Anthropic,

    Responses,

    CommandCode,
}

fn key_reason(provider: &Provider) -> String {
    match (&provider.api_key, &provider.api_key_env) {
        (_, Some(var)) => format!("${var} isn't set"),
        (Some(_), None) => "api_key is blank".to_string(),
        (None, None) => "no api_key or api_key_env".to_string(),
    }
}

fn no_key_yet(alias: &str, provider: &Provider) -> String {
    format!("model `{alias}` needs a key, but {}", key_reason(provider))
}

fn no_key(alias: &str, name: &str, provider: &Provider) -> String {
    let advice = match provider.api_key_env {
        Some(_) => format!(
            "export it, or set api_key under [providers.{name}] in ~/.killi/config.toml, or start with -m <provider/model>"
        ),
        None => format!("set api_key under [providers.{name}] in ~/.killi/config.toml"),
    };
    format!("{}: {advice}", no_key_yet(alias, provider))
}

#[derive(Debug, Clone, PartialEq)]
pub enum Thinking {
    Off,

    On,
    Effort(String),
}

pub async fn sync_models(only: Option<&str>) -> Result<Vec<String>> {
    let config = Config::load()?;
    let mut out = Vec::new();
    for (name, provider) in &config.providers {
        if only.is_some_and(|want| want != name) {
            continue;
        }
        let Some(key) = provider.key() else {
            continue;
        };
        let Some(base) = provider.base_url.as_deref() else {
            continue;
        };
        let inline = provider.api_key.is_some() && provider.api_key_env.is_none();
        let synced = if base.starts_with("https://opencode.ai/inference/go/") {
            let result = match (inline, provider.api_key_env.as_deref()) {
                (true, _) => crate::login::opencode_go_add(Some(&key)).await,
                (false, Some(env)) => crate::login::opencode_go_add_env(env, &key).await,
                (false, None) => crate::login::opencode_go_add(None).await,
            };
            result.map(|outcome| {
                out.extend(outcome.notes);
                outcome.added
            })
        } else if zai::ours(provider) {
            match (inline, provider.api_key_env.as_deref()) {
                (true, _) => zai::add(&key).await,
                (false, Some(env)) => zai::add_env(env, &key).await,
                (false, None) => continue,
            }
        } else {
            continue;
        };
        match synced {
            Ok(added) => {
                let count = Config::load()?
                    .models
                    .values()
                    .filter(|model| model.provider == added.provider)
                    .count();
                out.push(added.report());
                out.push(format!("{}: {count} models", added.provider));
            }
            Err(error) => out.push(format!("{name}: {error:#}")),
        }
    }
    if out.is_empty() {
        out.push("No OpenCode Go or Z.ai provider with a key to sync.".to_string());
    }
    Ok(out)
}

pub fn killi_home() -> PathBuf {
    home().join(".killi")
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

#[cfg(test)]
mod tests;
