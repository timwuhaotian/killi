use super::*;

#[derive(Debug, Deserialize)]
pub struct Model {
    pub provider: String,
    pub model: String,
    pub max_context_size: Option<u64>,
    pub max_output_size: Option<u64>,
    #[serde(default)]
    pub capabilities: ModelCapabilities,
    #[serde(default)]
    pub catalog_capabilities: ModelCapabilities,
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

impl Model {
    pub fn resolved_capabilities(&self) -> Capabilities {
        self.capabilities
            .resolved_with(self.catalog_capabilities.patch)
    }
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
    pub capabilities: Capabilities,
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
            capabilities: Capabilities::default(),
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
            .field("capabilities", &self.capabilities)
            .field("thinking", &self.thinking)
            .field("cache_control", &self.cache_control)
            .field("plan", &self.plan)
            .finish()
    }
}

pub const COPILOT_BASE_URL: &str = "https://api.githubcopilot.com";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Plan {
    ChatGpt,
    Grok,
    Copilot,
}

impl Plan {
    pub fn of(kind: &str) -> Option<Plan> {
        match kind {
            "chatgpt" => Some(Plan::ChatGpt),
            "grok" => Some(Plan::Grok),
            "copilot" => Some(Plan::Copilot),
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

#[derive(Debug, Clone, PartialEq)]
pub enum Thinking {
    Off,
    On,
    Effort(String),
}
