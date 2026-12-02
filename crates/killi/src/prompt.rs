//! The system prompt, built once per session and never re-rendered.

use std::fs;
use std::path::{Path, PathBuf};

use crate::config::home;
use crate::skills::Skills;

/// The built-in guidance: who the agent is and how it works. `[prompt] system` in the config
/// replaces it; the environment, instruction files, memory and skills always follow it.
pub const DEFAULT: &str = include_str!("prompt/system.md");

pub struct SystemPrompt {
    pub text: String,
    pub instruction_files: Vec<PathBuf>,
    /// Estimated at four characters per token.
    pub instruction_tokens: usize,
}

pub fn build(cwd: &Path, skills: &Skills, guidance: &str, memory: &[String]) -> SystemPrompt {
    let mut text = format!(
        "{}\n\n# Environment\n- Working directory: {}\n- Each bash call starts a fresh shell in the working directory; `cd` doesn't carry over to the next call.\n",
        guidance.trim_end(),
        cwd.display(),
    );
    let listing = top_level(cwd);
    if !listing.is_empty() {
        text.push_str(&format!("- Top of the working directory: {listing}\n"));
    }
    let files = instruction_files(cwd);
    let mut instructions = String::new();
    for (path, content) in &files {
        instructions.push_str(&format!(
            "\n<file path=\"{}\">\n{}\n</file>\n",
            path.display(),
            content.trim()
        ));
    }
    if !files.is_empty() {
        text.push_str(
            "\n# Instructions\nThe files below hold the user's and the project's standing instructions. Follow them; the user's messages in this conversation take precedence.\n",
        );
        text.push_str(&instructions);
    }
    text.push_str(&crate::memory::section(memory));
    text.push_str(&skills.prompt_section());
    SystemPrompt {
        text,
        instruction_files: files.into_iter().map(|(path, _)| path).collect(),
        instruction_tokens: instructions.len().div_ceil(4),
    }
}

/// The working directory's entries, folders marked with `/`, honoring .gitignore; at most 50.
fn top_level(cwd: &Path) -> String {
    const MAX: usize = 50;
    let mut names: Vec<String> = ignore::WalkBuilder::new(cwd)
        .max_depth(Some(1))
        .hidden(false)
        .filter_entry(|e| e.file_name() != ".git")
        .build()
        .flatten()
        .filter(|e| e.depth() == 1)
        .map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if e.file_type().is_some_and(|t| t.is_dir()) {
                format!("{name}/")
            } else {
                name
            }
        })
        .collect();
    names.sort();
    let more = names.len().saturating_sub(MAX);
    names.truncate(MAX);
    let mut listing = names.join(", ");
    if more > 0 {
        listing.push_str(&format!(" and {more} more"));
    }
    listing
}

/// `~/.agents/AGENTS.md`, then for each directory from the git root down to `cwd` its
/// `AGENTS.md`, or `CLAUDE.md` (with `@file` lines expanded) when there is no `AGENTS.md`.
fn instruction_files(cwd: &Path) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    if let Some(global) = first_existing(&home().join(".agents"), &["AGENTS.md", "agents.md"]) {
        push_nonempty(
            &mut found,
            global.clone(),
            fs::read_to_string(&global).unwrap_or_default(),
        );
    }
    let root = cwd
        .ancestors()
        .find(|dir| dir.join(".git").exists())
        .unwrap_or(cwd);
    let mut chain: Vec<&Path> = cwd
        .ancestors()
        .take_while(|dir| dir.starts_with(root))
        .collect();
    chain.reverse();
    for dir in chain {
        if let Some(agents) = first_existing(dir, &["AGENTS.md", "agents.md"]) {
            push_nonempty(
                &mut found,
                agents.clone(),
                fs::read_to_string(&agents).unwrap_or_default(),
            );
        } else if let Some(claude) = first_existing(dir, &["CLAUDE.md"]) {
            push_nonempty(
                &mut found,
                claude.clone(),
                expand_imports(dir, &fs::read_to_string(&claude).unwrap_or_default()),
            );
        }
    }
    found
}

fn first_existing(dir: &Path, names: &[&str]) -> Option<PathBuf> {
    names
        .iter()
        .map(|name| dir.join(name))
        .find(|path| path.is_file())
}

fn push_nonempty(found: &mut Vec<(PathBuf, String)>, path: PathBuf, content: String) {
    let canonical = fs::canonicalize(&path).unwrap_or(path);
    if !content.trim().is_empty() && !found.iter().any(|(seen, _)| *seen == canonical) {
        found.push((canonical, content));
    }
}

/// Replaces lines that are exactly `@path` with that file's contents, one level deep.
fn expand_imports(dir: &Path, text: &str) -> String {
    text.lines()
        .map(|line| match line.trim().strip_prefix('@') {
            Some(target) if !target.is_empty() && !target.contains(char::is_whitespace) => {
                let path = match target.strip_prefix("~/") {
                    Some(rest) => home().join(rest),
                    None => dir.join(target),
                };
                fs::read_to_string(path).unwrap_or_else(|_| line.to_string())
            }
            _ => line.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The local date as `YYYY-MM-DD`. Told to the model as a reminder instead of living in
/// the system prompt, which is fixed at startup and would go stale.
pub(crate) fn today() -> String {
    // SAFETY: `time` and `localtime_r` only write to the locals passed in.
    let tm = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        tm
    };
    format!(
        "{:04}-{:02}-{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_carries_no_baked_date() {
        let dir = std::env::temp_dir().join(format!("killi-env-date-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let prompt = build(&dir, &Skills::default(), "guide", &[]);
        assert!(
            prompt
                .text
                .contains("# Environment\n- Working directory: "),
            "{}",
            prompt.text
        );
        assert!(
            !prompt.text.contains(&today()),
            "a date baked into the fixed prompt would go stale: {}",
            prompt.text
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn top_level_lists_entries_and_skips_ignored_ones() {
        let root = std::env::temp_dir().join(format!("killi-listing-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join("target")).unwrap();
        fs::write(root.join(".gitignore"), "target/\n").unwrap();
        fs::write(root.join("Cargo.toml"), "").unwrap();
        assert_eq!(top_level(&root), ".gitignore, Cargo.toml, src/");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn nested_agents_files_are_found_once() {
        let root = std::env::temp_dir().join(format!("killi-nested-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::create_dir_all(root.join("web/src")).unwrap();
        fs::write(root.join("web/AGENTS.md"), "use pnpm").unwrap();
        let mut instructions = Instructions::new(&root, &[], &root.join("memory.md"));
        instructions.touched(&root.join("web/src/app.ts"));
        instructions.touched(&root.join("web/src/other.ts"));
        let found = instructions.take_found();
        assert_eq!(found.len(), 1);
        assert!(found[0].ends_with("web/AGENTS.md"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn memory_follows_the_instructions_and_leaves_no_section_when_empty() {
        let dir = std::env::temp_dir().join(format!("killi-memory-prompt-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("AGENTS.md"), "be terse").unwrap();
        let skills = Skills::default();
        let prompt = build(&dir, &skills, "guide", &["Uses pnpm".to_string()]);
        assert!(
            prompt.text.contains("# Memory\n") && prompt.text.contains("- Uses pnpm"),
            "{}",
            prompt.text
        );
        let instructions = prompt.text.find("# Instructions").unwrap();
        let memory = prompt.text.find("# Memory").unwrap();
        assert!(instructions < memory, "memory follows the instructions");
        let empty = build(&dir, &skills, "guide", &[]);
        assert!(!empty.text.contains("# Memory"), "{}", empty.text);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_memory_change_is_noticed_once_and_a_write_by_this_session_is_not() {
        let dir = std::env::temp_dir().join(format!("killi-memory-watch-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let memory = dir.join("memory.md");
        let mut instructions = Instructions::new(&dir, &[], &memory);
        assert!(!instructions.memory_changed());
        fs::write(&memory, "- Uses pnpm\n").unwrap();
        assert!(instructions.memory_changed());
        assert!(!instructions.memory_changed());
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&memory, "- Uses pnpm, never npm\n").unwrap();
        instructions.refresh_memory();
        assert!(!instructions.memory_changed());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn claude_md_imports_are_expanded() {
        let dir = std::env::temp_dir().join(format!("killi-prompt-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("RULES.md"), "be terse").unwrap();
        assert_eq!(
            expand_imports(&dir, "intro\n@RULES.md\n@missing.md"),
            "intro\nbe terse\n@missing.md"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}

/// Instruction files beyond the system prompt: nested `AGENTS.md` files found as the agent
/// works in subfolders, and loaded ones that change on disk. Both reach the model as appended
/// reminders, so the system prompt and its cache stay as they are.
#[derive(Clone, Default)]
pub struct Instructions {
    root: PathBuf,
    known: std::collections::HashSet<PathBuf>,
    found: Vec<String>,
    loaded: Vec<(PathBuf, Option<std::time::SystemTime>)>,
    /// The user's memory, watched so a change made outside this session is noticed: the memory
    /// section of the system prompt was built when the session started.
    memory: (PathBuf, Option<std::time::SystemTime>),
}

impl Instructions {
    pub fn new(cwd: &Path, loaded: &[PathBuf], memory: &Path) -> Self {
        let root = cwd
            .ancestors()
            .find(|dir| dir.join(".git").exists())
            .unwrap_or(cwd)
            .to_path_buf();
        Self {
            root,
            known: loaded.iter().cloned().collect(),
            found: Vec::new(),
            loaded: loaded.iter().map(|p| (p.clone(), modified(p))).collect(),
            memory: (memory.to_path_buf(), modified(memory)),
        }
    }

    /// Notes any AGENTS.md between the project root and `path` that the model hasn't seen.
    pub fn touched(&mut self, path: &Path) {
        let Ok(relative) = path.strip_prefix(&self.root) else {
            return;
        };
        let mut dir = self.root.clone();
        for part in relative.parent().into_iter().flat_map(Path::components) {
            dir.push(part);
            let Some(file) = first_existing(&dir, &["AGENTS.md", "agents.md", "CLAUDE.md"]) else {
                continue;
            };
            let file = fs::canonicalize(&file).unwrap_or(file);
            if self.known.insert(file.clone()) && path != file {
                self.found.push(file.display().to_string());
            }
        }
    }

    pub fn take_found(&mut self) -> Vec<String> {
        std::mem::take(&mut self.found)
    }

    /// Forgets which nested files the model was already told of, so the next path under one
    /// names it again: for a conversation that no longer holds those reminders, because a
    /// compaction took them or a subagent starts without its parent's history. Files found
    /// but not yet told stay waiting.
    pub fn forget_told(&mut self) {
        self.known = self
            .loaded
            .iter()
            .map(|(path, _)| path.clone())
            .chain(self.found.iter().map(PathBuf::from))
            .collect();
    }

    /// Loaded instruction files that changed since the last check.
    pub fn changed(&mut self) -> Vec<String> {
        let mut changed = Vec::new();
        for (path, seen) in &mut self.loaded {
            let now = modified(path);
            if now != *seen {
                *seen = now;
                changed.push(path.display().to_string());
            }
        }
        changed
    }

    /// Whether the user's memory changed since this session read it.
    pub fn memory_changed(&mut self) -> bool {
        let now = modified(&self.memory.0);
        if now != self.memory.1 {
            self.memory.1 = now;
            true
        } else {
            false
        }
    }

    /// Takes the memory's current stamp after this session wrote it, so the write isn't
    /// reported back as someone else's edit.
    pub fn refresh_memory(&mut self) {
        self.memory.1 = modified(&self.memory.0);
    }
}

fn modified(path: &Path) -> Option<std::time::SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}
