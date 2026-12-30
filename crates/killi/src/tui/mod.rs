mod advisor;
mod app;
mod background;
pub(crate) mod banner;
mod commands;
mod draw;
mod editor;
mod entry;
mod events;
mod format;
mod goal;
mod history;
mod input;
mod layout;
mod mention;
mod menu;
mod notify;
mod palette;
mod paste;
mod peers;
mod picker;
mod rows;
mod run;
mod schedule;
mod select;
mod shell;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod skydive;
mod start;
mod state;
mod suggest;
mod swarm;
mod tasks;
pub(crate) mod text;
mod theme;
mod turn;
mod undo;
mod update;

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::io::{Stdout, Write, stdout};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
#[cfg(unix)]
use std::sync::atomic::AtomicI32;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::cursor::{Hide, MoveDown, MoveTo, MoveToColumn, MoveUp, Show};
use crossterm::event::{
    DisableBracketedPaste, EnableBracketedPaste, Event as TermEvent, EventStream, KeyCode,
    KeyEvent, KeyEventKind, KeyModifiers, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::terminal::{
    self, BeginSynchronizedUpdate, Clear, ClearType, EndSynchronizedUpdate, EnterAlternateScreen,
    LeaveAlternateScreen,
};
use crossterm::{execute, queue};
use futures_util::StreamExt;
use futures_util::stream::FuturesUnordered;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use crate::agent::{Agent, Controls, Event, Image, Question, Sink, Slot, Steered, Stop, Todo};
use crate::config::{Config, DEFAULT_NOTIFY_AFTER_SECONDS, DEFAULT_RECAP, Thinking};
use crate::live;
use crate::llm::{Client, ErrorKind, ProviderError, Usage};
use crate::mcp::Mcp;
use crate::mode::Mode;
use crate::session::{Choice, Replayed};
use crate::setup::Setup;
use crate::snapshot::Snapshots;
use crate::tools::{CONTAINER, image_type, image_url_async};
use crate::verbosity::Verbosity;
use editor::Editor;
use history::{Entry as Line, Fold, History};
use menu::{Entry, Fill, Item, Suggestions};
use palette::Ground;
use text::{
    ADD, BOLD, BRANCH, CHIP, DANGER, DEL, DIM, EFFORT, FAINT, FIN, LAGOON, Markdown, Part, RESET,
    RULE, SELECT, Sgr, TINT, TOKENS, WARN, ellipsize, wrap, wrap_words,
};

use commands::{
    BUSY_COMMANDS, COMMANDS, KEYS, effort_named, entries, is_command, runs_at_once, submission,
};
pub(crate) use format::megabytes;
use format::{
    ago, changed_rows, clip, clock, dot, error_hint, fit, gauge, gist, move_rows, near_full,
    padding, precise_clock, short, thinking_parts, tint,
};
use input::newline_key;
use notify::{TermState, copy_to_clipboard, first_line, notify, report};
use picker::{CustomFlow, ImageFlow, ModelPick, Picker, PickerChoice, ProviderFlow, SearchFlow};
use rows::{
    aside_rows, ask_rows, choice_rows, diff_rows, first_sentence, handoff, help_rows, hidden_row,
    hint_row, is_bookkeeping, key_hints, label, placeholder, prompt_rows, question_rows,
    queued_row, recap_rows, rule, shorten_path, snapshot_word, tilde, title_rule, tool_icon,
    tool_summary, tool_text, working_row, wrap_items,
};
use run::{
    command_turn, flush_recap, goal_turn, handle_command, next_incoming, peer_label, prompt_turn,
    provider_add, provider_custom, provider_custom_add, run_turn, show_events, wait_prune,
    wake_turn,
};
use schedule::Schedule;
use select::{InputRows, Selection, Spot};
use start::{
    CURSOR_ROW, ENHANCED, RESUMED, TerminalGuard, leave_fullscreen, query_ground, resume_command,
    resumed, terminal_gone, wants_fullscreen,
};
pub use start::{install_crash_hook, restore_terminal};
use state::{
    App, Asking, Ended, Idle, Input, Kind, LastEnd, PastAsk, PeerAnswer, PeerTask, PendingAside,
    Running, SinceBanner, Status, Totals,
};
use undo::{restore_steered, undo_empty, undo_note, undo_paths};
use update::Updates;

const MAX_INPUT_ROWS: usize = 10;
const MENU_ROWS: usize = 8;

const DIFF_ROWS: usize = 40;

const PREVIEW_ROWS: usize = 3;

const DETAIL_KEPT: usize = 10;

const REPLAY_PROMPTS: usize = 8;

const REPLAY_PROMPT_ROWS: usize = 6;

const QUARTER: [char; 4] = ['◐', '◓', '◑', '◒'];

const PRUNE_WAIT_ID: &str = "prune";
const PRUNE_WAIT_LABEL: &str = "Pruning sessions… Esc cancels";
const PRUNE_CANCEL_LABEL: &str = "Canceling prune…";

const BRANCH_TTL: Duration = Duration::from_secs(5);

const MAX_PEER_ASKS: usize = 2;

const MAX_PEER_TELLS: usize = 3;

pub use entry::run;

pub struct Start {
    pub model: Option<String>,

    pub resume: Option<PathBuf>,

    pub cut_off: bool,

    pub pick_session: bool,

    pub initial_prompt: Option<String>,
}

fn follow_model(app: &mut App, agent: &Agent, config: &Config) {
    let backup = agent.backup_display().or_else(|| agent.backup_alias());
    if app.status.model_alias != agent.model_alias()
        || app.status.model != agent.model_display()
        || app.status.backup.as_deref() != backup
    {
        app.show_model(agent, config);
    }
}

pub fn stopped_note(stopped: &[String]) -> Option<String> {
    let list: Vec<String> = stopped
        .iter()
        .map(|command| format!("`{command}`"))
        .collect();
    (!list.is_empty()).then(|| format!("Stopped what was still running: {}.", list.join(", ")))
}

#[cfg(test)]
mod tests;
