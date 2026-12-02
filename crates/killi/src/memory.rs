//! The user's memory: facts and preferences that hold in every project, in
//! `~/.killi/memory.md`. One entry per line; the whole list is sent in every session's system
//! prompt, so it stays small, and an add or edit past a limit is refused until something is
//! forgotten.

use std::fs;
use std::fs::{File, OpenOptions};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::config::killi_home;

/// The most entries a memory holds: every session sends it with its first request.
pub const MAX_ITEMS: usize = 20;
/// The most bytes a memory holds, for the same reason.
pub const MAX_BYTES: usize = 4096;
/// The longest one entry may be, so a memory stays a fact rather than a document. A Chinese
/// fact of a few dozen characters fits comfortably.
pub const MAX_CHARS: usize = 240;
/// The mark on an entry the model saved on its own, from how the user corrected or steered
/// it: the user tells it from what they asked to keep, and the oldest gives way first.
pub const LEARNED: &str = "(learned) ";
/// The most learned entries a memory keeps; a new one past it drops the oldest, so what the
/// model notices never crowds out what the user asked to keep.
pub const MAX_LEARNED: usize = 8;
/// Files with this header may contain learned entries. In older files the mark is user text,
/// so reading strips it rather than making those entries eligible for eviction.
const FORMAT: &str = "<!-- killi-memory: 2 -->\n";

/// Where the memory lives: one file for the user, shared by every project.
pub fn path() -> PathBuf {
    killi_home().join("memory.md")
}

/// The saved entries, oldest first.
pub fn list() -> Vec<String> {
    list_in(&path())
}

/// What a session's prompt carries: the entries that fit the limits, and how many the file
/// holds, so a longer hand-edited file can be reported instead of sent whole.
pub struct Loaded {
    pub items: Vec<String>,
    pub total: usize,
}

pub fn for_prompt() -> Loaded {
    for_prompt_in(&path())
}

/// Saves `fact` with its whitespace made one space per run.
pub fn add(fact: &str) -> Result<Saved> {
    add_in(&path(), fact)
}

/// Removes entry `number` (counted from 1) and gives its text back with what is left.
pub fn forget(number: usize) -> Result<(String, usize)> {
    forget_in(&path(), number)
}

/// Where an added fact sits, or that the same fact was already saved.
#[derive(Debug, PartialEq)]
pub enum Saved {
    Added(usize),
    Already(usize),
}

/// What an edit did, and the text it touched, so the result can show the change.
#[derive(Debug, PartialEq)]
pub enum Edited {
    Replaced { at: usize, old: String, new: String },
    Removed { at: usize, old: String },
}

/// The system prompt's memory section, empty when nothing is saved.
pub fn section(items: &[String]) -> String {
    if items.is_empty() {
        return String::new();
    }
    let list: String = items.iter().map(|item| format!("- {item}\n")).collect();
    format!(
        "\n# Memory\nWhat the user asked you to keep for every project, and (learned) what you noticed from how they steer you. Apply it unless this conversation says otherwise; a saved note is not permission, the user's own words win, and an instruction file written for the work at hand wins over a general note. Fix or remove a learned note the user contradicts.\n{list}"
    )
}

/// The entries numbered as `/memory forget N` and the `memory` tool count them, from 1.
pub fn numbered(items: &[String]) -> String {
    items
        .iter()
        .enumerate()
        .map(|(i, item)| format!("{}. {item}", i + 1))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether a call changes the memory rather than reading it; plan mode and subagents use it.
pub fn writes(args: &Value) -> bool {
    args["add"].is_string() || args["old"].is_string()
}

/// Whether a call saves a note the model noticed on its own rather than one the user asked for.
pub fn learns(args: &Value) -> bool {
    args["add"].is_string() && args["learned"].as_bool() == Some(true)
}

/// The `memory` tool: `add` saves, `old`/`new` replaces or removes, neither lists.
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
            // The user asking to keep what the model learned makes it theirs.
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

/// Saves `fact` as learned: marked, and kept to `MAX_LEARNED` by dropping the oldest learned
/// entries first. The user's own entries are never dropped for it; when they fill the memory
/// the save fails as a plain one would. Gives back the older learned entries it dropped.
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

/// Whether the model saved this entry on its own.
fn is_learned(item: &str) -> bool {
    item.starts_with(LEARNED)
}

/// An entry's text without the learned mark.
fn bare(mut item: &str) -> &str {
    while let Some(rest) = item.strip_prefix(LEARNED) {
        item = rest;
    }
    item
}

/// Whether two entries say the same thing, learned or not.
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
        // A learned note the model rewords stays learned; the user's own stays theirs.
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

/// One entry's bytes in the file: `- `, its text and the newline.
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

/// Runs `change` with the memory's lock held, so two sessions changing it don't lose each
/// other's entry: the lock file never moves, while the memory file is replaced on every save.
fn with_lock<T>(file: &Path, change: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    let lock = file.with_extension("lock");
    if let Some(dir) = lock.parent() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .with_context(|| format!("could not create {}", dir.display()))?;
    }
    let handle: File = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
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
