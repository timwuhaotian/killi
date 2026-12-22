mod advisor;
mod ask;
mod background;
mod budget;
mod compact;
#[cfg(target_os = "macos")]
mod computer;
mod dispatch;
mod ending;
mod held;
mod history;
mod lifecycle;
mod near;
mod orchestrator;
mod pair;
mod peer_guard;
mod request;
mod restore;
mod step_limit;
mod subagent;
mod task;
mod todos;
mod turn;
mod types;

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use futures_util::{StreamExt, future::join_all, stream::FuturesUnordered};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::config::Thinking;
use crate::hooks::{HooksConfig, tool_payload};
use crate::llm::{
    Client, Delta, ErrorKind, IMAGE_OMITTED, IMAGE_TOKEN_RESERVE, ProviderError, Reply, ToolCall,
    Usage, truncate,
};
use crate::session::Session;
use crate::skills::Skills;
use crate::verbosity::{self, Verbosity};
use crate::{goal, live, plan, swarm, tools};

pub use background::{BgFuture, BgState, BgTask, MAX_BACKGROUND};
pub use budget::BudgetLimits;
pub use pair::{DONE_MARK, MAX_ROUNDS, Outcome, Pair, PairConfig, PairControls, Role, RoleCounts};
pub use types::{
    Aside, Controls, Event, Image, Question, Settings, Sink, Slot, Stats, Steered, Stop, Todo,
};

pub(crate) use subagent::subagent_prompt;
pub(crate) use task::task_agent;

use background::Background;
use compact::CompactMode;
pub(crate) use dispatch::neutralize_reminder_tags;
use dispatch::{invalid_arguments, parse_args};
use ending::{
    ANNOUNCED_AGAIN, CUT_THINKING, MAX_UNFINISHED, UNSTARTED, answer, bookkeeping,
    ends_with_question, interrupted_note, thought_only, unfinished,
};
#[cfg(test)]
use near::near_key;
use near::{NEAR_BASH_WARN_AT, NEAR_REPEAT_WARN_AT, NearRepeats};
use request::{is_media, is_overflow, provider_limit, reasoning_evidence};
use todos::{STALE_TASKS_AFTER, open_tasks_note, stale_tasks_note, tasks_note};
use types::{
    PartialSwarm, PendingPrompt, Repeat, last_model_state, last_plan_state, model_note, unanswered,
};

#[cfg(test)]
use ask::question_args;
#[cfg(test)]
use compact::{
    COMPACT_INSTRUCTION, DEFAULT_COMPACT_AT, DEFAULT_OUTPUT_RESERVE, REDUCED_RESULT_CHARS,
    REDUCED_TEXT_CHARS, cut_at, estimate_tokens, kept_prompt, reduced, tail_start,
};
#[cfg(test)]
use dispatch::{
    REPEAT_BLOCK_AFTER, REPEAT_STOP, REPEAT_WARNINGS, SKIPPED_FOR_MESSAGE, dispatch_tool,
    hash_call, image_parts, parallel_read, repeat_key,
};
#[cfg(test)]
use ending::{ends_with_colon, ends_with_intent};
#[cfg(test)]
use request::{all_output_counted_as_reasoning, hides_reasoning};
#[cfg(test)]
use subagent::{MAX_SWARM_AGENTS_PER_TURN, reserve_swarm};
#[cfg(test)]
use types::{
    BTW_NOTE, COMPLETE_MAX, COMPLETE_NOTE, RECAP_CHARS, RECAP_MAX, RECAP_NOTE, SUGGEST_MAX,
    SUGGEST_NOTE, fit_completion, fit_recap, fit_suggestion, side_request,
};

const MAX_RESULT_BYTES: usize = tools::MAX_BYTES + 8_192;

static CRASH_LOG: Mutex<Option<PathBuf>> = Mutex::new(None);

pub(crate) fn crash_log() -> Option<PathBuf> {
    CRASH_LOG.lock().ok()?.clone()
}

pub struct Agent {
    client: Rc<Client>,

    backup: Option<Rc<Client>>,

    advisor: Option<Rc<Client>>,
    tools: Rc<Vec<Value>>,
    messages: Rc<Vec<Value>>,
    ctx: Rc<tools::Context>,
    pub session: Session,

    cache_key: String,
    pub stats: Stats,
    pub controls: Controls,
    settings: Rc<Settings>,
    budget: Option<budget::Budget>,

    swarm_parallel: Cell<usize>,

    swarm_cap: Cell<usize>,
    sink: Sink,
    ids: HashSet<String>,

    repeats: HashMap<u64, Repeat>,

    near_repeats: NearRepeats,

    deferred_messages: Vec<(Value, Option<Value>)>,

    accounted_messages: usize,

    compact_floor: u64,

    swarm_used: usize,

    learned_this_turn: bool,

    partial_swarm: Option<PartialSwarm>,
    partial_agents: HashMap<String, (String, bool)>,

    reasoning_noted: bool,
    todos: Vec<Todo>,

    calls_since_todo: usize,
    plan_announced: bool,
    swarm_announced: bool,

    concise_announced: bool,

    orchestrate_announced: bool,

    goal_announced: Option<crate::goal::Goal>,

    model_announced: Option<String>,

    peers_announced: Vec<u32>,
    interrupted: bool,

    failed_on: Option<String>,

    next_notes: Vec<String>,

    pending_prompt: Option<PendingPrompt>,

    hook_notified: RefCell<HashSet<String>>,

    awake: crate::awake::Awake,
    depth: u8,

    route: background::Route,

    cut_off: Rc<RefCell<Stats>>,

    paused: std::collections::BTreeMap<u32, crate::session::BgRecord>,
    children: usize,

    pair: Option<Pair>,

    pair_exec: bool,

    current_reply: usize,
    session_started: bool,

    date: String,

    snapshot_wait: Option<oneshot::Receiver<()>>,
    #[cfg(target_os = "macos")]
    computer_window: tools::computer::Window,
    #[cfg(target_os = "macos")]
    computer: computer::ComputerUse,
    instructions: crate::prompt::Instructions,
}

fn millis(took: Duration) -> u64 {
    took.as_millis().try_into().unwrap_or(u64::MAX)
}

#[cfg(test)]
pub(crate) mod tests;
