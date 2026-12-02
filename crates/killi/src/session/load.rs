//! What a log holds, replayed from its records, and the repair a resume makes to a history
//! the log left open.

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::json;

/// An `agent_swarm` call's persisted progress: its item labels, each subagent's log file
/// in the session folder, and each finished member's `(text, is_error)` at its index.
pub struct SwarmProgress {
    pub items: Vec<String>,
    pub logs: Vec<String>,
    pub results: Vec<Option<(String, bool)>>,
}

/// Background subagent work the log left open: started, never reported or stopped. Its
/// subagents' logs are in the session folder; `sent` is what each was first sent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BgRecord {
    pub label: String,
    /// A swarm's items; empty for an `agent` call.
    pub items: Vec<String>,
    pub logs: Vec<String>,
    pub sent: Vec<String>,
}

/// What a log holds, replayed.
pub struct Loaded {
    pub messages: Vec<Value>,
    /// How each tool call ended, by call id, for logs that kept it.
    pub tools: HashMap<String, ToolEnd>,
    /// In-flight swarms when the log stopped, by call id: unanswered calls still in the
    /// conversation. Answered ones, calls a compaction left behind, and empty starts are
    /// dropped, so a resume never grafts stale reports onto another call.
    pub swarms: HashMap<String, SwarmProgress>,
    /// Finished ordinary agents whose tool calls remain unanswered.
    pub agents: HashMap<String, (String, bool)>,
    /// Input tokens of the last request: how full the context was when the log stopped.
    pub context: u64,
    /// Estimated size of the history right after the log's last compaction, the floor the
    /// session compacted to, so a resumed history that can't shrink further doesn't compact
    /// again for growth the log then measured. 0 for logs without a recorded floor.
    pub floor: u64,
    /// The killi version that started the session, from its `session` entry; None for logs
    /// that carry none, which resume without a notice.
    pub version: Option<String>,
    /// The model and effort the session last ran on.
    pub choice: Choice,
    /// The session goal `/goal` last set, if any.
    pub goal: Option<String>,
    /// The task list as the last compaction recorded it, as `todo_write` takes it: the calls
    /// that set it left the messages with that compaction. None for a log that kept none.
    pub todos: Option<Value>,
    /// The last recap shown, if any: a side request like `/btw`, never in the messages.
    pub recap: Option<String>,
    /// Background work still open when the log stopped, by task id. Kept across
    /// compactions: it belongs to no message.
    pub background: std::collections::BTreeMap<u32, BgRecord>,
    /// The highest task id the log ever handed out, bash or background, so a resume numbers
    /// past it and an id the history already names is never given to new work.
    pub last_task: u32,
}

/// A model alias and thinking effort, as `Thinking::label` names it. The effort is what a
/// session log last recorded; `last-model.json` writes only the model.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Choice {
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

/// What `load_reported` found besides the conversation.
#[allow(dead_code)]
pub struct LoadReport {
    pub loaded: Loaded,
    /// Non-empty log lines skipped: undecodable UTF-8 or torn JSON.
    pub skipped: usize,
    /// Placeholder tool results inserted for mid-history calls the log never answered.
    pub repaired: usize,
}

/// `load`, also reporting how many lines were skipped and how many dangling tool calls were
/// repaired. Callers that keep showing `Loaded` are unaffected.
pub fn load_reported(path: &Path) -> Result<LoadReport> {
    // Decoded per line, so one bad-UTF-8 line is skipped instead of losing the whole log.
    // Splitting bytes on `\n` is safe: it never appears inside a multibyte UTF-8 sequence.
    let bytes = fs::read(path).with_context(|| format!("could not read {}", path.display()))?;
    load_bytes(path, &bytes)
}

pub(super) fn load_bytes(path: &Path, bytes: &[u8]) -> Result<LoadReport> {
    let mut skipped = 0;
    let mut loaded = Loaded {
        messages: Vec::new(),
        tools: HashMap::new(),
        swarms: HashMap::new(),
        agents: HashMap::new(),
        context: 0,
        floor: 0,
        version: None,
        choice: Choice::default(),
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
                }
            }
            Some("goal") => {
                loaded.goal = entry["goal"].as_str().map(String::from);
            }
            Some("recap") => {
                loaded.recap = entry["text"].as_str().map(String::from);
            }
            Some("message") => {
                if let (Some(id), Some(tool)) =
                    (entry["message"]["tool_call_id"].as_str(), entry.get("tool"))
                {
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
            Some("usage") => loaded.context = entry["prompt"].as_u64().unwrap_or(0),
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
                // Only a real compaction carries a floor; the other rewrites leave it, as
                // they leave the one in the session.
                if let Some(floor) = entry["floor"].as_u64() {
                    loaded.floor = floor;
                }
                // Only a real compaction carries the list; the other rewrites keep the calls.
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
        skipped,
        repaired,
    })
}

/// A placeholder tool result, so a resumed session sends a history the provider accepts.
const DANGLING_TOOL_RESULT: &str =
    "(no result: the session stopped before this tool call returned)";

/// Gives every mid-history assistant tool call the log never answered a placeholder result
/// right after its calls, and returns how many were inserted. Calls at the end, including a
/// batch with some results already recorded, are left for recovery. This is a load-time repair;
/// a resume that wants it kept in
/// the log records the repaired messages as a compaction-kind entry, the way the media
/// recovery in `agent.rs` records its rewrite.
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

/// The highest task id a tool result names in killi's own words for one ("Started background
/// task 3", "Running in the background as task 4", "moved to background task 5"), or 0.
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
