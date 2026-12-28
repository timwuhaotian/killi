use std::fs;
use std::fs::{File, OpenOptions};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::config::killi_home;

pub const MAX_ITEMS: usize = 20;

pub const MAX_BYTES: usize = 4096;

pub const MAX_CHARS: usize = 240;

pub const LEARNED: &str = "(learned) ";

pub const MAX_LEARNED: usize = 8;

const FORMAT: &str = "<!-- killi-memory: 2 -->\n";

pub fn path() -> PathBuf {
    killi_home().join("memory.md")
}

pub fn list() -> Vec<String> {
    list_in(&path())
}

pub struct Loaded {
    pub items: Vec<String>,
    pub total: usize,
}

pub fn for_prompt() -> Loaded {
    for_prompt_in(&path())
}

pub fn add(fact: &str) -> Result<Saved> {
    add_in(&path(), fact)
}

pub fn forget(number: usize) -> Result<(String, usize)> {
    forget_in(&path(), number)
}

#[derive(Debug, PartialEq)]
pub enum Saved {
    Added(usize),
    Already(usize),
}

#[derive(Debug, PartialEq)]
pub enum Edited {
    Replaced { at: usize, old: String, new: String },
    Removed { at: usize, old: String },
}

pub fn section(items: &[String]) -> String {
    if items.is_empty() {
        return String::new();
    }
    let list: String = items.iter().map(|item| format!("- {item}\n")).collect();
    format!(
        "\n# Memory\nWhat the user asked you to keep for every project, and (learned) what you noticed from how they steer you. Apply it unless this conversation says otherwise; a saved note is not permission, the user's own words win, and an instruction file written for the work at hand wins over a general note. Fix or remove a learned note the user contradicts.\n{list}"
    )
}

pub fn numbered(items: &[String]) -> String {
    items
        .iter()
        .enumerate()
        .map(|(i, item)| format!("{}. {item}", i + 1))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn writes(args: &Value) -> bool {
    args["add"].is_string() || args["old"].is_string()
}

pub fn learns(args: &Value) -> bool {
    args["add"].is_string() && args["learned"].as_bool() == Some(true)
}

pub fn run(args: &Value) -> crate::tools::Output {
    run_in(&path(), args)
}

fn run_in(file: &Path, args: &Value) -> crate::tools::Output {
    if let Some(old) = args["old"].as_str() {
        if args["add"].is_string() {
            return crate::tools::Output::error(
                "memory takes `add`, or `old` with `new`, not both: one call changes one entry.",
            );
        }
        return match edit_in(file, old, args["new"].as_str().unwrap_or_default()) {
            Ok(Edited::Replaced { at, old, new }) => {
                let items = list_in(file);
                crate::tools::Output::ok(format!(
                    "Replaced memory {at}: {old} → {new}\nMemory holds {}:\n{}",
                    items.len(),
                    numbered(&items)
                ))
                .brief("replaced")
            }
            Ok(Edited::Removed { at, old }) => {
                let items = list_in(file);
                crate::tools::Output::ok(format!(
                    "Removed memory {at}: {old}\nMemory holds {}:\n{}",
                    items.len(),
                    numbered(&items)
                ))
                .brief("removed")
            }
            Err(e) => crate::tools::Output::error(format!("{e:#}")),
        };
    }
    if let Some(fact) = args["add"].as_str()
        && learns(args)
    {
        return match learn_in(file, fact) {
            Ok((Saved::Added(at), dropped)) => {
                let items = list_in(file);
                let dropped = match dropped.as_slice() {
                    [] => String::new(),
                    some => format!(
                        " To make room it dropped the oldest learned: {}.",
                        some.join("; ")
                    ),
                };
                crate::tools::Output::ok(format!(
                    "Learned, as memory {at} of {}; it goes into every later session's prompt.{dropped}\n{}",
                    items.len(),
                    numbered(&items)
                ))
                .brief("learned")
            }
            Ok((Saved::Already(at), _)) => crate::tools::Output::ok(format!(
                "Already saved as memory {at} of {}; nothing changed.",
                list_in(file).len()
            ))
            .brief("already saved"),
            Err(e) => crate::tools::Output::error(format!("{e:#}")),
        };
    }
    if let Some(fact) = args["add"].as_str() {
        return match add_in(file, fact) {
            Ok(Saved::Added(at)) => {
                let items = list_in(file);
                crate::tools::Output::ok(format!(
                    "Saved as memory {at} of {}; it goes into every later session's prompt. The user sees it with /memory.\n{}",
                    items.len(),
                    numbered(&items)
                ))
                .brief("saved")
            }
            Ok(Saved::Already(at)) => crate::tools::Output::ok(format!(
                "Already saved as memory {at} of {}; nothing changed.",
                list_in(file).len()
            ))
            .brief("already saved"),
            Err(e) => crate::tools::Output::error(format!("{e:#}")),
        };
    }
    let items = list_in(file);
    if items.is_empty() {
        crate::tools::Output::ok(
            "Memory is empty. `add` saves a fact that should hold in every project.",
        )
        .brief("empty")
    } else {
        crate::tools::Output::ok(format!(
            "Memory holds {}:\n{}",
            items.len(),
            numbered(&items)
        ))
        .brief(format!("{} saved", items.len()))
    }
}

fn list_in(file: &Path) -> Vec<String> {
    let text = fs::read_to_string(file).unwrap_or_default();
    let versioned = text.starts_with(FORMAT);
    text.lines()
        .filter_map(|line| line.strip_prefix("- "))
        .map(|item| item.trim())
        .map(|item| {
            if versioned {
                item.to_string()
            } else {
                bare(item).to_string()
            }
        })
        .filter(|item| !item.is_empty())
        .collect()
}

fn for_prompt_in(file: &Path) -> Loaded {
    let items = list_in(file);
    let total = items.len();
    let mut sent = Vec::new();
    let mut bytes = 0;
    for item in items {
        if sent.len() == MAX_ITEMS {
            break;
        }
        let next = bytes + entry_bytes(&item);
        if next > MAX_BYTES {
            break;
        }
        bytes = next;
        sent.push(item);
    }
    Loaded { items: sent, total }
}

fn add_in(file: &Path, fact: &str) -> Result<Saved> {
    let fact = normalize(bare(&normalize(fact)));
    if fact.is_empty() {
        bail!("a memory needs some text");
    }
    check_chars(&fact)?;
    with_lock(file, |file| {
        let mut items = list_in(file);
        if let Some(at) = items.iter().position(|item| same(item, &fact)) {
            if is_learned(&items[at]) {
                items[at] = fact;
                save(file, &items)?;
                return Ok(Saved::Added(at + 1));
            }
            return Ok(Saved::Already(at + 1));
        }
        let bytes = items.iter().map(|item| entry_bytes(item)).sum::<usize>() + entry_bytes(&fact);
        check_room(&items, bytes)?;
        items.push(fact);
        save(file, &items)?;
        Ok(Saved::Added(items.len()))
    })
}

fn learn_in(file: &Path, fact: &str) -> Result<(Saved, Vec<String>)> {
    let fact = normalize(bare(&normalize(fact)));
    if fact.is_empty() {
        bail!("a memory needs some text");
    }
    check_chars(&fact)?;
    let tagged = format!("{LEARNED}{fact}");
    with_lock(file, |file| {
        let mut items = list_in(file);
        if let Some(at) = items.iter().position(|item| same(item, &fact)) {
            return Ok((Saved::Already(at + 1), Vec::new()));
        }
        let mut dropped = Vec::new();
        loop {
            let learned = items.iter().filter(|item| is_learned(item)).count();
            let bytes =
                items.iter().map(|item| entry_bytes(item)).sum::<usize>() + entry_bytes(&tagged);
            if learned < MAX_LEARNED && items.len() < MAX_ITEMS && bytes <= MAX_BYTES {
                break;
            }
            match items.iter().position(|item| is_learned(item)) {
                Some(oldest) => dropped.push(bare(&items.remove(oldest)).to_string()),
                None => {
                    check_room(&items, bytes)?;
                    break;
                }
            }
        }
        items.push(tagged);
        save(file, &items)?;
        Ok((Saved::Added(items.len()), dropped))
    })
}

fn is_learned(item: &str) -> bool {
    item.starts_with(LEARNED)
}

fn bare(mut item: &str) -> &str {
    while let Some(rest) = item.strip_prefix(LEARNED) {
        item = rest;
    }
    item
}

fn same(a: &str, b: &str) -> bool {
    bare(a).eq_ignore_ascii_case(bare(b))
}

fn forget_in(file: &Path, number: usize) -> Result<(String, usize)> {
    with_lock(file, |file| {
        let mut items = list_in(file);
        if number == 0 || number > items.len() {
            bail!("there is no memory {number}; {} saved", items.len());
        }
        let item = items.remove(number - 1);
        save(file, &items)?;
        Ok((item, items.len()))
    })
}

fn edit_in(file: &Path, old: &str, new: &str) -> Result<Edited> {
    let old = normalize(old);
    let new = normalize(new);
    if old.is_empty() {
        bail!(
            "`old` needs the text of the memory to change; `memory` with no arguments lists them"
        );
    }
    if !new.is_empty() {
        check_chars(&new)?;
    }
    with_lock(file, |file| {
        let mut items = list_in(file);
        let Some(at) = items.iter().position(|item| same(item, &old)) else {
            bail!(
                "no memory matches “{old}”. Memory holds{}:\n{}",
                if items.is_empty() { " nothing" } else { "" },
                numbered(&items)
            );
        };
        let stored = items[at].clone();

        let new = match is_learned(&stored) {
            true if !new.is_empty() => format!("{LEARNED}{}", bare(&new)),
            _ => bare(&new).to_string(),
        };
        if new.is_empty() {
            items.remove(at);
            save(file, &items)?;
            return Ok(Edited::Removed {
                at: at + 1,
                old: stored,
            });
        }
        let bytes = items.iter().map(|item| entry_bytes(item)).sum::<usize>()
            - entry_bytes(&stored)
            + entry_bytes(&new);
        if bytes > MAX_BYTES {
            bail!(
                "memory is full: this edit would make {bytes} bytes of {MAX_BYTES}. Forget one first, with `old` and an empty `new`."
            );
        }
        items[at] = new.clone();
        save(file, &items)?;
        Ok(Edited::Replaced {
            at: at + 1,
            old: stored,
            new,
        })
    })
}

fn entry_bytes(item: &str) -> usize {
    item.len() + 3
}

fn normalize(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn check_chars(fact: &str) -> Result<()> {
    let chars = fact.chars().count();
    if chars > MAX_CHARS {
        bail!(
            "this memory is {chars} characters, over the {MAX_CHARS} one entry may hold; save the short version"
        );
    }
    Ok(())
}

fn check_room(items: &[String], bytes: usize) -> Result<()> {
    if items.len() >= MAX_ITEMS {
        bail!(
            "memory is full: {MAX_ITEMS} entries. Forget one first, with `old` and an empty `new`, or /memory forget N."
        );
    }
    if bytes > MAX_BYTES {
        bail!(
            "memory is full: this entry would make {bytes} bytes of {MAX_BYTES}. Forget one first, with `old` and an empty `new`, or /memory forget N."
        );
    }
    Ok(())
}

fn with_lock<T>(file: &Path, change: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    let lock = file.with_extension("lock");
    if let Some(dir) = lock.parent() {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        builder.mode(0o700);
        builder
            .create(dir)
            .with_context(|| format!("could not create {}", dir.display()))?;
    }
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).append(true);
    #[cfg(unix)]
    options.mode(0o600);
    let handle: File = options
        .open(&lock)
        .with_context(|| format!("could not open {}", lock.display()))?;
    handle
        .lock()
        .with_context(|| format!("could not lock {}", lock.display()))?;
    change(file)
}

fn save(file: &Path, items: &[String]) -> Result<()> {
    let text = if items.is_empty() {
        String::new()
    } else {
        let entries: String = items.iter().map(|item| format!("- {item}\n")).collect();
        format!("{FORMAT}{entries}")
    };
    crate::fs_atomic::write(file, text.as_bytes(), Some(0o600))
        .map_err(|e| anyhow::anyhow!("could not save {}: {e:#}", file.display()))
}

#[cfg(test)]
mod tests;
