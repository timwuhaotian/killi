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
use crate::config::{Config, Thinking};
use crate::live;
use crate::llm::{Client, ErrorKind, ProviderError, Usage};
use crate::mcp::Mcp;
use crate::mode::Mode;
use crate::session::{Choice, Replayed};
use crate::setup::{Overview, Setup};
use crate::snapshot::Snapshots;
use crate::tools::{CONTAINER, image_type, image_url};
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
use picker::{CustomFlow, ModelPick, Picker, PickerChoice, ProviderFlow, SearchFlow};
use rows::{
    aside_rows, ask_rows, choice_rows, diff_rows, first_sentence, handoff, help_rows, hidden_row,
    hint_row, is_bookkeeping, key_hints, label, overview_rows, placeholder, prompt_rows,
    question_rows, queued_row, recap_rows, rule, shorten_path, snapshot_rows, tilde, title_rule,
    tool_summary, tool_text, working_rows, wrap_items,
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

pub struct Start {
    pub model: Option<String>,
    /// A session log to continue.
    pub resume: Option<PathBuf>,
    /// Open the session picker first.
    pub pick_session: bool,
    /// A prompt to send as the first turn, from `killi "<prompt>"`.
    pub initial_prompt: Option<String>,
}

pub async fn run(config: Config, start: Start) -> Result<ExitCode> {
    let cwd = std::env::current_dir()?;
    let (tx, mut rx) = mpsc::unbounded_channel::<Event>();
    let sink: Sink = Rc::new(move |event| {
        let _ = tx.send(event);
    });
    let mut controls = Controls {
        interactive: true,
        ..Controls::default()
    };
    controls.swarm.set(config.agent.swarm_on());
    controls.verbosity.set(config.agent.verbosity());
    controls.mode.set(config.agent.mode());
    let (live, peers) = match config
        .agent
        .peers_on()
        .then(|| live::join(&cwd, true))
        .flatten()
    {
        Some((registration, peers)) => (Some(registration), peers),
        None => (None, None),
    };
    controls.here = live.as_ref().map(|l| Rc::new(l.here()));
    // Subagents the agent moves to the background come here to be polled.
    let (bg_tx, bg_rx) = mpsc::unbounded_channel();
    controls.background.borrow_mut().attach(bg_tx);
    let fullscreen = wants_fullscreen(
        config.ui.fullscreen,
        &std::env::var("TERM_PROGRAM").unwrap_or_default(),
    );
    if terminal_gone(libc::STDIN_FILENO) {
        return Ok(ExitCode::SUCCESS);
    }
    let ground = if text::reads_ground(config.ui.theme.as_deref()) {
        query_ground()
    } else {
        None
    };
    text::init_theme(config.ui.theme.as_deref(), ground);
    let mut session = Setup::new(config, &cwd, start.model.as_deref(), true).await?;
    // The log parses once: the items below replay from the same load the resume moves.
    let mut start_replayed = Vec::new();
    let mut start_recap = None;
    let mut agent = match &start.resume {
        Some(log) => {
            let (locked, report) = crate::session::Session::resume(log)?;
            start_replayed = crate::session::replay(&report.loaded, &cwd, REPLAY_PROMPTS);
            start_recap = report.loaded.recap.clone();
            session.resume_loaded(locked, report, controls.clone(), sink.clone())?
        }
        None => session.start(controls.clone(), sink.clone())?,
    };
    let mut snapshots = Snapshots::new(&cwd);
    let mut app = App::new(&agent, controls.clone(), &cwd, session.skills().clone());
    app.live = live;
    app.peers = peers;
    app.bg_rx = Some(bg_rx);
    app.live_sync(&agent);
    app.entries = entries(&session);
    app.show_model(&agent, session.config());
    // Only once killi has a model to start on: a broken config ends on the reason instead,
    // and an unconfigured session starts on /provider without a terminal prompt first.
    if !app.needs_provider {
        crate::config::command_guide_if_first()?;
    }
    app.notify_after = Duration::from_secs(session.config().agent.notify_after.unwrap_or(10));
    notify::set_enabled(session.config().agent.notify.unwrap_or(true));
    app.auto_recap = session.config().ui.recap.unwrap_or(true);
    let terminal = TerminalGuard::enter(fullscreen)?;
    app.fullscreen = fullscreen;
    if !fullscreen {
        app.locate();
    }
    app.banner(&agent, &session, &snapshots, start.resume.is_some());
    if app.needs_provider {
        app.onboarding();
    }
    if start.resume.is_some() {
        app.replay_items(start_replayed);
        if let Some(saved) = start_recap.filter(|t| !t.trim().is_empty()) {
            app.show_saved_recap(&saved);
        }
        app.resume_background(&mut agent);
        // What the resume itself noted, such as a different folder or skipped log lines.
        show_events(&mut app, &mut rx);
    }
    if start.pick_session {
        app.open_session_picker(&cwd);
    }
    app.draw()?;

    let mut keys = EventStream::new();
    // A caller (an agent manager) may have started killi with a prompt: send it as the first
    // turn instead of waiting for a key. With no model configured yet, or when the session
    // picker is open, it waits in the prompt instead.
    if let Some(prompt) = start
        .initial_prompt
        .as_ref()
        .filter(|p| !p.trim().is_empty())
    {
        if app.needs_provider || start.pick_session {
            app.editor.insert(prompt);
            app.draw()?;
        } else {
            let sent = mention::expand(&cwd, prompt);
            prompt_turn(
                &mut app,
                &mut agent,
                &mut snapshots,
                &mut keys,
                &mut rx,
                prompt,
                &sent,
                &[],
            )
            .await?;
        }
    }
    loop {
        let Some(input) = app.read_input(&mut keys).await? else {
            // Ctrl+C twice or Ctrl+D on an empty prompt: leaving still waits for the goal.
            if let Some(note) = crate::goal::blocks("Quitting", agent.goal()) {
                app.notice(&note);
                app.draw()?;
                continue;
            }
            if app.background_working() > 0 {
                app.open_quit_picker();
                app.draw()?;
                continue;
            }
            flush_recap(&mut app, &mut agent);
            break;
        };
        // An auto recap shown while idle belongs to this log, not to the session an
        // input below may switch to.
        flush_recap(&mut app, &mut agent);
        // A /pair setup waits for its next pick; a prompt sent before the task step means
        // the user moved on, so the setup is cancelled and the prompt goes to the session.
        // Anything else leaves the setup alone: a later prompt either kicks the pair off
        // or cancels it, and /pair itself manages it.
        let setup_dropped = app.pair_setup.as_ref().is_some_and(|setup| {
            matches!(&input, Input::Prompt(..)) && setup.step != PairStep::Task
        });
        if setup_dropped {
            app.pair_setup = None;
            app.notice("Pair setup cancelled.");
        }
        match input {
            Input::Prompt(prompt, images) => {
                let task_pending = app
                    .pair_setup
                    .as_ref()
                    .is_some_and(|setup| setup.step == PairStep::Task);
                if task_pending {
                    let sent = mention::expand(&cwd, &prompt);
                    pair_kickoff(
                        &mut app,
                        &mut agent,
                        &session,
                        &mut snapshots,
                        &mut keys,
                        &mut rx,
                        &prompt,
                        &sent,
                        &images,
                    )
                    .await?;
                } else if agent.pair_active() {
                    // The pair is paused: interject and drive on.
                    if let Some(ctl) = agent.pair_ctl() {
                        ctl.interject
                            .borrow_mut()
                            .push_back((mention::expand(&cwd, &prompt), images.clone()));
                        app.pair_ctl = Some(ctl);
                    }
                    agent.pair_interject();
                    pair_turn(
                        &mut app,
                        &mut agent,
                        &mut snapshots,
                        &mut keys,
                        &mut rx,
                        Some((prompt, images)),
                        false,
                    )
                    .await?;
                } else {
                    let sent = mention::expand(&cwd, &prompt);
                    prompt_turn(
                        &mut app,
                        &mut agent,
                        &mut snapshots,
                        &mut keys,
                        &mut rx,
                        &prompt,
                        &sent,
                        &images,
                    )
                    .await?;
                }
            }
            Input::Wake => {
                wake_turn(&mut app, &mut agent, &mut snapshots, &mut keys, &mut rx).await?;
            }
            Input::Quit(pause) => {
                if !pause {
                    let stopped = agent.stop_background();
                    if stopped > 0 {
                        app.notice(&format!(
                            "Stopped {}.",
                            crate::tools::count(stopped, "background subagent task")
                        ));
                    }
                }
                flush_recap(&mut app, &mut agent);
                break;
            }
            Input::Schedule(id, task) => {
                app.notice(&format!("Scheduled task #{id}:"));
                let sent = mention::expand(&cwd, &task);
                app.scheduled = Some(id);
                let ran = prompt_turn(
                    &mut app,
                    &mut agent,
                    &mut snapshots,
                    &mut keys,
                    &mut rx,
                    &task,
                    &sent,
                    &[],
                )
                .await;
                app.scheduled = None;
                app.schedules.rearm(id, tokio::time::Instant::now());
                ran?;
            }
            Input::Command(command, arg, images) => {
                if !handle_command(
                    &mut app,
                    &mut agent,
                    &mut session,
                    &mut snapshots,
                    &mut keys,
                    &mut rx,
                    &cwd,
                    &command,
                    &arg,
                    &images,
                )
                .await?
                {
                    break;
                }
            }
            Input::Shell(cmd) if cmd.trim().is_empty() => {
                shell::run_interactive_shell(&mut app)?;
            }
            Input::Shell(cmd) => shell::run_shell_once(&mut app, &cmd),
            Input::Resume(_) if agent.goal().is_some() => {
                let note = crate::goal::blocks("Resuming another session", agent.goal())
                    .expect("a goal stands");
                app.notice(&note);
            }
            Input::Resume(path) if crate::session::is_locked(&path) => {
                app.notice("that session is still running; continue it there, or start /new");
            }
            Input::Resume(_) if agent.pair_active() => {
                app.notice("A pair is still running; /pair stop ends it before a resume.");
            }
            Input::Resume(path) => match crate::session::Session::resume(&path) {
                Err(e) => app.error_report(&e),
                Ok((locked, report)) => {
                    let replayed = crate::session::replay(&report.loaded, &cwd, REPLAY_PROMPTS);
                    let saved = report.loaded.recap.clone();
                    match session.resume_loaded(locked, report, controls.clone(), sink.clone()) {
                        Ok(resumed) => {
                            app.pause_background();
                            app.reset_conversation(&mut snapshots, &cwd);
                            let stopped = agent.stop_tasks();
                            agent.discard_if_unused();
                            agent = resumed;
                            app.resume_background(&mut agent);
                            app.show_model(&agent, session.config());
                            app.status.context = agent.stats.context;
                            app.notice(&format!(
                                "Resumed the session started with “{}”.",
                                agent
                                    .user_prompts()
                                    .first()
                                    .map_or("", |s| s.lines().next().unwrap_or(""))
                            ));
                            if let Some(note) = stopped_note(&stopped) {
                                app.notice(&note);
                            }
                            app.replay_items(replayed);
                            if let Some(saved) = saved.filter(|t| !t.trim().is_empty()) {
                                app.show_saved_recap(&saved);
                            }
                            app.editor = Editor::with_history(agent.user_prompts());
                            show_events(&mut app, &mut rx);
                        }
                        Err(e) => app.error_report(&e),
                    }
                }
            },
            Input::Model(alias) if !session.config().model_allowed(&alias) => {
                app.notice(&format!(
                    "`{alias}` is hidden by [models_filter.<provider>]."
                ));
            }
            Input::Model(alias) => {
                match session.config().resolve(Some(&alias)).and_then(Client::new) {
                    Ok(client) => {
                        if let Err(e) = agent.switch_model(client) {
                            app.error_report(&e);
                        }
                        app.show_model(&agent, session.config());
                        app.redraw_banner(&agent, &session, &snapshots);
                        app.save_choice(&agent);
                        app.notice(&format!("Switched to {alias}, keeping the conversation so far. The cache starts over with the new model."));
                    }
                    Err(e) => app.error_report(&e),
                }
            }
            Input::BackupModel(alias)
                if !alias.trim().is_empty()
                    && !matches!(alias.trim(), "none" | "off" | "clear")
                    && !session.config().model_allowed(alias.trim()) =>
            {
                app.notice(&format!(
                    "`{}` is hidden by [models_filter.<provider>].",
                    alias.trim()
                ));
            }
            Input::BackupModel(alias) => {
                let alias = alias.trim().to_string();
                let cleared =
                    alias.is_empty() || matches!(alias.as_str(), "none" | "off" | "clear");
                // The pick is validated before it is saved, so the config never names a model
                // it can't run on.
                let client = if cleared {
                    Ok(None)
                } else {
                    session
                        .config()
                        .resolve(Some(&alias))
                        .and_then(Client::new)
                        .map(Some)
                };
                let path = crate::config::killi_home().join("config.toml");
                match client {
                    Ok(Some(client)) => {
                        match crate::config::set_backup_model(&path, Some(&alias)) {
                            Ok(()) => {
                                agent.set_backup(client);
                                session.set_backup_model(Some(&alias));
                                app.show_model(&agent, session.config());
                                app.redraw_banner(&agent, &session, &snapshots);
                                app.notice(&format!("Backup model {alias}, here and in every new session. If {} keeps failing (4xx, 5xx or network errors after retries), the session switches to it.", agent.model_alias()));
                            }
                            Err(e) => app.error_from("/backup-model", &e),
                        }
                    }
                    Ok(None) => {
                        match crate::config::set_backup_model(&path, None) {
                            Ok(()) => {
                                agent.clear_backup();
                                session.set_backup_model(None);
                                app.show_model(&agent, session.config());
                                app.redraw_banner(&agent, &session, &snapshots);
                                app.notice(&format!("No backup model, here or in new sessions; this one stays on {}.", agent.model_alias()));
                            }
                            Err(e) => app.error_from("/backup-model", &e),
                        }
                    }
                    Err(e) => app.error_report(&e),
                }
            }
            Input::Advisor(alias) => app.advisor_pick(&mut agent, &mut session, alias.trim()),
            Input::Theme(arg) => {
                let name = arg.trim().to_lowercase().replace([' ', '_'], "-");
                // A pick the picker previewed is already showing; saving it is still a pick,
                // not a switch to the theme already in use.
                let previewed_from = app.theme_before_preview.take();
                if !text::THEMES.iter().any(|(known, _)| *known == name) {
                    let names: Vec<&str> = text::THEMES.iter().map(|(known, _)| *known).collect();
                    app.error(&format!(
                        "Pick one of {}; /theme alone lists them.",
                        names.join(", ")
                    ));
                } else if name == text::skin_name()
                    && previewed_from
                        .as_deref()
                        .is_none_or(|before| before == name)
                {
                    app.notice(&format!("Already on the {name} theme."));
                } else {
                    let path = crate::config::killi_home().join("config.toml");
                    match crate::config::set_ui_theme(&path, &name) {
                        Ok(()) => {
                            text::set_theme(&name);
                            session.set_ui_theme(&name);
                            app.refresh_choices(session.config());
                            app.redraw_banner(&agent, &session, &snapshots);
                            app.notice(&format!("Theme: {name}, here and in new sessions. What's already on screen keeps the colors it was printed in."));
                        }
                        Err(e) => app.error_from("/theme", &e),
                    }
                }
            }
            Input::Search(provider, url, key) => {
                let path = crate::config::killi_home().join("config.toml");
                let pick = crate::config::SearchConfig {
                    provider: Some(provider.clone()),
                    url: url.clone(),
                    api_key: key.clone(),
                    api_key_env: None,
                };
                match crate::config::set_search(&path, &provider, url.as_deref(), key.as_deref()) {
                    Ok(()) => {
                        agent.set_search(pick.settings());
                        session.set_search(pick);
                        let what = match (provider.as_str(), url.as_deref(), key.is_some()) {
                            ("searxng", Some(url), true) => {
                                format!("SearXNG at {url}, with its key")
                            }
                            ("searxng", Some(url), false) => format!("SearXNG at {url}"),
                            ("brave", _, false) => {
                                "Brave, reading its public results page".to_string()
                            }
                            ("keenable", _, false) => {
                                "Keenable, on its public endpoint".to_string()
                            }
                            (other, _, true) => format!("{other}, with an API key"),
                            (other, _, false) => other.to_string(),
                        };
                        app.notice(&format!("Web search: {what}, here and in new sessions."));
                    }
                    Err(e) => app.error_from("/web-search-config", &e),
                }
            }
            Input::PairModel(role, alias) => {
                pair_pick(&mut app, session.config(), role, &alias, false)
            }
            Input::PairEffort(role, effort) => {
                pair_pick(&mut app, session.config(), role, &effort, true)
            }
            Input::Provider(preset, key) => {
                provider_add(
                    &mut app,
                    &mut session,
                    &mut agent,
                    &mut keys,
                    &mut rx,
                    &preset,
                    &key,
                )
                .await?;
            }
            Input::CustomFetch(flow) => {
                provider_custom(&mut app, &mut keys, &mut rx, flow).await?;
            }
            Input::CustomProvider(flow, models) => {
                provider_custom_add(
                    &mut app,
                    &mut session,
                    &mut agent,
                    &mut keys,
                    &mut rx,
                    flow,
                    models,
                )
                .await?;
            }
            Input::Mcp(name, from_list) => match session.mcp().toggle(&name) {
                Ok(on) => {
                    app.notice(&match on {
                        true => format!("MCP server {name} is on."),
                        false => format!("MCP server {name} is off, here and in new sessions."),
                    });
                    if from_list {
                        app.open_mcp_picker(session.mcp(), Some(&name));
                    }
                }
                Err(e) => app.error_report(&e),
            },
            Input::McpAuth(name) => match session.mcp().reauthenticate(&name).await {
                Ok(count) => app.notice(&format!(
                    "MCP server {name} re-authenticated: a fresh start, {count} tools."
                )),
                Err(e) => app.error_report(&e),
            },
            Input::Prune(keep) => match crate::session::prune(keep, &agent.session.log_path) {
                Ok(pruned) if pruned.sessions == 0 => app.notice("Nothing to prune."),
                Ok(pruned) => app.notice(&format!(
                    "Removed {} session{} ({}). Kept the newest {keep} and this one.",
                    pruned.sessions,
                    if pruned.sessions == 1 { "" } else { "s" },
                    megabytes(pruned.bytes)
                )),
                Err(e) => app.error(&format!("Can't prune: {e:#}")),
            },
            Input::Effort(effort) => {
                let alias = agent.model_alias().to_string();
                let efforts = session.config().efforts(&alias);
                if efforts.contains(&effort) {
                    if let Err(e) = agent.set_thinking(Thinking::parse(&effort)) {
                        app.error_report(&e);
                    }
                    // The pick is the model's `default_effort` in the config file, so the next
                    // session on this model — and a /model switch in this one — starts on it.
                    session.set_effort(&alias, &effort);
                    let path = crate::config::killi_home().join("config.toml");
                    if let Err(e) = crate::config::set_model_effort(&path, &alias, &effort) {
                        app.error_report(&e);
                    }
                    app.show_model(&agent, session.config());
                    app.redraw_banner(&agent, &session, &snapshots);
                    app.save_choice(&agent);
                    app.notice(&format!(
                        "Thinking effort {effort}, saved as {alias}'s default."
                    ));
                } else {
                    app.error(&format!(
                        "{alias} has no effort “{effort}”; choose one of {}.",
                        efforts.join(", ")
                    ));
                }
            }
        }
        follow_model(&mut app, &agent, session.config());
        app.refresh_branch_async().await;
        app.live_sync(&agent);
        app.draw()?;
    }
    app.finish_screen()?;
    let stopped = agent.stop_tasks();
    agent.session_end("exit").await;
    drop(terminal);
    // A terminal closed under killi takes stdout with it: these lines are a courtesy, so a
    // failed write is dropped rather than turned into a panic on the way out.
    if let Some(note) = stopped_note(&stopped) {
        let _ = writeln!(stdout(), "{DIM}{note}{RESET}");
    }
    agent.discard_if_unused();
    if !agent.user_prompts().is_empty() {
        // The command on its own line, so a triple-click or a drag copies it alone.
        let _ = writeln!(
            stdout(),
            "{DIM}To continue this session:{RESET}\n{}",
            resume_command(&agent.session.log_path)
        );
    }
    Ok(ExitCode::SUCCESS)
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
