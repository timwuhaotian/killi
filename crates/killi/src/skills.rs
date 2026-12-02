//! Skills: folders holding a SKILL.md. Only their names go in the system prompt, about 4
//! tokens each; the `skill` tool loads one by name, or searches the descriptions locally
//! without spending model tokens. One skill is built in: `update-config`, which describes
//! this version's configuration files and keys.
//!
//! A skill can also declare sub-commands — playbooks in its own folder that other harnesses
//! expose as standalone skills, like impeccable's `polish` or `distill` (its Commands table
//! and `command-metadata.json`, see `commands`). Those are skills too, named by the command;
//! loading one loads the parent SKILL.md with the playbook appended.

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::{Value, json};

use crate::config::home;
use crate::tools::Output;

mod commands;

/// The built-in skill for killi's own configuration; a test keeps it naming every key.
const UPDATE_CONFIG: &str = include_str!("skills/update-config.md");

#[derive(Clone, Default)]
pub struct Skills {
    list: Rc<Vec<Skill>>,
}

#[derive(Clone, Debug)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
    /// The text of a built-in skill, which has no file.
    builtin: Option<&'static str>,
    /// For a sub-command: the skill that declared it, whose SKILL.md loads before this
    /// skill's own file (a playbook under the parent's folder).
    parent: Option<Parent>,
}

#[derive(Clone, Debug)]
struct Parent {
    name: String,
    path: PathBuf,
}

impl Skills {
    /// The project's `.agents/skills` and `.claude/skills` first, then `dirs`, which default
    /// to `~/.agents/skills`, then the built-in skills. The first skill with a given name wins.
    pub fn discover(cwd: &Path, dirs: &[String]) -> Self {
        let root = cwd
            .ancestors()
            .find(|d| d.join(".git").exists())
            .unwrap_or(cwd);
        let mut roots = vec![root.join(".agents/skills"), root.join(".claude/skills")];
        if dirs.is_empty() {
            roots.push(home().join(".agents/skills"));
        } else {
            roots.extend(dirs.iter().map(|d| match d.strip_prefix("~/") {
                Some(rest) => home().join(rest),
                None => PathBuf::from(d),
            }));
        }
        let mut seen = HashSet::new();
        let mut list = Vec::new();
        for dir in roots {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            let mut found: Vec<Skill> = entries
                .flatten()
                .filter_map(|e| parse(&e.path().join("SKILL.md")))
                .collect();
            found.sort_by(|a, b| a.name.cmp(&b.name));
            for skill in found {
                if seen.insert(skill.name.clone()) {
                    list.push(skill);
                }
            }
        }
        // Sub-commands come after every folder skill, so a standalone skill of the same
        // name always wins over another skill's playbook; among sub-commands the first
        // parent in discovery order wins.
        let declared: Vec<Skill> = list.iter().flat_map(commands::declared).collect();
        for skill in declared {
            if seen.insert(skill.name.clone()) {
                list.push(skill);
            }
        }
        if let Some(skill) =
            parse_text(UPDATE_CONFIG, Path::new("")).filter(|s| seen.insert(s.name.clone()))
        {
            list.push(Skill {
                builtin: Some(UPDATE_CONFIG),
                ..skill
            });
        }
        Self {
            list: Rc::new(list),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Skill> {
        self.list.iter()
    }

    /// The system prompt's skills section.
    pub fn prompt_section(&self) -> String {
        if self.list.is_empty() {
            return String::new();
        }
        let names: Vec<&str> = self.list.iter().map(|s| s.name.as_str()).collect();
        format!(
            "\n# Skills\nSkills are instructions for specific tasks. When one may apply, load it with the skill tool before starting; if unsure which, search with a query. Available: {}.\n",
            names.join(", ")
        )
    }

    fn find(&self, name: &str) -> Option<&Skill> {
        let name = name.trim().trim_start_matches(['$', '/']);
        if let Some(skill) = self.list.iter().find(|s| s.name.eq_ignore_ascii_case(name)) {
            return Some(skill);
        }
        // A sub-command can also be named through its parent: `impeccable/polish`,
        // `impeccable:polish` or `impeccable polish`, as the parent's own text writes it.
        let at = name.find(['/', ':', ' '])?;
        let (parent, sub) = (&name[..at], name[at + 1..].trim());
        self.list.iter().find(|s| {
            s.name.eq_ignore_ascii_case(sub)
                && s.parent
                    .as_ref()
                    .is_some_and(|p| p.name.eq_ignore_ascii_case(parent))
        })
    }

    fn content(skill: &Skill) -> Option<String> {
        if let Some(text) = skill.builtin {
            return Some(format!(
                "<skill name=\"{}\">\n{}\n</skill>",
                skill.name,
                text.trim()
            ));
        }
        let text = fs::read_to_string(&skill.path).ok()?;
        if let Some(parent) = &skill.parent {
            let parent_text = fs::read_to_string(&parent.path).ok()?;
            let folder = parent.path.parent().unwrap_or(Path::new("."));
            let playbook = skill.path.strip_prefix(folder).unwrap_or(&skill.path);
            return Some(format!(
                "<skill name=\"{}\" folder=\"{}\">\n{}\n\n# {} — the `{}` playbook, loaded with the skill\n\n{}\n</skill>",
                skill.name,
                folder.display(),
                parent_text.trim(),
                playbook.display(),
                skill.name,
                text.trim()
            ));
        }
        let folder = skill.path.parent().unwrap_or(Path::new("."));
        Some(format!(
            "<skill name=\"{}\" folder=\"{}\">\n{}\n</skill>",
            skill.name,
            folder.display(),
            text.trim()
        ))
    }

    /// The `skill` tool: load by `name`, or search with `query`.
    pub fn run(&self, args: &Value) -> Output {
        if let Some(name) = args["name"].as_str().filter(|n| !n.is_empty()) {
            return match self.find(name).and_then(Skills::content) {
                Some(text) => Output::ok(text).brief("loaded"),
                None => {
                    let close: Vec<String> = self
                        .search(name)
                        .into_iter()
                        .map(|s| s.name.clone())
                        .collect();
                    Output::error(format!(
                        "No skill named `{name}`. Closest: {}.",
                        close.join(", ")
                    ))
                }
            };
        }
        let Some(query) = args["query"].as_str().filter(|q| !q.is_empty()) else {
            return Output::error("skill needs `name` or `query`.");
        };
        let found = self.search(query);
        if found.is_empty() {
            return Output::ok(format!("No skill matches “{query}”."));
        }
        let lines: Vec<String> = found
            .iter()
            .map(|s| {
                format!(
                    "- {}: {}",
                    s.name,
                    crate::llm::truncate(&s.description, 300)
                )
            })
            .collect();
        Output::ok(lines.join("\n")).brief(format!("{} matches", found.len()))
    }

    /// The five skills whose name and description share the most words with `query`.
    fn search(&self, query: &str) -> Vec<&Skill> {
        let words: Vec<String> = tokens(query);
        let mut scored: Vec<(usize, &Skill)> = self
            .list
            .iter()
            .map(|skill| {
                let name = tokens(&skill.name);
                let text = tokens(&skill.description);
                let score = words
                    .iter()
                    .map(|w| {
                        3 * name.iter().filter(|n| n.starts_with(w.as_str())).count()
                            + text.iter().filter(|t| t.starts_with(w.as_str())).count()
                    })
                    .sum();
                (score, skill)
            })
            .filter(|(score, _)| *score > 0)
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        scored.into_iter().take(5).map(|(_, s)| s).collect()
    }

    /// The prompt for `/name args`, when `name` is a skill: its block with the request that
    /// follows it, then a block for every further `/skill` word in `args` — a newline or a
    /// space before it separates one skill's request from the next — so one prompt can load
    /// several.
    pub fn invocation(&self, name: &str, args: &str) -> Option<String> {
        let (request, more) = self.calls(args);
        let mut blocks = vec![block(self.find(name)?, &request)?];
        for (skill, request) in more {
            blocks.push(block(skill, &request)?);
        }
        Some(blocks.join("\n\n"))
    }

    /// The `/name` words in `text` that name a skill, each with the words up to the next one as
    /// its request; the words before the first come back as the leading request of the call
    /// `invocation` was asked for.
    fn calls<'s>(&'s self, text: &str) -> (String, Vec<(&'s Skill, String)>) {
        let (mut leading, mut calls, mut rest) = (String::new(), Vec::new(), text);
        while let Some((at, skill)) = self.call_in(rest) {
            let end = rest[at..]
                .find(char::is_whitespace)
                .map_or(rest.len(), |end| at + end);
            let (before, after) = rest.split_at(end);
            match calls.last_mut() {
                Some((_, request)) => *request = before[..at].trim().to_string(),
                None => leading = before[..at].trim().to_string(),
            }
            calls.push((skill, String::new()));
            rest = after;
        }
        match calls.last_mut() {
            Some((_, request)) => *request = rest.trim().to_string(),
            None => leading = rest.trim().to_string(),
        }
        (leading, calls)
    }

    /// The offset of the next `/name` word in `text` that names a skill, and the skill. A word
    /// names a skill only as a whole, so a path like `src/pdf` stays text.
    fn call_in<'s>(&'s self, text: &str) -> Option<(usize, &'s Skill)> {
        let mut at = 0;
        for word in text.split_inclusive(char::is_whitespace) {
            if let Some(skill) = word
                .trim_end()
                .strip_prefix('/')
                .and_then(|name| self.find(name))
            {
                return Some((at, skill));
            }
            at += word.len();
        }
        None
    }
}

/// One call's block: the skill's content, then its request, or a standing instruction when it
/// came without one.
fn block(skill: &Skill, request: &str) -> Option<String> {
    let content = Skills::content(skill)?;
    let request = if request.trim().is_empty() {
        FOLLOW
    } else {
        request.trim()
    };
    Some(format!(
        "Use the {} skill for this.\n\n{content}\n\n{request}",
        skill.name
    ))
}

/// The request `invocation` sends when `/name` comes without one.
const FOLLOW: &str = "Follow the skill.";

/// The `/name request` calls that `invocation` turned into `prompt`, joined by newlines, or
/// `None` for any other prompt. A prompt that compaction cut inside the skill's text has lost
/// its request and gives `/name`.
pub fn typed(prompt: &str) -> Option<String> {
    let mut calls = Vec::new();
    let mut rest = prompt.strip_prefix("Use the ")?;
    loop {
        let (name, tail) = rest.split_once(" skill for this.\n\n<skill name=\"")?;
        let tail = tail.strip_prefix(name)?.strip_prefix('"')?;
        let after = tail
            .split_once("\n</skill>\n\n")
            .map_or("", |(_, after)| after);
        let (request, next) = after.split_once("\n\nUse the ").unwrap_or((after, ""));
        let request = if request.trim() == FOLLOW {
            ""
        } else {
            request
        };
        calls.push(format!("/{name} {request}").trim_end().to_string());
        if next.is_empty() {
            return Some(calls.join("\n"));
        }
        rest = next;
    }
}

fn tokens(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 1)
        .map(String::from)
        .collect()
}

/// Front matter by definition starts a SKILL.md, so discovery reads no more than this many
/// bytes of it instead of every body.
const HEAD: usize = 4096;

/// Reads `name` and `description` from SKILL.md's front matter, which is at the top.
fn parse(path: &Path) -> Option<Skill> {
    let mut head = Vec::with_capacity(HEAD);
    fs::File::open(path)
        .ok()?
        .take(HEAD as u64)
        .read_to_end(&mut head)
        .ok()?;
    parse_text(&String::from_utf8_lossy(&head), path)
}

/// Reads `name` and `description` from a SKILL.md's front matter; the folder's name stands in
/// for a missing `name`.
fn parse_text(text: &str, path: &Path) -> Option<Skill> {
    let front = text.strip_prefix("---")?.split("\n---").next()?;
    let mut name = None;
    let mut description = String::new();
    let mut lines = front.lines().peekable();
    while let Some(line) = lines.next() {
        if let Some(value) = line.strip_prefix("name:") {
            name = Some(unquote(value));
        } else if let Some(value) = line.strip_prefix("description:") {
            let value = value.trim();
            if matches!(value, "|" | ">" | "|-" | ">-" | "") {
                while let Some(next) = lines
                    .peek()
                    .filter(|l| l.starts_with(' ') || l.starts_with('\t'))
                {
                    description.push_str(next.trim());
                    description.push(' ');
                    lines.next();
                }
            } else {
                description = unquote(value);
            }
        }
    }
    let name = name
        .filter(|n| !n.is_empty())
        .or_else(|| path.parent()?.file_name()?.to_str().map(String::from))?;
    Some(Skill {
        name,
        description: description.trim().to_string(),
        path: path.to_path_buf(),
        builtin: None,
        parent: None,
    })
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
        .unwrap_or(value)
        .to_string()
}

pub fn definition() -> Value {
    json!({"type": "function", "function": {
        "name": crate::tools::route::SKILL,
        "description": "Load a skill's instructions by name, or search skills by what they do.",
        "parameters": {"type": "object", "properties": {
            "name": {"type": "string"},
            "query": {"type": "string", "description": "Words describing the task"}
        }}
    }})
}

#[cfg(test)]
mod tests;
