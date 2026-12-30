mod fuzzy;

pub use fuzzy::fuzzy_filter;
use fuzzy::score_tokens;

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub value: String,
    pub description: String,
}

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub aliases: Vec<String>,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Suggestions {
    pub items: Vec<Item>,

    pub start: usize,
    pub fill: Fill,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fill {
    Command,

    Argument,

    File,
}

const MAX_FILES_SHOWN: usize = 200;

pub fn suggest(
    before: &str,
    entries: &[Entry],
    arguments: impl Fn(&str) -> Vec<Item>,
) -> Option<Suggestions> {
    let word = word_start(before);
    if let Some(typed) = before[word..].strip_prefix('/') {
        let items = commands(entries, typed);

        if items.first().is_some_and(|item| item.value == typed) {
            return None;
        }
        return (!items.is_empty()).then_some(Suggestions {
            items,
            start: word,
            fill: Fill::Command,
        });
    }
    let (name, args) = before.strip_prefix('/')?.split_once(char::is_whitespace)?;
    let argument = &before[word..];
    let prefix = args.strip_suffix(argument)?;
    let mut choices = if prefix.is_empty() {
        arguments(name)
    } else {
        Vec::new()
    };
    if entries.iter().any(|entry| entry.name == name) {
        for &(value, description) in subcommands(name) {
            let Some(value) = value.strip_prefix(prefix) else {
                continue;
            };
            if value == argument {
                return None;
            }
            choices.push(Item {
                value: value.into(),
                description: description.into(),
            });
        }
    }
    let mut items = fuzzy_filter(&choices, argument, |item| &item.value);
    if items.len() == 1 && items[0].value == argument {
        items.clear();
    }
    (!items.is_empty()).then_some(Suggestions {
        items,
        start: word,
        fill: Fill::Argument,
    })
}

fn subcommands(name: &str) -> &'static [(&'static str, &'static str)] {
    match name {
        #[cfg(target_os = "macos")]
        "skydive" => &[
            ("text", "Open for typing without the microphone"),
            ("audio", "Open for dictation, e.g. audio en-US"),
            ("default text", "Make typing the default"),
            ("default audio", "Make dictation the default"),
            ("en-US", "Listen in English"),
            ("zh-CN", "Listen in Mandarin Chinese"),
        ],
        "swarm" => &[
            ("on", "Enable swarm mode"),
            ("off", "Disable swarm mode"),
            ("resume", "Resume unfinished swarm items"),
        ],
        "goal" => &[
            ("edit", "Replace the goal text"),
            (
                "deadline",
                "Set a duration such as 30m, 2h or 1d; off removes it",
            ),
            ("off", "Clear the goal"),
            ("pause", "Rest without goal checks or automatic wakes"),
            ("resume", "Continue a resting or blocked goal"),
            ("done", "Complete the goal without clearing it"),
            ("clear", "Clear the goal"),
        ],
        "later" => &[("done", "Cross off an item by number")],
        "memory" => &[
            ("add", "Save a fact for every project"),
            ("forget", "Forget one by number"),
        ],
        _ => &[],
    }
}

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

fn word_start(before: &str) -> usize {
    before
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_whitespace())
        .map_or(0, |(i, c)| i + c.len_utf8())
}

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
