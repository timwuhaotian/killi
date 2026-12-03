//! The pickers: the lists killi offers and the flows behind them.

use super::*;

mod core;
mod image;
mod lists;
mod menus;
mod provider;
mod search;

pub(super) use core::{ModelPick, Picker, PickerChoice};
pub(super) use image::ImageFlow;
pub(super) use provider::{CustomFlow, ProviderFlow};
pub(super) use search::SearchFlow;

/// A session's row in the resume list: how it began and, once it has moved on, where it
/// was left, so sessions of one folder that began alike (five tabs, one task shape) still
/// read differently.
pub(super) fn session_prompts(first: &str, last: &str) -> String {
    let (first, last) = (one_line(first), one_line(last));
    if first == last {
        return cut(&first, 70).to_string();
    }
    format!("{} → {}", cut(&first, 32), cut(&last, 36))
}

/// The start of `text` that fits `max` columns, so Chinese gets as much of the row as
/// English does; cutting by bytes would leave it a third.
fn cut(text: &str, max: usize) -> &str {
    let mut wide = 0;
    for (at, c) in text.char_indices() {
        wide += unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if wide > max {
            return &text[..at];
        }
    }
    text
}

fn one_line(prompt: &str) -> String {
    prompt.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The /web-search-config list: each service behind `web_search`, what it needs, and a mark
/// on the one in use.
pub(super) fn search_options(
    current: &crate::config::SearchConfig,
) -> Vec<(String, String, PickerChoice)> {
    let in_use = current.provider.as_deref().unwrap_or("brave");
    let option = |name: &str, what: &str| {
        let mark = if name == in_use { " · in use" } else { "" };
        (
            name.to_string(),
            format!("{what}{mark}"),
            PickerChoice::Search(name.to_string()),
        )
    };
    vec![
        option("brave", "an API key, or the public results page"),
        option("tavily", "an API key"),
        option("keenable", "an API key, or its public endpoint"),
        option("searxng", "your own instance: a URL with the json format"),
    ]
}

/// The /image setup list: each service preset behind `/image`, what it calls, and a mark on
/// the one in use.
pub(super) fn image_options(
    current: &crate::config::ImageConfig,
) -> Vec<(String, String, PickerChoice)> {
    let known = |base: &str| {
        !base.is_empty()
            && image::IMAGE_PRESETS
                .iter()
                .any(|(_, known, _)| *known == base)
    };
    image::IMAGE_PRESETS
        .iter()
        .map(|(name, base, model)| {
            let in_use = match current.base_url.as_deref() {
                Some(at) if !base.is_empty() => at == *base,
                Some(at) => !known(at),
                None => false,
            };
            let mark = if in_use { " · in use" } else { "" };
            let what = if base.is_empty() {
                "any OpenAI-compatible endpoint: a base URL and a model".to_string()
            } else {
                format!("{base} · {model}")
            };
            (
                name.to_string(),
                format!("{what}{mark}"),
                PickerChoice::Image(name.to_string()),
            )
        })
        .collect()
}

/// What `/swarm ` offers: its two modes and a few subagent counts, each chosen into the prompt.
pub(super) fn swarm_choices() -> Vec<Item> {
    let default = crate::config::DEFAULT_SWARM_PARALLEL;
    let mut counts = vec![4, 8, 16, 32];
    if !counts.contains(&default) {
        counts.push(default);
        counts.sort_unstable();
    }
    let mut items = vec![
        Item {
            value: "on".into(),
            description: "turn swarm mode on".into(),
        },
        Item {
            value: "off".into(),
            description: "turn swarm mode off".into(),
        },
    ];
    items.extend(counts.into_iter().map(|count| Item {
        value: format!("parallel {count}"),
        description: format!(
            "{count} subagents at once{}",
            if count == default { " (default)" } else { "" }
        ),
    }));
    items
}

/// The counts `/prune` offers to keep, from fewest to most, each removing something.
pub(super) fn prune_choices(others: usize) -> Vec<usize> {
    [5, 10, 20, 50, 100, 200]
        .into_iter()
        .filter(|&keep| keep < others)
        .collect()
}
