use super::*;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::agent::Stats;

pub struct SwarmProgress {
    pub items: Vec<String>,
    pub logs: Vec<String>,
    pub results: Vec<Option<(String, bool)>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BgRecord {
    pub label: String,

    pub items: Vec<String>,
    pub logs: Vec<String>,
    pub sent: Vec<String>,
}

pub struct Loaded {
    pub messages: Vec<Value>,

    pub tools: HashMap<String, ToolEnd>,

    pub swarms: HashMap<String, SwarmProgress>,

    pub agents: HashMap<String, (String, bool)>,

    pub context: u64,

    pub floor: u64,

    pub version: Option<String>,

    pub choice: Choice,
    pub worker_override: bool,

    pub goal: Option<crate::goal::Goal>,

    pub todos: Option<Value>,

    pub recap: Option<String>,

    pub background: std::collections::BTreeMap<u32, BgRecord>,

    pub last_task: u32,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

#[allow(dead_code)]
pub struct LoadReport {
    pub loaded: Loaded,
    pub stats: Stats,

    pub skipped: usize,

    pub repaired: usize,
}

pub fn load_reported(path: &Path) -> Result<LoadReport> {
    let bytes = fs::read(path).with_context(|| format!("could not read {}", path.display()))?;
    load_bytes(path, &bytes)
}

pub(super) fn load_bytes(path: &Path, bytes: &[u8]) -> Result<LoadReport> {
    let mut skipped = 0;
    let mut stats = Stats::default();
    let mut loaded = Loaded {
        messages: Vec::new(),
        tools: HashMap::new(),
        swarms: HashMap::new(),
        agents: HashMap::new(),
        context: 0,
        floor: 0,
        version: None,
        choice: Choice::default(),
        worker_override: false,
        goal: None,
        todos: None,
        recap: None,
        background: Default::default(),
        last_task: 0,
    };
    for chunk in bytes.split(|b| *b == b'\n') {
        if chunk.is_empty() {
            continue;
        }
        let Ok(line) = std::str::from_utf8(chunk) else {
            skipped += 1;
            continue;
        };
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            skipped += 1;
            continue;
        };
        match entry["type"].as_str() {
            Some("session" | "model") => {
                loaded.choice = Choice {
                    model: entry["model"].as_str().map(String::from),
                    effort: entry["effort"].as_str().map(String::from),
                };
                if entry["type"] == "session" {
                    loaded.version = entry["version"].as_str().map(String::from);
                    loaded.worker_override = entry["worker_override"] == true;
                }
            }
            Some("goal") => {
                loaded.goal = crate::goal::Goal::from_log(&entry);
            }
            Some("recap") => {
                loaded.recap = entry["text"].as_str().map(String::from);
            }
            Some("message") => {
                if let Some(ids) = entry["bg_delivered"].as_array() {
                    for id in ids.iter().filter_map(Value::as_u64) {
                        if let Ok(id) = u32::try_from(id) {
                            loaded.background.remove(&id);
                        }
                    }
                }
                if let (Some(id), Some(tool)) =
                    (entry["message"]["tool_call_id"].as_str(), entry.get("tool"))
                {
                    stats.tool_calls += 1;
                    let end = ToolEnd {
                        is_error: tool["is_error"].as_bool().unwrap_or(false),
                        brief: tool["brief"].as_str().unwrap_or_default().to_string(),
                    };
                    loaded.tools.insert(id.to_string(), end);
                }
                if entry["message"]["role"] == "tool"
                    && let Some(text) = entry["message"]["content"].as_str()
                {
                    loaded.last_task = loaded.last_task.max(named_task(text));
                }
                loaded.messages.push(entry["message"].clone());
            }
            Some("usage" | "advisor") => {
                let tokens = |key: &str| entry[key].as_u64().unwrap_or(0);
                let prompt = tokens("prompt");
                if entry["type"] == "usage" {
                    loaded.context = prompt;
                    stats.requests += 1;
                }
                let usage = &mut stats.usage;
                usage.prompt = usage.prompt.saturating_add(prompt);
                usage.cached = usage.cached.saturating_add(tokens("cached"));
                usage.completion = usage.completion.saturating_add(tokens("completion"));
                usage.reasoning = usage.reasoning.saturating_add(tokens("reasoning"));
            }
            Some("bg_start") => {
                let strings = |key: &str| {
                    entry[key]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect::<Vec<_>>()
                };
                if let Some(id) = entry["id"].as_u64() {
                    loaded.last_task = loaded.last_task.max(id as u32);
                    loaded.background.insert(
                        id as u32,
                        BgRecord {
                            label: entry["label"].as_str().unwrap_or_default().to_string(),
                            items: strings("items"),
                            logs: strings("logs"),
                            sent: strings("sent"),
                        },
                    );
                }
            }
            Some("bg_end") => {
                if let Some(id) = entry["id"].as_u64() {
                    loaded.background.remove(&(id as u32));
                }
            }
            Some("swarm") => {
                let strings = |key: &str| {
                    entry[key]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect::<Vec<_>>()
                };
                if let Some(id) = entry["id"].as_str() {
                    let items = strings("items");
                    loaded.swarms.insert(
                        id.to_string(),
                        SwarmProgress {
                            results: vec![None; items.len()],
                            items,
                            logs: strings("logs"),
                        },
                    );
                }
            }
            Some("swarm_result") => {
                if let (Some(id), Some(index)) = (entry["id"].as_str(), entry["index"].as_u64())
                    && let Some(swarm) = loaded.swarms.get_mut(id)
                    && let Some(slot) = swarm.results.get_mut(index as usize)
                {
                    *slot = Some((
                        entry["text"].as_str().unwrap_or_default().to_string(),
                        entry["is_error"].as_bool().unwrap_or(false),
                    ));
                }
            }
            Some("agent_result") => {
                if let (Some(id), Some(text), Some(is_error)) = (
                    entry["id"].as_str(),
                    entry["text"].as_str(),
                    entry["is_error"].as_bool(),
                ) {
                    loaded
                        .agents
                        .insert(id.to_string(), (text.to_string(), is_error));
                }
            }
            Some("compaction") => {
                loaded.messages = entry["messages"].as_array().cloned().unwrap_or_default();
                let calls: HashSet<&str> = loaded
                    .messages
                    .iter()
                    .filter(|m| m["role"] == "assistant")
                    .flat_map(|m| m["tool_calls"].as_array().into_iter().flatten())
                    .filter_map(|call| call["id"].as_str())
                    .collect();
                loaded.agents.retain(|id, _| calls.contains(id.as_str()));
                loaded.context = 0;

                if let Some(floor) = entry["floor"].as_u64() {
                    loaded.floor = floor;
                }

                if let Some(todos) = entry.get("todos") {
                    loaded.todos = Some(todos.clone());
                }
            }
            _ => {}
        }
    }
    let answered: HashSet<&str> = loaded
        .messages
        .iter()
        .filter(|m| m["role"] == "tool")
        .filter_map(|m| m["tool_call_id"].as_str())
        .collect();
    let called: HashSet<&str> = loaded
        .messages
        .iter()
        .filter(|m| m["role"] == "assistant")
        .flat_map(|m| m["tool_calls"].as_array().into_iter().flatten())
        .filter_map(|call| call["id"].as_str())
        .collect();
    loaded.swarms.retain(|id, swarm| {
        !swarm.items.is_empty() && called.contains(id.as_str()) && !answered.contains(id.as_str())
    });
    loaded
        .agents
        .retain(|id, _| called.contains(id.as_str()) && !answered.contains(id.as_str()));
    let repaired = repair_dangling_calls(&mut loaded.messages);
    if loaded
        .messages
        .first()
        .is_none_or(|m| m["role"] != "system")
    {
        bail!(
            "{} has no system prompt; it isn't a killi session",
            path.display()
        );
    }
    Ok(LoadReport {
        loaded,
        stats,
        skipped,
        repaired,
    })
}

const DANGLING_TOOL_RESULT: &str =
    "(no result: the session stopped before this tool call returned)";

fn repair_dangling_calls(messages: &mut Vec<Value>) -> usize {
    let mut answered: HashSet<&str> = messages
        .iter()
        .filter(|m| m["role"] == "tool")
        .filter_map(|m| m["tool_call_id"].as_str())
        .collect();
    let mut pending: Vec<(usize, Vec<Value>)> = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        if message["role"] != "assistant"
            || messages[index + 1..].iter().all(|m| m["role"] == "tool")
        {
            continue;
        }
        let mut placeholders = Vec::new();
        for call in message["tool_calls"].as_array().into_iter().flatten() {
            if let Some(id) = call["id"].as_str()
                && !answered.contains(id)
            {
                answered.insert(id);
                placeholders.push(
                    json!({"role": "tool", "tool_call_id": id, "content": DANGLING_TOOL_RESULT}),
                );
            }
        }
        if !placeholders.is_empty() {
            pending.push((index, placeholders));
        }
    }
    let mut repaired = 0;
    for (index, placeholders) in pending.into_iter().rev() {
        repaired += placeholders.len();
        messages.splice(index + 1..index + 1, placeholders);
    }
    repaired
}

fn named_task(text: &str) -> u32 {
    let mut last = 0;
    for phrase in ["background task ", "as task "] {
        for (at, _) in text.match_indices(phrase) {
            let digits: String = text[at + phrase.len()..]
                .chars()
                .take_while(char::is_ascii_digit)
                .take(6)
                .collect();
            if let Ok(id) = digits.parse::<u32>() {
                last = last.max(id);
            }
        }
    }
    last
}
