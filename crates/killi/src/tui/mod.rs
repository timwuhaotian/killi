//! The interactive terminal UI. By default the conversation is printed into the terminal's own
//! scrollback, so scrolling, selecting and copying work as usual; only a live area at the
//! bottom is redrawn: what is happening now, the task list, the prompt and a status line.
//!
//! In fullscreen mode (`[ui] fullscreen`, on by default in Kil) killi takes the alternate
//! screen instead: the live area stays on the bottom rows, the conversation scrolls above it
//! (wheel, PageUp and PageDown) and is laid out again whenever the window changes size. It is
//! kept in `history`, and printed to the terminal once more when killi quits. A drag across it
//! selects text, which is copied when the button is let go (`select`).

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
mod history;
mod input;
mod layout;
mod mention;
mod menu;
mod notify;
mod pair;
mod palette;
mod paste;
mod peers;
mod picker;
mod rows;
mod run;
mod schedule;
mod select;
mod shell;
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

use std::cell::RefCell;
use std::future::Future;
use std::io::{Stdout, Write, stdout};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicUsize, Ordering};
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

use crate::agent::{
    Agent, Controls, DONE_MARK, Event, Image, MAX_ROUNDS, Outcome, PairConfig, PairControls,
    Question, Role, RoleCounts, Sink, Slot, Steered, Stop, Todo,
};
use crate::config::{Config, DEFAULT_NOTIFY_AFTER_SECONDS, DEFAULT_RECAP, Thinking};
use crate::live;
use crate::llm::{Client, ErrorKind, ProviderError, Usage};
use crate::mcp::Mcp;
use crate::mode::Mode;
use crate::session::{Choice, Replayed};
use crate::setup::{Overview, Setup};
use crate::snapshot::Snapshots;
use crate::tools::{CONTAINER, image_type, image_url_async};
use crate::verbosity::Verbosity;
use editor::Editor;
use history::{Entry as Line, History};
use menu::{Entry, Fill, Item, Suggestions};
use palette::Ground;
use text::{
    ADD, BOLD, BRANCH, CHIP, DANGER, DEL, DIM, EFFORT, FAINT, FIN, LAGOON, Markdown, Part, RESET,
    RULE, SELECT, TINT, TOKENS, WARN, ellipsize, wrap, wrap_words,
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
use pair::{pair_kickoff, pair_pick, pair_turn};
use picker::{CustomFlow, ImageFlow, ModelPick, Picker, PickerChoice, ProviderFlow, SearchFlow};
use rows::{
    aside_rows, ask_rows, choice_rows, diff_rows, first_sentence, handoff, help_rows, hidden_row,
    hint_row, is_bookkeeping, key_hints, label, overview_rows, placeholder, prompt_rows,
    question_rows, queued_row, recap_rows, rule, shorten_path, snapshot_rows, tilde, title_rule,
    tool_icon, tool_summary, tool_text, working_rows, wrap_items,
};
use run::{
    command_turn, flush_recap, handle_command, next_incoming, peer_label, prompt_turn,
    provider_add, provider_custom, provider_custom_add, run_turn, show_events, wake_turn,
};
use schedule::Schedule;
use select::{InputRows, Selection, Spot};
use start::{
    CURSOR_ROW, ENHANCED, RESUMED, TerminalGuard, leave_fullscreen, query_ground, resume_command,
    resumed, terminal_gone, wants_fullscreen,
};
pub use start::{install_crash_hook, restore_terminal};
use state::{
    App, Asking, Ended, Idle, Input, Kind, LastEnd, PairSetup, PairStep, PastAsk, PeerAnswer,
    PeerTask, PendingAside, Running, SinceBanner, Status, Totals,
};
use undo::{restore_steered, undo_empty, undo_note, undo_paths};
use update::Updates;

const MAX_INPUT_ROWS: usize = 10;
const MENU_ROWS: usize = 8;
/// Rows of an edit's diff shown under its line; the whole diff stays behind Ctrl+O.
const DIFF_ROWS: usize = 40;
/// Lines of a bash command's output shown under its line.
const PREVIEW_ROWS: usize = 3;
/// Tool outputs and thoughts Ctrl+O can step back through.
const DETAIL_KEPT: usize = 10;
/// How many of a resumed session's last prompts are shown again, with what followed each.
const REPLAY_PROMPTS: usize = 8;
/// Lines of a replayed prompt shown before the rest folds away: a skill's text can run to thousands.
const REPLAY_PROMPT_ROWS: usize = 6;
/// The frames of a running tool call's glyph, a step each tick.
const QUARTER: [char; 4] = ['◐', '◓', '◑', '◒'];
/// How long a branch reading stays fresh: the status line's two git spawns run at most this
/// often, and at most once per prompt, instead of after every main-loop iteration.
const BRANCH_TTL: Duration = Duration::from_secs(5);

/// Questions from other sessions answered at once; more wait for one to finish.
const MAX_PEER_ASKS: usize = 2;

/// Messages from other sessions taken between two prompts, so two running sessions can't keep
/// each other going.
const MAX_PEER_TELLS: usize = 3;

pub use entry::run;

pub struct Start {
    pub model: Option<String>,
    /// A session log to continue.
    pub resume: Option<PathBuf>,
    /// `resume` is the session a closed terminal, a restart or a crash cut off, found by a bare
    /// `killi` rather than asked for: if another killi takes it first, a new session starts.
    pub cut_off: bool,
    /// Open the session picker first.
    pub pick_session: bool,
    /// A prompt to send as the first turn, from `killi "<prompt>"`.
    pub initial_prompt: Option<String>,
}

/// Puts the status line, the context meter, the effort choices and image pasting on the
/// model the agent is on now, when the agent moved by itself, as a fallback to the backup
/// model does mid-turn.
fn follow_model(app: &mut App, agent: &Agent, config: &Config) {
    let backup = agent.backup_display().or_else(|| agent.backup_alias());
    if app.status.model != agent.model_display() || app.status.backup.as_deref() != backup {
        app.show_model(agent, config);
    }
}

/// Says which background commands were stopped as a session ended, if any.
pub fn stopped_note(stopped: &[String]) -> Option<String> {
    let list: Vec<String> = stopped
        .iter()
        .map(|command| format!("`{command}`"))
        .collect();
    (!list.is_empty()).then(|| format!("Stopped what was still running: {}.", list.join(", ")))
}

#[cfg(test)]
mod tests;
