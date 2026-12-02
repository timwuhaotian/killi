//! The pickers: the lists killi offers and the flows behind them.

use super::*;

mod core;
mod lists;
mod menus;
mod provider;
mod search;

pub(super) use core::{ModelPick, Picker, PickerChoice};
pub(super) use provider::{CustomFlow, ProviderFlow};
pub(super) use search::SearchFlow;

/// The note beside a session in the /resume list: whether another killi has it open, the
/// prompt count, and the newest prompt, so sessions that began alike (or in another tab of
/// the same folder) are told apart by where they left off.
pub(super) fn session_note(state: Option<String>, prompts: usize, last: &str) -> String {
    let counts = format!("{prompts} prompt{}", if prompts == 1 { "" } else { "s" });
    let mut parts: Vec<String> = state.into_iter().chain([counts]).collect();
    if prompts > 1 && !last.is_empty() {
        parts.push(format!("last: {}", crate::llm::truncate(last, 60)));
    }
    parts.join(" · ")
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
