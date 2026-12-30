use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde::de::IgnoredAny;
use toml::Spanned;

use super::text::{table_of, table_spans};
use crate::config::{Config, SkydiveInput};

pub fn set_ui_theme(path: &Path, theme: &str) -> Result<()> {
    set_ui_string(path, "theme", theme)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn set_skydive_input(path: &Path, input: SkydiveInput) -> Result<()> {
    set_ui_string(path, "skydive_input", input.as_str())
}

#[derive(serde::Deserialize)]
struct UiFields {
    ui: Option<Spanned<BTreeMap<String, Spanned<IgnoredAny>>>>,
}

fn set_ui_string(path: &Path, key: &str, value: &str) -> Result<()> {
    let mut text =
        fs::read_to_string(path).with_context(|| format!("could not read {}", path.display()))?;
    let fields: UiFields = toml::from_str(&text).context("could not parse config")?;
    let value = toml::Value::String(value.to_string()).to_string();
    if let Some(ui) = fields.ui {
        let start = ui.span().start;
        if let Some(field) = ui.get_ref().get(key) {
            text.replace_range(field.span(), &value);
        } else if text[start..].starts_with('{') {
            let comma = if ui.get_ref().is_empty() { "" } else { ", " };
            text.insert_str(start + 1, &format!("{key} = {value}{comma}"));
        } else if text[start..].starts_with('[') {
            let end = text[start..].find('\n').map_or(text.len(), |at| start + at);
            text.insert_str(end, &format!("\n{key} = {value}"));
        } else {
            text.insert_str(0, &format!("ui.{key} = {value}\n"));
        }
    } else {
        text.push_str(&format!("\n[ui]\n{key} = {value}\n"));
    }
    toml::from_str::<Config>(&text)
        .with_context(|| format!("setting [ui] {key} would break the config"))?;
    crate::fs_atomic::write(path, text.as_bytes(), None)
        .with_context(|| format!("could not write {}", path.display()))
}

pub fn set_image(
    path: &Path,
    base_url: &str,
    model: &str,
    key: Option<&str>,
    size: Option<&str>,
) -> Result<()> {
    let text =
        fs::read_to_string(path).with_context(|| format!("could not read {}", path.display()))?;
    let value = |v: &str| toml::Value::String(v.to_string()).to_string();
    let mut fresh = vec![
        format!("base_url = {}", value(base_url)),
        format!("model = {}", value(model)),
    ];
    if let Some(key) = key.filter(|k| !k.is_empty()) {
        fresh.push(format!("api_key = {}", value(key)));
    }
    if let Some(size) = size.filter(|s| !s.is_empty()) {
        fresh.push(format!("size = {}", value(size)));
    }
    let spans = table_spans(&text);
    let first = spans
        .iter()
        .find(|(name, _)| name == "image")
        .map(|(_, span)| span.start);
    let mut out: Vec<String> = Vec::new();
    let mut header = None;
    for (n, line) in text.lines().enumerate() {
        if Some(n) == first {
            header = Some(out.len());
        }
        if table_of(&spans, n) == Some("image")
            && ["base_url", "model", "api_key", "api_key_env", "size"]
                .iter()
                .any(|key| line.trim().starts_with(key))
        {
            continue;
        }
        out.push(line.to_string());
    }
    let at = match header {
        Some(at) => at + 1,
        None => {
            out.push(String::new());
            out.push("[image]".to_string());
            out.len()
        }
    };
    for (n, line) in fresh.into_iter().enumerate() {
        out.insert(at + n, line);
    }
    let new = format!("{}\n", out.join("\n"));
    toml::from_str::<Config>(&new).context("setting [image] would break the config")?;
    let mode = key.is_some_and(|key| !key.is_empty()).then_some(0o600);
    crate::fs_atomic::write(path, new.as_bytes(), mode)
        .with_context(|| format!("could not write {}", path.display()))
}

pub fn set_search(path: &Path, provider: &str, url: Option<&str>, key: Option<&str>) -> Result<()> {
    let text =
        fs::read_to_string(path).with_context(|| format!("could not read {}", path.display()))?;
    let value = |v: &str| toml::Value::String(v.to_string()).to_string();
    let mut fresh = vec![format!("provider = {}", value(provider))];
    if let Some(url) = url.filter(|u| !u.is_empty()) {
        fresh.push(format!("url = {}", value(url)));
    }
    if let Some(key) = key.filter(|k| !k.is_empty()) {
        fresh.push(format!("api_key = {}", value(key)));
    }
    let spans = table_spans(&text);
    let first = spans
        .iter()
        .find(|(name, _)| name == "search")
        .map(|(_, span)| span.start);
    let mut out: Vec<String> = Vec::new();
    let mut header = None;
    for (n, line) in text.lines().enumerate() {
        if Some(n) == first {
            header = Some(out.len());
        }
        if table_of(&spans, n) == Some("search")
            && ["provider", "url", "api_key", "api_key_env"]
                .iter()
                .any(|key| line.trim().starts_with(key))
        {
            continue;
        }
        out.push(line.to_string());
    }
    let at = match header {
        Some(at) => at + 1,
        None => {
            out.push(String::new());
            out.push("[search]".to_string());
            out.len()
        }
    };
    for (n, line) in fresh.into_iter().enumerate() {
        out.insert(at + n, line);
    }
    let new = format!("{}\n", out.join("\n"));
    toml::from_str::<Config>(&new).context("setting [search] would break the config")?;
    let mode = key.is_some_and(|key| !key.is_empty()).then_some(0o600);
    crate::fs_atomic::write(path, new.as_bytes(), mode)
        .with_context(|| format!("could not write {}", path.display()))
}
