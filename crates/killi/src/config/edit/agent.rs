use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

use super::text::{sets_key, table_of, table_spans};
use crate::config::{AgentConfig, Config, ModeLine};

fn set_agent_line(path: &Path, key: &str, line: String) -> Result<()> {
    set_agent_lines(path, &[(key, Some(line))])
}

fn set_agent_lines(path: &Path, changes: &[(&str, Option<String>)]) -> Result<()> {
    let text =
        fs::read_to_string(path).with_context(|| format!("could not read {}", path.display()))?;
    let spans = table_spans(&text);
    let first = spans
        .iter()
        .find(|(name, _)| name == "agent")
        .map(|(_, span)| span.start);
    let mut out: Vec<String> = Vec::new();
    let mut header = None;
    for (n, text_line) in text.lines().enumerate() {
        if Some(n) == first {
            header = Some(out.len());
        }
        let trimmed = text_line.trim();
        let table = table_of(&spans, n);
        let replaced = changes.iter().any(|(key, _)| {
            (table == Some("agent") && sets_key(trimmed, key))
                || (table.is_none() && sets_key(trimmed, &format!("agent.{key}")))
        });
        if replaced {
            continue;
        }
        out.push(text_line.to_string());
    }
    let added: Vec<String> = changes
        .iter()
        .filter_map(|(_, line)| line.clone())
        .collect();
    if !added.is_empty() {
        let at = match header {
            Some(at) => at + 1,
            None => {
                out.push(String::new());
                out.push("[agent]".to_string());
                out.len()
            }
        };
        for (offset, line) in added.into_iter().enumerate() {
            out.insert(at + offset, line);
        }
    }
    let new = format!("{}\n", out.join("\n"));
    toml::from_str::<Config>(&new).context("setting [agent] would break the config")?;
    crate::fs_atomic::write(path, new.as_bytes(), None)
        .with_context(|| format!("could not write {}", path.display()))
}

fn agent_now(path: &Path) -> AgentConfig {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| toml::from_str::<Config>(&text).ok())
        .map(|config| config.agent)
        .unwrap_or_default()
}

fn legacy_verbosity_line(agent: &AgentConfig) -> Option<String> {
    match (agent.verbosity, agent.mode) {
        (None, Some(ModeLine::Legacy(verbosity))) => {
            Some(format!("verbosity = \"{}\"", verbosity.name()))
        }
        _ => None,
    }
}

pub fn set_swarm(path: &Path, on: bool) -> Result<()> {
    set_agent_line(path, "swarm", format!("swarm = {on}"))
}

pub fn set_verbosity(path: &Path, verbosity: crate::verbosity::Verbosity) -> Result<()> {
    let legacy = matches!(agent_now(path).mode, Some(ModeLine::Legacy(_)));
    let line = Some(format!("verbosity = \"{}\"", verbosity.name()));
    if legacy {
        set_agent_lines(path, &[("verbosity", line), ("mode", None)])
    } else {
        set_agent_lines(path, &[("verbosity", line)])
    }
}

pub fn set_mode(path: &Path, mode: crate::mode::Mode) -> Result<()> {
    let line = (mode != crate::mode::Mode::Focus).then(|| format!("mode = \"{}\"", mode.name()));
    match legacy_verbosity_line(&agent_now(path)) {
        Some(verbosity) => set_agent_lines(path, &[("verbosity", Some(verbosity)), ("mode", line)]),
        None => set_agent_lines(path, &[("mode", line)]),
    }
}

pub fn set_swarm_parallel(path: &Path, parallel: usize) -> Result<()> {
    set_agent_line(
        path,
        "swarm_parallel",
        format!("swarm_parallel = {}", parallel.max(1)),
    )
}
