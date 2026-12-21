use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};

use super::text::{sets_key, table_of, table_spans};
use crate::config::Config;

pub(crate) fn set_default_model(path: &Path, alias: &str) -> Result<()> {
    let text =
        fs::read_to_string(path).with_context(|| format!("could not read {}", path.display()))?;
    let line = format!("default_model = {}", toml::Value::String(alias.to_string()));
    let spans = table_spans(&text);
    let mut out: Vec<String> = Vec::new();
    let mut written = false;
    for (n, text_line) in text.lines().enumerate() {
        let before_tables = spans.first().is_none_or(|(_, span)| n < span.start);
        if before_tables && !written && text_line.trim().starts_with("default_model") {
            out.push(line.clone());
            written = true;
            continue;
        }
        out.push(text_line.to_string());
    }
    if !written {
        out.insert(0, line);
    }
    let new = format!("{}\n", out.join("\n"));
    toml::from_str::<Config>(&new).context("setting the default model would break the config")?;
    crate::fs_atomic::write(path, new.as_bytes(), None)
        .with_context(|| format!("could not write {}", path.display()))
}

pub fn set_backup_model(path: &Path, alias: Option<&str>) -> Result<()> {
    set_top_string(path, "backup_model", alias)
}

pub fn set_advisor_model(path: &Path, alias: Option<&str>) -> Result<()> {
    set_top_string(path, "advisor_model", alias)
}

fn set_top_string(path: &Path, key: &str, value: Option<&str>) -> Result<()> {
    let text =
        fs::read_to_string(path).with_context(|| format!("could not read {}", path.display()))?;
    let line = value.map(|value| format!("{key} = {}", toml::Value::String(value.to_string())));
    let spans = table_spans(&text);
    let mut out: Vec<String> = Vec::new();
    let mut written = false;
    for (n, text_line) in text.lines().enumerate() {
        let before_tables = spans.first().is_none_or(|(_, span)| n < span.start);
        if before_tables && sets_key(text_line.trim(), key) {
            if !written && let Some(line) = &line {
                out.push(line.clone());
                written = true;
            }
            continue;
        }
        out.push(text_line.to_string());
    }
    if !written && let Some(line) = line {
        out.insert(0, line);
    }
    let new = format!("{}\n", out.join("\n"));
    toml::from_str::<Config>(&new)
        .with_context(|| format!("setting `{key}` would break the config"))?;
    crate::fs_atomic::write(path, new.as_bytes(), None)
        .with_context(|| format!("could not write {}", path.display()))
}

pub fn set_model_effort(path: &Path, alias: &str, effort: &str) -> Result<()> {
    let text =
        fs::read_to_string(path).with_context(|| format!("could not read {}", path.display()))?;
    let line = format!(
        "default_effort = {}",
        toml::Value::String(effort.to_string())
    );
    let spans = table_spans(&text);
    let mut out: Vec<String> = Vec::new();
    let mut written = false;
    for (n, text_line) in text.lines().enumerate() {
        let in_table = table_of(&spans, n).is_some_and(|name| is_model_table(name, alias));
        if in_table && text_line.trim().starts_with("default_effort") {
            if !written {
                out.push(line.clone());
                written = true;
            }
            continue;
        }
        out.push(text_line.to_string());
    }
    if !written {
        let Some((_, span)) = spans.iter().find(|(name, _)| is_model_table(name, alias)) else {
            bail!(
                "no [models.\"{alias}\"] table in {} to set the effort in",
                path.display()
            )
        };
        out.insert(span.start + 1, line);
    }
    let new = format!("{}\n", out.join("\n"));
    toml::from_str::<Config>(&new).context("setting the effort would break the config")?;
    crate::fs_atomic::write(path, new.as_bytes(), None)
        .with_context(|| format!("could not write {}", path.display()))
}

fn model_alias(name: &str) -> Option<&str> {
    let key = name.strip_prefix("models.")?;
    Some(
        key.strip_prefix('"')
            .and_then(|k| k.strip_suffix('"'))
            .or_else(|| key.strip_prefix('\'').and_then(|k| k.strip_suffix('\'')))
            .unwrap_or(key),
    )
}

fn is_model_table(name: &str, alias: &str) -> bool {
    model_alias(name) == Some(alias)
}

pub fn remove_models(path: &Path, provider: &str, keep: &[String]) -> Result<Vec<String>> {
    let text =
        fs::read_to_string(path).with_context(|| format!("could not read {}", path.display()))?;
    let config: Config = toml::from_str(&text).context("invalid config")?;
    let stale: Vec<String> = config
        .models
        .iter()
        .filter(|(alias, model)| model.provider == provider && !keep.contains(alias))
        .map(|(alias, _)| alias.clone())
        .collect();
    if stale.is_empty() {
        return Ok(stale);
    }
    let default_stale = config
        .default_model
        .as_ref()
        .is_some_and(|alias| stale.iter().any(|stale| stale == alias));
    let backup_stale = config
        .backup_model
        .as_ref()
        .is_some_and(|alias| stale.iter().any(|stale| stale == alias));
    let advisor_stale = config
        .advisor_model
        .as_ref()
        .is_some_and(|alias| stale.iter().any(|stale| stale == alias));
    let replacement = keep
        .iter()
        .find(|alias| config.models.contains_key(*alias))
        .cloned();
    if default_stale && replacement.is_none() {
        bail!(
            "removing these models would leave default_model pointing at a model that is gone; keep one or change default_model"
        );
    }
    let spans = table_spans(&text);
    let lines: Vec<&str> = text.lines().collect();
    let mut drop = vec![false; lines.len()];
    for (name, span) in &spans {
        let Some(alias) = model_alias(name) else {
            continue;
        };
        if stale.iter().any(|stale| stale == alias) {
            let blank = |n: usize| lines[n].trim().is_empty();
            let mut end = span.end;
            while end > span.start + 1
                && (blank(end - 1) || lines[end - 1].trim_start().starts_with('#'))
            {
                end -= 1;
            }
            while end < span.end && blank(end) {
                end += 1;
            }

            let mut start = span.start;
            while start > 0 && lines[start - 1].trim_start().starts_with('#') {
                start -= 1;
            }
            if start == 0 {
                start = span.start;
            }
            drop[start..end].fill(true);
        }
    }
    let out: Vec<&str> = text
        .lines()
        .enumerate()
        .filter(|(n, _)| !drop[*n])
        .map(|(_, line)| line)
        .collect();
    let new = format!("{}\n", out.join("\n"));
    toml::from_str::<Config>(&new).context("removing models would break the config")?;
    crate::fs_atomic::write(path, new.as_bytes(), None)
        .with_context(|| format!("could not write {}", path.display()))?;
    if default_stale && let Some(replacement) = &replacement {
        set_default_model(path, replacement)?;
    }
    if backup_stale {
        set_backup_model(path, replacement.as_deref())?;
    }

    if advisor_stale {
        set_advisor_model(path, None)?;
    }
    Ok(stale)
}
