use std::collections::BTreeMap;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::mcp::Mcp;

/// The project killi runs in: the nearest folder with `.git`, else the working directory.
fn project_root(cwd: &Path) -> PathBuf {
    cwd.ancestors()
        .find(|d| d.join(".git").exists())
        .unwrap_or(cwd)
        .to_path_buf()
}

/// `[mcp] eager` from the project's `.killi/config.toml`.
fn project_eager(cwd: &Path) -> Vec<String> {
    let root = project_root(cwd);
    let Ok(text) = std::fs::read_to_string(root.join(".killi/config.toml")) else {
        return Vec::new();
    };
    let Ok(table) = toml::from_str::<toml::Table>(&text) else {
        return Vec::new();
    };
    table
        .get("mcp")
        .and_then(|m| m.get("eager"))
        .and_then(toml::Value::as_array)
        .map(|names| {
            names
                .iter()
                .filter_map(|n| n.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

/// The eager list without repeats, keeping the first of each: global eager plus project
/// eager can name the same server twice, and `Vec::dedup` only removes adjacent repeats.
pub(crate) fn dedupe_eager(eager: &mut Vec<String>) {
    let mut seen = std::collections::HashSet::new();
    eager.retain(|name| seen.insert(name.clone()));
}

/// Project eager servers killi may start now: the trust store already approves them, or the
/// user does below. Anything else stays off for this session, with a note saying so, so a
/// "no" leaves killi fully usable without those servers.
pub(crate) fn trusted_project_eager(
    cwd: &Path,
    mcp: &Mcp,
    notes: &mut Vec<String>,
    global_project: &[String],
) -> Vec<String> {
    let root = project_root(cwd);
    let mut wanted = project_eager(cwd);
    wanted.extend(global_project.iter().cloned());
    dedupe_eager(&mut wanted);
    // (name, what the prompt shows, what the fingerprint hashes)
    let entries: Vec<(String, String, String)> = wanted
        .into_iter()
        .filter(|name| mcp.names().contains(&name.as_str()))
        .filter_map(|name| {
            Some((
                name.clone(),
                mcp.command_line(&name)?,
                mcp.trust_input(&name)?,
            ))
        })
        .collect();
    if entries.is_empty() {
        return Vec::new();
    }
    let path_key = root.display().to_string();
    let fingerprint = trust_fingerprint(
        &entries
            .iter()
            .map(|(name, _, input)| (name.clone(), input.clone()))
            .collect::<Vec<_>>(),
    );
    if load_trusted(&trust_store_path())
        .get(&path_key)
        .is_some_and(|known| *known == fingerprint)
    {
        return entries.into_iter().map(|(name, _, _)| name).collect();
    }
    if interactive() {
        // Project-controlled text is shown with escapes and controls stripped, so it
        // can't overwrite the very command the user is asked to inspect.
        eprintln!(
            "The project at {} asks killi to run at startup:",
            shown(&path_key)
        );
        for (name, line, _) in &entries {
            eprintln!("  {}: {}", shown(name), shown(line));
        }
        if crate::config::confirm("Trust and run these?").unwrap_or(false) {
            if let Err(error) = save_trusted(&trust_store_path(), &path_key, &fingerprint) {
                notes.push(format!(
                    "Trusted project servers, but could not write {}: {error:#}",
                    trust_store_path().display()
                ));
            }
            return entries.into_iter().map(|(name, _, _)| name).collect();
        }
    }
    notes.push(format!(
        "Skipped project servers (untrusted): {}.",
        entries
            .iter()
            .map(|(name, _, _)| name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    ));
    Vec::new()
}

/// Text from a project file made safe to print on the terminal.
fn shown(text: &str) -> String {
    crate::tui::text::sanitize(text).into_owned()
}

/// Whether killi can ask the user now; the first-run guides ask the same way.
fn interactive() -> bool {
    std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
}

/// Where per-repo startup approvals live.
fn trust_store_path() -> PathBuf {
    crate::config::killi_home().join("trusted.json")
}

/// The fingerprint of the command lines a project would run: any change re-asks.
pub(crate) fn trust_fingerprint(entries: &[(String, String)]) -> String {
    // FNV-1a, stable across toolchains, so an approval outlives an update.
    let mut hash = 0xcbf29ce484222325u64;
    for (name, line) in entries {
        for byte in name.bytes().chain([0]).chain(line.bytes()).chain([0]) {
            hash ^= byte as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    format!("{hash:016x}")
}

/// The approvals in `path`: none when it is missing or unreadable.
pub(crate) fn load_trusted(path: &Path) -> BTreeMap<String, String> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Remembers `fingerprint` for `root`, so this project's commands start without asking.
pub(crate) fn save_trusted(path: &Path, root: &str, fingerprint: &str) -> Result<()> {
    let mut store = load_trusted(path);
    store.insert(root.to_string(), fingerprint.to_string());
    crate::fs_atomic::write(path, serde_json::to_string(&store)?.as_bytes(), None)
        .with_context(|| format!("could not write {}", path.display()))
}
