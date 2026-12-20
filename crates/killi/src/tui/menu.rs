//! The slash menu: what `/` offers as you type, at the start of a word anywhere in the prompt. Commands and skills are ranked with pi-tui's
//! fuzzy matcher, as in Kimi Code, then entries whose description mentions what you typed
//! follow; after a command and space it offers its available choices or subcommands. `@` at the start of
//! a word offers the workspace's files the same way.

mod fuzzy;

pub use fuzzy::fuzzy_filter;
use fuzzy::score_tokens;

#[cfg(test)]
mod tests;

/// One row of the menu.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// What a choice inserts: a command name without its slash, an argument, or a path.
    pub value: String,
    pub description: String,
}

/// A command or skill the menu can offer, with the other names it answers to.
#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub aliases: Vec<String>,
    pub description: String,
}

/// What the menu offers for the text before the cursor.
#[derive(Clone, Debug, PartialEq)]
pub struct Suggestions {
    pub items: Vec<Item>,
    /// Byte offset in the text where the replaced part starts.
    pub start: usize,
    pub fill: Fill,
}

/// What choosing an item puts in the prompt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fill {
    /// A command or skill name, as `/name `.
    Command,
    /// A command's argument, in place of the one typed.
    Argument,
    /// A workspace path, as `@path `; a folder ends in `/` with no space, to keep typing in it.
    File,
}

/// Files the `@` menu lists at most; the rest are reached by typing more.
const MAX_FILES_SHOWN: usize = 200;

/// The menu for `before`, the text before the cursor, or None when there is nothing to offer.
/// `arguments` gives a command's choices by its name.
///
/// A `/` that starts a word anywhere in the text offers commands and skills; only the one at
/// the very start can be followed by that command's choices.
pub fn suggest(
    before: &str,
    entries: &[Entry],
    arguments: impl Fn(&str) -> Vec<Item>,
) -> Option<Suggestions> {
    let word = word_start(before);
    if let Some(typed) = before[word..].strip_prefix('/') {
        let items = commands(entries, typed);
        // A complete name is typed: no menu, so Enter sends the prompt (as the `@` menu gives
        // none for the one path it matches) — a skill runs at once, also while the agent works.
        if items.first().is_some_and(|item| item.value == typed) {
            return None;
        }
        return (!items.is_empty()).then_some(Suggestions {
            items,
            start: word,
            fill: Fill::Command,
        });
    }
    let typed = before.strip_prefix('/')?;
    let (space, space_char) = typed.char_indices().find(|(_, c)| c.is_whitespace())?;
    let (name, argument) = (&typed[..space], &typed[space + space_char.len_utf8()..]);
    if argument.contains(char::is_whitespace) {
        return None;
    }
    let mut choices = arguments(name);
    if entries.iter().any(|entry| entry.name == name) {
        choices.extend(subcommands(name).iter().map(|(value, description)| Item {
            value: (*value).to_string(),
            description: (*description).to_string(),
        }));
    }
    let mut items = fuzzy_filter(&choices, argument, |item| &item.value);
    if items.len() == 1 && items[0].value == argument {
        items.clear();
    }
    (!items.is_empty()).then_some(Suggestions {
        items,
        start: 1 + space + space_char.len_utf8(),
        fill: Fill::Argument,
    })
}

fn subcommands(name: &str) -> &'static [(&'static str, &'static str)] {
    match name {
        #[cfg(target_os = "macos")]
        "computer-use" => &[
            ("once", "Allow <bundle-id> for the next task only"),
            ("off", "Stop allowing app control"),
        ],
        "pair" => &[
            ("mentor", "Configure the mentor model"),
            ("executor", "Configure the executor model"),
            ("stop", "Stop the pair"),
            ("resume", "Resume the pair"),
            ("status", "Show pair status"),
        ],
        "swarm" => &[("on", "Enable swarm mode"), ("off", "Disable swarm mode")],
        "goal" => &[("done", "Complete the goal"), ("clear", "Clear the goal")],
        "later" => &[("done", "Cross off an item by number")],
        "memory" => &[
            ("add", "Save a fact for every project"),
            ("forget", "Forget one by number"),
        ],
        _ => &[],
    }
}

/// The file menu for `before`: the `files` of the workspace that fuzzy-match the word at the
/// cursor after its `@`, best first, or None when the word isn't one or nothing matches. A
/// word that already is the one path it matches gets no menu, so Enter sends the prompt.
pub fn files(before: &str, files: &[String]) -> Option<Suggestions> {
    let start = word_start(before);
    let typed = before[start..].strip_prefix('@')?;
    let paths: Vec<&str> = files.iter().map(String::as_str).collect();
    let matched = fuzzy_filter(&paths, typed, |path| path);
    if matched.is_empty() || matched == [typed] {
        return None;
    }
    let items = matched
        .into_iter()
        .take(MAX_FILES_SHOWN)
        .map(|path| Item {
            value: path.to_string(),
            description: String::new(),
        })
        .collect();
    Some(Suggestions {
        items,
        start,
        fill: Fill::File,
    })
}

/// The byte offset where the word the cursor is in begins.
fn word_start(before: &str) -> usize {
    before
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map_or(0, |(i, c)| i + c.len_utf8())
}

/// Entries whose name or alias fuzzy-matches `query`, best first, each shown under the name
/// that matched best; then entries whose description contains it.
fn commands(entries: &[Entry], query: &str) -> Vec<Item> {
    let tokens: Vec<&str> = query
        .split(|c: char| c.is_whitespace() || c == '/')
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return entries
            .iter()
            .map(|e| Item {
                value: e.name.clone(),
                description: e.description.clone(),
            })
            .collect();
    }
    let mut scored: Vec<(f64, Item)> = Vec::new();
    let mut rest = Vec::new();
    for entry in entries {
        let best = std::iter::once(&entry.name)
            .chain(&entry.aliases)
            .filter_map(|name| Some((score_tokens(&tokens, name)?, name)))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        match best {
            Some((score, name)) => scored.push((
                score,
                Item {
                    value: name.clone(),
                    description: entry.description.clone(),
                },
            )),
            None => rest.push(entry),
        }
    }
    scored.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut items: Vec<Item> = scored.into_iter().map(|(_, item)| item).collect();
    let needle = query.trim().to_lowercase();
    if needle.chars().count() >= 2 {
        items.extend(
            rest.into_iter()
                .filter(|e| e.description.to_lowercase().contains(&needle))
                .map(|e| Item {
                    value: e.name.clone(),
                    description: e.description.clone(),
                }),
        );
    }
    items
}
