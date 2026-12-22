use anyhow::{Result, bail};
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Support {
    Supported,
    Unsupported,
    #[default]
    Unknown,
}

impl<'de> Deserialize<'de> for Support {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Value {
            Bool(bool),
            Name(String),
        }
        match Value::deserialize(deserializer)? {
            Value::Bool(true) => Ok(Support::Supported),
            Value::Bool(false) => Ok(Support::Unsupported),
            Value::Name(name) => match name.as_str() {
                "supported" => Ok(Support::Supported),
                "unsupported" => Ok(Support::Unsupported),
                "unknown" => Ok(Support::Unknown),
                _ => Err(serde::de::Error::custom(format!(
                    "unknown capability support `{name}`, expected supported, unsupported or unknown"
                ))),
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
pub struct CapabilityPatch {
    pub tool_use: Option<bool>,
    pub image_in: Option<bool>,
    pub thinking: Option<bool>,
    pub always_thinking: Option<bool>,
    pub fast: Option<Support>,
    pub persistent: Option<Support>,
}

impl CapabilityPatch {
    pub fn from_names(names: &[String]) -> Self {
        let has = |wanted: &str| names.iter().any(|name| name == wanted);
        Self {
            tool_use: if has("tool_use_unsupported") {
                Some(false)
            } else {
                has("tool_use").then_some(true)
            },
            image_in: if has("image_in_unsupported") {
                Some(false)
            } else {
                has("image_in").then_some(true)
            },
            thinking: if has("thinking_unsupported") {
                Some(false)
            } else {
                has("thinking").then_some(true)
            },
            always_thinking: if has("always_thinking_unsupported") {
                Some(false)
            } else {
                has("always_thinking").then_some(true)
            },
            fast: if has("fast_unsupported") {
                Some(Support::Unsupported)
            } else if has("fast_unknown") {
                Some(Support::Unknown)
            } else {
                (has("fast") || has("fast_supported")).then_some(Support::Supported)
            },
            persistent: if has("persistent_unsupported") {
                Some(Support::Unsupported)
            } else if has("persistent_unknown") {
                Some(Support::Unknown)
            } else {
                (has("persistent") || has("persistent_supported")).then_some(Support::Supported)
            },
        }
    }

    pub fn from_catalog(entry: &serde_json::Value) -> Self {
        Self {
            fast: catalog_support(entry, "fast"),
            persistent: catalog_support(entry, "persistent"),
            ..Self::default()
        }
    }

    pub fn overlay(self, later: Self) -> Self {
        Self {
            tool_use: later.tool_use.or(self.tool_use),
            image_in: later.image_in.or(self.image_in),
            thinking: later.thinking.or(self.thinking),
            always_thinking: later.always_thinking.or(self.always_thinking),
            fast: later.fast.or(self.fast),
            persistent: later.persistent.or(self.persistent),
        }
    }
}

fn catalog_support(entry: &serde_json::Value, name: &str) -> Option<Support> {
    [
        entry.get(name),
        entry["capabilities"].get(name),
        entry["features"].get(name),
    ]
    .into_iter()
    .flatten()
    .find_map(|value| match value {
        serde_json::Value::Bool(true) => Some(Support::Supported),
        serde_json::Value::Bool(false) => Some(Support::Unsupported),
        serde_json::Value::String(name) => match name.as_str() {
            "supported" => Some(Support::Supported),
            "unsupported" => Some(Support::Unsupported),
            "unknown" => Some(Support::Unknown),
            _ => None,
        },
        serde_json::Value::Object(object) => object.get("supported").and_then(|value| {
            value.as_bool().map(|supported| match supported {
                true => Support::Supported,
                false => Support::Unsupported,
            })
        }),
        _ => None,
    })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelCapabilities {
    pub names: Vec<String>,
    pub patch: CapabilityPatch,
}

impl ModelCapabilities {
    #[cfg(test)]
    pub fn resolved(&self) -> Capabilities {
        self.resolved_with(CapabilityPatch::default())
    }

    pub fn resolved_with(&self, catalog: CapabilityPatch) -> Capabilities {
        Capabilities::default().apply(catalog).apply(self.patch)
    }
}

impl<'de> Deserialize<'de> for ModelCapabilities {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Value {
            Names(Vec<String>),
            Patch(CapabilityPatch),
        }
        Ok(match Value::deserialize(deserializer)? {
            Value::Names(names) => Self {
                patch: CapabilityPatch::from_names(&names),
                names,
            },
            Value::Patch(patch) => Self {
                names: Vec::new(),
                patch,
            },
        })
    }
}

impl<const N: usize> PartialEq<[&str; N]> for ModelCapabilities {
    fn eq(&self, other: &[&str; N]) -> bool {
        self.names == other
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities {
    pub tool_use: bool,
    pub image_in: bool,
    pub thinking: bool,
    pub always_thinking: bool,
    pub fast: Support,
    pub persistent: Support,
}

impl Default for Capabilities {
    fn default() -> Self {
        Self {
            tool_use: true,
            image_in: false,
            thinking: true,
            always_thinking: false,
            fast: Support::Unknown,
            persistent: Support::Unknown,
        }
    }
}

impl Capabilities {
    pub fn apply(mut self, patch: CapabilityPatch) -> Self {
        if let Some(value) = patch.tool_use {
            self.tool_use = value;
        }
        if let Some(value) = patch.image_in {
            self.image_in = value;
        }
        if let Some(value) = patch.thinking {
            self.thinking = value;
        }
        if let Some(value) = patch.always_thinking {
            self.always_thinking = value;
        }
        if let Some(value) = patch.fast {
            self.fast = value;
        }
        if let Some(value) = patch.persistent {
            self.persistent = value;
        }
        self
    }

    pub fn supports(self, surface: Surface) -> bool {
        !surface.needs_tools() || self.tool_use
    }

    pub fn validate(self, alias: &str, surface: Surface) -> Result<()> {
        if self.supports(surface) {
            Ok(())
        } else {
            bail!("model `{alias}` does not support tool use required for {surface}")
        }
    }

    pub fn validate_thinking(self, alias: &str, thinking: &crate::config::Thinking) -> Result<()> {
        if *thinking != crate::config::Thinking::Off && !self.thinking {
            bail!("model `{alias}` does not support thinking; use effort off");
        }
        if *thinking == crate::config::Thinking::Off && self.always_thinking {
            bail!("model `{alias}` is always thinking; effort off is unavailable");
        }
        Ok(())
    }

    pub fn require(self, alias: &str, feature: Feature) -> Result<()> {
        let support = match feature {
            Feature::Fast => self.fast,
            Feature::Persistent => self.persistent,
        };
        match support {
            Support::Supported => Ok(()),
            Support::Unsupported => bail!("model `{alias}` does not support {feature}"),
            Support::Unknown => bail!("model `{alias}` has unknown {feature} support"),
        }
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Root,
    Subagent,
    Advisor,
    Pair,
    Utility,
}

impl Surface {
    fn needs_tools(self) -> bool {
        matches!(self, Surface::Root | Surface::Subagent | Surface::Pair)
    }
}

impl std::fmt::Display for Surface {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Surface::Root => "the root agent",
            Surface::Subagent => "subagents",
            Surface::Advisor => "the advisor",
            Surface::Pair => "pair agents",
            Surface::Utility => "utility requests",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    Fast,
    Persistent,
}

impl std::fmt::Display for Feature {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Feature::Fast => "fast mode",
            Feature::Persistent => "persistent mode",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_keep_legacy_configs_tool_capable_without_guessing_new_features() {
        let capabilities = Capabilities::default();
        assert!(capabilities.supports(Surface::Root));
        assert!(!capabilities.image_in);
        assert_eq!(capabilities.fast, Support::Unknown);
        assert_eq!(capabilities.persistent, Support::Unknown);
    }

    #[test]
    fn legacy_names_patch_defaults_and_do_not_open_unencoded_media() {
        let parsed: ModelCapabilities =
            toml::from_str::<Entry>("capabilities = [\"tool_use\", \"audio_in\", \"video_in\"]")
                .unwrap()
                .capabilities;
        let resolved = parsed.resolved();
        assert!(resolved.tool_use);
        assert!(!resolved.image_in && resolved.thinking);
        assert_eq!(resolved.fast, Support::Unknown);
    }

    #[derive(Deserialize)]
    struct Entry {
        capabilities: ModelCapabilities,
    }

    #[test]
    fn toml_tables_patch_only_the_fields_they_name() {
        let parsed: Entry =
            toml::from_str("capabilities = { image_in = true, fast = false }").unwrap();
        let resolved = parsed.capabilities.resolved();
        assert!(resolved.tool_use && resolved.image_in && resolved.thinking);
        assert_eq!(resolved.fast, Support::Unsupported);
        assert_eq!(resolved.persistent, Support::Unknown);
    }

    #[test]
    fn later_patches_override_earlier_catalog_values() {
        let dynamic = CapabilityPatch {
            image_in: Some(true),
            fast: Some(Support::Supported),
            ..CapabilityPatch::default()
        };
        let user = CapabilityPatch {
            image_in: Some(false),
            fast: Some(Support::Unsupported),
            ..CapabilityPatch::default()
        };
        let resolved = Capabilities::default().apply(dynamic.overlay(user));
        assert!(!resolved.image_in);
        assert_eq!(resolved.fast, Support::Unsupported);
        assert!(resolved.tool_use);
    }

    #[test]
    fn catalog_support_comes_from_metadata_not_model_names() {
        let patch = CapabilityPatch::from_catalog(&json!({
            "id": "fast-looking-name",
            "capabilities": {"fast": true, "persistent": {"supported": false}}
        }));
        assert_eq!(patch.fast, Some(Support::Supported));
        assert_eq!(patch.persistent, Some(Support::Unsupported));
        assert_eq!(
            CapabilityPatch::from_catalog(&json!({"id": "fast-persistent"})),
            CapabilityPatch::default()
        );
    }

    #[test]
    fn surfaces_require_tools_only_where_the_agent_drives_tools() {
        let capabilities = Capabilities {
            tool_use: false,
            ..Capabilities::default()
        };
        for surface in [Surface::Root, Surface::Subagent, Surface::Pair] {
            assert!(!capabilities.supports(surface));
            assert!(capabilities.validate("m", surface).is_err());
        }
        for surface in [Surface::Advisor, Surface::Utility] {
            assert!(capabilities.supports(surface));
        }
    }

    #[test]
    fn explicit_unknown_and_unsupported_feature_requests_are_refused() {
        let mut capabilities = Capabilities::default();
        assert!(
            capabilities
                .require("m", Feature::Fast)
                .unwrap_err()
                .to_string()
                .contains("unknown fast mode")
        );
        capabilities.fast = Support::Unsupported;
        assert!(
            capabilities
                .require("m", Feature::Fast)
                .unwrap_err()
                .to_string()
                .contains("does not support fast mode")
        );
        capabilities.fast = Support::Supported;
        assert!(capabilities.require("m", Feature::Fast).is_ok());
    }
}
