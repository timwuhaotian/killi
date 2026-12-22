use super::*;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};

use anyhow::{Context, Result};

#[derive(Debug, Default)]
pub struct NewModel {
    pub id: String,

    pub protocol: Option<&'static str>,

    pub base_url: Option<String>,
    pub context: Option<u64>,
    pub output: Option<u64>,
    pub images: bool,
    pub thinking: bool,
    pub tools: bool,

    pub more_capabilities: Vec<&'static str>,
    pub capabilities: CapabilityPatch,

    pub display: Option<&'static str>,
    pub default_effort: Option<String>,
    pub efforts: Vec<String>,
}

pub struct Additions {
    pub name: String,

    pub ours: fn(&Provider) -> bool,
    pub provider: toml::Table,
    pub models: Vec<NewModel>,

    pub comment: &'static str,
}

pub struct Added {
    pub path: PathBuf,
    pub provider: String,
    pub aliases: Vec<String>,
    pub repaired: Vec<String>,
    pub starts_on: Option<String>,

    pub dropped: Vec<String>,

    pub notes: Vec<String>,
}

impl Added {
    pub fn report(&self) -> String {
        let mut out = match self.aliases.is_empty() {
            true => format!("Its models are already in {}.", self.path.display()),
            false => format!(
                "Added to {}: {}.",
                self.path.display(),
                self.aliases.join(", ")
            ),
        };
        if let Some(note) = self.repair_note() {
            out.push_str(&format!("\n{note}"));
        }
        if !self.dropped.is_empty() {
            out.push_str(&format!(
                "\nNo longer served, removed: {}.",
                self.dropped.join(", ")
            ));
        }
        for note in &self.notes {
            out.push_str(&format!("\n{note}"));
        }
        match &self.starts_on {
            _ if self.aliases.is_empty() => {}
            Some(default) if self.aliases.contains(default) => out.push_str(&format!(
                "\nkilli starts on `{default}`; /model picks another."
            )),
            _ => out.push_str("\nPick a tool-capable model with /model."),
        }
        out
    }

    pub fn repair_note(&self) -> Option<String> {
        (!self.repaired.is_empty()).then(|| {
            format!(
                "Repaired [providers.{}]: set {}.",
                self.provider,
                self.repaired.join(", ")
            )
        })
    }
}

pub(crate) fn kept_models(config: &Config, provider: &str, served: &[String]) -> Vec<String> {
    config
        .models
        .iter()
        .filter(|(alias, model)| {
            model.provider == provider
                && served.contains(&model.model)
                && config.model_allowed(alias)
        })
        .map(|(alias, _)| alias.clone())
        .collect()
}

pub fn add_models(additions: &Additions) -> Result<Added> {
    let dir = killi_home();
    let path = dir.join("config.toml");
    let text = match fs::read_to_string(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        read => Some(read.with_context(|| format!("could not read {}", path.display()))?),
    };
    let (out, name, added, repaired) =
        with_additions(text.as_deref().unwrap_or_default(), additions)?;
    let keyed = KEY_FIELDS
        .iter()
        .any(|field| additions.provider.contains_key(*field));
    match &text {
        Some(text) if *text == out => {}
        Some(_) => crate::fs_atomic::write(&path, out.as_bytes(), keyed.then_some(0o600))
            .with_context(|| format!("could not write {}", path.display()))?,
        None => {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&dir)?;
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)?;
            file.write_all(out.as_bytes())?;
            file.write_all(prompt_section().as_bytes())?;
        }
    }
    let config: Config = toml::from_str(&out)?;
    let starts_on = match config.default_model.as_deref() {
        Some(default) if added.iter().any(|alias| alias == default) => Some(default.to_string()),
        _ => None,
    };
    Ok(Added {
        path,
        provider: name,
        aliases: added,
        repaired,
        starts_on,
        dropped: Vec::new(),
        notes: Vec::new(),
    })
}

pub(super) fn with_additions(
    text: &str,
    additions: &Additions,
) -> Result<(String, String, Vec<String>, Vec<String>)> {
    let (out, name, existed, added) = with_models(text, additions)?;
    if !existed {
        return Ok((out, name, added, Vec::new()));
    }
    let (out, mut repaired) = with_provider_fields(&out, &name, &additions.provider)?;
    repaired.retain(|field| !KEY_FIELDS.contains(&field.as_str()));
    Ok((out, name, added, repaired))
}

fn catalog_patch(model: &NewModel) -> CapabilityPatch {
    CapabilityPatch {
        tool_use: Some(model.tools),
        image_in: Some(model.images),
        thinking: Some(model.thinking),
        always_thinking: Some(model.more_capabilities.contains(&"always_thinking")),
        ..CapabilityPatch::default()
    }
    .overlay(model.capabilities)
}

fn string_array(items: Vec<String>) -> toml::Value {
    toml::Value::Array(items.into_iter().map(toml::Value::String).collect())
}

fn capability_names(capabilities: Capabilities, more: &[&'static str]) -> Vec<String> {
    let mut names: Vec<String> = [
        (capabilities.image_in, "image_in"),
        (capabilities.thinking, "thinking"),
        (capabilities.tool_use, "tool_use"),
    ]
    .into_iter()
    .filter(|(has, _)| *has)
    .map(|(_, name)| name.to_string())
    .chain(more.iter().map(|name| (*name).to_string()))
    .collect();
    if !capabilities.tool_use {
        names.push("tool_use_unsupported".into());
    }
    if !capabilities.thinking {
        names.push("thinking_unsupported".into());
    }
    if capabilities.always_thinking && !names.iter().any(|name| name == "always_thinking") {
        names.push("always_thinking".into());
    }
    names
}

fn catalog_capability_names(model: &NewModel) -> Vec<String> {
    let dynamic = catalog_patch(model);
    let capabilities = Capabilities::default().apply(dynamic);
    let mut names = capability_names(capabilities, &model.more_capabilities);
    for (prefix, support) in [("fast", dynamic.fast), ("persistent", dynamic.persistent)] {
        if let Some(support) = support {
            let suffix = match support {
                Support::Supported => "supported",
                Support::Unsupported => "unsupported",
                Support::Unknown => "unknown",
            };
            names.push(format!("{prefix}_{suffix}"));
        }
    }
    names
}

/// The user layer carries every catalog name but the fast/persistent metadata,
/// which only `catalog_capabilities` holds.
fn user_capability_names(catalog_names: &[String]) -> Vec<String> {
    catalog_names
        .iter()
        .filter(|name| {
            let patch = CapabilityPatch::from_names(std::slice::from_ref(name));
            patch.fast.is_none() && patch.persistent.is_none()
        })
        .cloned()
        .collect()
}

fn user_capability_value(model: &NewModel) -> toml::Value {
    string_array(user_capability_names(&catalog_capability_names(model)))
}

fn expected_user_capabilities(model: &Model) -> ModelCapabilities {
    let names = user_capability_names(&model.catalog_capabilities.names);
    ModelCapabilities {
        patch: CapabilityPatch::from_names(&names),
        names,
    }
}

pub(super) fn with_models(
    text: &str,
    additions: &Additions,
) -> Result<(String, String, bool, Vec<String>)> {
    let config: Config = toml::from_str(text).context("invalid config")?;
    let existing = config
        .find_provider(additions.ours)
        .map(|(name, _)| name.to_string());
    let name = existing.clone().unwrap_or_else(|| {
        let taken = |name: &String| config.providers.contains_key(name);
        std::iter::once(additions.name.clone())
            .chain((2..).map(|n| format!("{}-{n}", additions.name)))
            .find(|name| !taken(name))
            .unwrap_or_default()
    });
    let mut synced = text.to_string();
    for model in &additions.models {
        let alias = format!("{name}/{}", model.id);
        if config.models.contains_key(&alias) {
            let existing = &config.models[&alias];
            let managed = existing.capabilities == expected_user_capabilities(existing);
            synced = super::edit::with_model_field(
                &synced,
                &alias,
                "catalog_capabilities",
                catalog_capability_value(model),
            )?;
            if managed {
                synced = super::edit::with_model_field(
                    &synced,
                    &alias,
                    "capabilities",
                    user_capability_value(model),
                )?;
            }
        }
    }
    let config: Config = toml::from_str(&synced).context("invalid config")?;
    let mut entries = toml::Table::new();
    let mut added = Vec::new();
    let mut root_added = Vec::new();
    for model in &additions.models {
        let alias = format!("{name}/{}", model.id);
        if config.models.contains_key(&alias) || entries.contains_key(&alias) {
            continue;
        }
        let mut entry = toml::Table::new();
        entry.insert("provider".into(), name.clone().into());
        entry.insert("model".into(), model.id.clone().into());
        if let Some(protocol) = model.protocol {
            entry.insert("protocol".into(), protocol.into());
        }
        if let Some(url) = &model.base_url {
            entry.insert("base_url".into(), url.clone().into());
        }
        if let Some(context) = model.context {
            entry.insert("max_context_size".into(), toml_int(context));
        }
        if let Some(output) = model.output {
            entry.insert("max_output_size".into(), toml_int(output));
        }
        let dynamic = catalog_patch(model);
        let capabilities = Capabilities::default().apply(dynamic);
        entry.insert(
            "catalog_capabilities".into(),
            catalog_capability_value(model),
        );
        entry.insert("capabilities".into(), user_capability_value(model));
        if capabilities.supports(Surface::Root) {
            root_added.push(alias.clone());
        }
        if let Some(display) = model.display {
            entry.insert("display_name".into(), display.into());
        }
        if let Some(effort) = &model.default_effort {
            entry.insert("default_effort".into(), effort.clone().into());
        }
        if !model.efforts.is_empty() {
            entry.insert(
                "support_efforts".into(),
                string_array(model.efforts.clone()),
            );
        }
        entries.insert(alias.clone(), entry.into());
        added.push(alias);
    }
    if added.is_empty() && existing.is_some() {
        return Ok((synced, name, true, added));
    }
    let mut out = String::new();
    if config.default_model.is_none()
        && let Some(default) = root_added.iter().find(|alias| config.model_allowed(alias))
    {
        out.push_str(&format!(
            "default_model = {}\n",
            toml::Value::String(default.clone())
        ));
    }
    out.push_str(&synced);
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format!("\n# {}\n", additions.comment));
    if existing.is_none() {
        let providers = toml::Table::from_iter([(
            name.clone(),
            toml::Value::Table(additions.provider.clone()),
        )]);
        out.push_str(&toml::to_string(&toml::Table::from_iter([(
            "providers".to_string(),
            toml::Value::Table(providers),
        )]))?);
    }
    if !entries.is_empty() {
        out.push('\n');
        out.push_str(&toml::to_string(&toml::Table::from_iter([(
            "models".to_string(),
            toml::Value::Table(entries),
        )]))?);
    }
    toml::from_str::<Config>(&out).context("adding the models would break the config")?;
    Ok((out, name, existing.is_some(), added))
}

fn catalog_capability_value(model: &NewModel) -> toml::Value {
    string_array(catalog_capability_names(model))
}

pub(super) fn toml_int(value: u64) -> toml::Value {
    toml::Value::Integer(value as i64)
}
