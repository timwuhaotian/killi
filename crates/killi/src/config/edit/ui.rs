use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

use super::text::{table_of, table_spans};
use crate::config::Config;

/// Writes the `[ui]` table's `theme` line `/theme` picked: replaced in place (a dotted
/// `ui.theme` line before the tables counts too), or the table is added at the end. The
/// rest of the file, comments included, is left as it is.
pub fn set_ui_theme(path: &Path, theme: &str) -> Result<()> {
    let text =
        fs::read_to_string(path).with_context(|| format!("could not read {}", path.display()))?;
    let line = format!("theme = {}", toml::Value::String(theme.to_string()));
    let spans = table_spans(&text);
    let first = spans
        .iter()
        .find(|(name, _)| name == "ui")
        .map(|(_, span)| span.start);
    let mut out: Vec<String> = Vec::new();
    let mut header = None;
    for (n, text_line) in text.lines().enumerate() {
        if Some(n) == first {
            header = Some(out.len());
        }
        let in_ui = table_of(&spans, n) == Some("ui") && text_line.trim().starts_with("theme");
        let dotted = table_of(&spans, n).is_none() && text_line.trim().starts_with("ui.theme");
        if in_ui || dotted {
            continue;
        }
        out.push(text_line.to_string());
    }
    let at = match header {
        Some(at) => at + 1,
        None => {
            out.push(String::new());
            out.push("[ui]".to_string());
            out.len()
        }
    };
    out.insert(at, line);
    let new = format!("{}\n", out.join("\n"));
    toml::from_str::<Config>(&new).context("setting [ui] theme would break the config")?;
    crate::fs_atomic::write(path, new.as_bytes(), None)
        .with_context(|| format!("could not write {}", path.display()))
}

/// Writes the `[image]` table `/image`'s setup answered: its `base_url`, `model`, `api_key`,
/// `api_key_env` and `size` lines are replaced in place, or the table is added at the end. A
/// key or size of `None` drops those lines. The rest of the file is left as it is.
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

/// Writes the `[search]` table `/web-search-config` picked: its `provider`, `url`, `api_key`
/// and `api_key_env` lines are replaced in place, or the table is added at the end. A key of
/// `None` drops the key lines, so one set for another provider is never reused. The rest of
/// the file, comments included, is left as it is.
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
