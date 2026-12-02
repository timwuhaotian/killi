//! Subagents that run beside the conversation instead of inside one of its tool calls. A
//! foreground `agent` or `agent_swarm` call moves here when the user sends a message while it
//! runs (`focus` mode), and every such call starts here in `orchestrate` mode. Each is a task
//! the model reads with `task_output` and stops with `task_stop`, numbered with the session's
//! bash tasks. Its report is delivered once: read with `task_output`, or appended as a
//! reminder at the main agent's next step, which the terminal starts by itself when the
//! session sits idle.
//!
//! The terminal owns the futures and polls them while it waits for keys and while a turn
//! runs; `Background` is the registry both sides read. Nothing here holds a borrow across an
//! await.

use std::collections::BTreeMap;
use std::pin::Pin;
use std::rc::Weak;
use std::sync::Arc;

use tokio::sync::{Semaphore, mpsc};

use super::*;

mod launch;
mod resume;
mod wait;

pub(super) use launch::moved_note;

/// A background subagent's work as the terminal polls it; it ends with the task's id.
pub type BgFuture = Pin<Box<dyn Future<Output = u32>>>;

/// Background subagents running at once; more wait for a slot. A swarm counts as one: it
/// already runs `swarm_parallel` members inside.
pub const MAX_BACKGROUND: usize = 4;

/// How often a wait on a background subagent asks whether it ended or the user spoke.
const POLL: Duration = Duration::from_millis(100);

/// Starts the result of a wait that stopped because the user sent a message.
pub(super) const STOPPED_FOR_MESSAGE: &str =
    "[Stopped waiting: a message from the user is waiting.";

/// Starts the result of a wait refused because that message still has no reply.
pub(super) const UNANSWERED_MESSAGE: &str =
    "[Not waited: a message from the user is still waiting for your reply.";

/// A subagent's own message queue, for `agent_message`.
pub(super) type Steer = Rc<RefCell<VecDeque<Steered>>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BgState {
    /// Waiting for one of the `MAX_BACKGROUND` slots.
    Queued,
    Running,
    /// Ended with a report.
    Done,
    /// Stopped with `task_stop` or as the session ended.
    Stopped,
}

/// One background subagent, or one swarm.
pub struct BgTask {
    pub label: String,
    /// Members of a swarm; 1 for an `agent` call.
    pub members: usize,
    pub finished_members: usize,
    pub state: BgState,
    pub started: Instant,
    /// When it started and ended, in ms since the epoch, for `/undo` to compare.
    pub started_ms: u64,
    pub ended_ms: Option<u64>,
    /// Tool calls its subagents started so far, and the last one, for the live area and a
    /// `task_output` that finds it still running.
    pub calls: u32,
    pub last: Option<String>,
    /// The report and whether it failed, once it ends.
    pub report: Option<(String, bool)>,
    /// Requests and tokens its subagents used, added to the session's once delivered.
    pub stats: Stats,
    /// The model has the report, or stopped the task itself.
    pub delivered: bool,
    cancel: Rc<Cell<bool>>,
    /// Its work until it ends; a stop takes it out, so what it ran is over at once. The
    /// terminal's future owns it: its subagents hold this registry, which must not hold them.
    work: Weak<RefCell<Option<BgWork>>>,
    /// What its members that ended so far left, for a swarm stopped before the rest.
    partial: Option<Partial>,
    /// The message queues of its subagents still working: one for an `agent` call, one per
    /// member for a swarm. A member's leaves here when it ends.
    pub(super) steers: Vec<Steer>,
}

impl BgTask {
    pub fn ended(&self) -> bool {
        matches!(self.state, BgState::Done | BgState::Stopped)
    }

    /// Seconds since it was started.
    pub fn secs(&self) -> u64 {
        self.started.elapsed().as_secs()
    }
}

/// The session's background subagents, shared by the agent and the terminal.
pub struct Background {
    pub tasks: BTreeMap<u32, BgTask>,
    /// Where new work goes to be polled; only an interactive session sets it.
    spawn: Option<mpsc::UnboundedSender<BgFuture>>,
    slots: Arc<Semaphore>,
    /// The main agent is in a turn: a background subagent then shares the tree with it.
    pub main_busy: bool,
}

impl Default for Background {
    fn default() -> Self {
        Self {
            tasks: BTreeMap::new(),
            spawn: None,
            slots: Arc::new(Semaphore::new(MAX_BACKGROUND)),
            main_busy: false,
        }
    }
}

impl Background {
    /// Lets this session run subagents in the background, polled from `rx`'s other end.
    pub fn attach(&mut self, spawn: mpsc::UnboundedSender<BgFuture>) {
        self.spawn = Some(spawn);
    }

    pub fn attached(&self) -> bool {
        self.spawn.is_some()
    }

    /// Tasks not ended yet, queued ones included.
    pub fn working(&self) -> usize {
        self.tasks.values().filter(|task| !task.ended()).count()
    }

    /// Ended tasks whose report the model hasn't had.
    pub fn undelivered(&self) -> usize {
        self.tasks
            .values()
            .filter(|task| task.ended() && !task.delivered)
            .count()
    }

    /// Forgets every task, for a conversation the session leaves: the futures go with the
    /// terminal's set, so nothing keeps running for a conversation no longer shown.
    pub fn clear(&mut self) {
        self.tasks.clear();
        self.slots = Arc::new(Semaphore::new(MAX_BACKGROUND));
    }

    /// A task that already ended with `report`, for the terminal's tests.
    #[cfg(test)]
    pub fn insert_ended(&mut self, id: u32, label: &str, report: &str) {
        self.tasks.insert(
            id,
            BgTask {
                label: label.to_string(),
                members: 1,
                finished_members: 1,
                state: BgState::Done,
                started: Instant::now(),
                started_ms: 0,
                ended_ms: Some(0),
                calls: 0,
                last: None,
                report: Some((report.to_string(), false)),
                stats: Stats::default(),
                delivered: false,
                cancel: Rc::default(),
                work: Weak::new(),
                partial: None,
                steers: Vec::new(),
            },
        );
    }

    /// Task `id`'s work as the terminal's future holds it, for a test to keep it in use the
    /// way a poll does.
    #[cfg(test)]
    pub(super) fn work_slot(&self, id: u32) -> Option<WorkSlot> {
        self.tasks.get(&id)?.work.upgrade()
    }

    /// Ids of tasks that worked in the tree since `since` (ms since the epoch), or still do.
    pub fn worked_since(&self, since: u64) -> Vec<u32> {
        self.tasks
            .iter()
            .filter(|(_, task)| task.ended_ms.is_none_or(|ended| ended >= since))
            .map(|(id, _)| *id)
            .collect()
    }

    /// Notes what a background subagent just did, from its events; `steer` is that
    /// subagent's message queue, which no one reads once it ended.
    fn progress(&mut self, id: u32, event: &Event, steer: Option<&Steer>) {
        let Some(task) = self.tasks.get_mut(&id) else {
            return;
        };
        match event {
            Event::ToolStart { summary, .. } => {
                task.calls += 1;
                task.last = Some(summary.clone());
            }
            Event::Finished { .. } => {
                task.finished_members += 1;
                if let Some(steer) = steer {
                    task.steers.retain(|other| !Rc::ptr_eq(other, steer));
                }
            }
            _ => {}
        }
    }
}

/// Marks the main agent as in a turn while it lives, so a background subagent's git guard
/// sees it; dropped when the turn ends, also when it is interrupted.
pub(super) struct Busy(Rc<RefCell<Background>>);

impl Busy {
    pub(super) fn new(background: &Rc<RefCell<Background>>) -> Self {
        background.borrow_mut().main_busy = true;
        Self(background.clone())
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.borrow_mut().main_busy = false;
    }
}

/// Where a subagent's events go: its parent's sink while it runs in the foreground, the
/// registry once it moved to the background. Its counts go the same way if it is dropped
/// before its end.
#[derive(Clone, Default)]
pub(super) struct Route {
    detached: Rc<RefCell<Option<Detached>>>,
    /// The counts its parent keeps for subagents cut off in the foreground.
    parent: Option<Rc<RefCell<Stats>>>,
}

/// The registry a subagent's events go to once it moved there, its task there, and its own
/// message queue, which the registry forgets when it ends.
type Detached = (Rc<RefCell<Background>>, u32, Option<Steer>);

impl Route {
    /// The sink for a subagent labeled `label`: `Sub` events to `parent` until `detach`.
    pub(super) fn sink(&self, parent: Sink, label: String, slot: Option<Slot>) -> Sink {
        let route = self.detached.clone();
        Rc::new(move |event| {
            let target = route.borrow().clone();
            match target {
                Some((background, id, steer)) => {
                    background.borrow_mut().progress(id, &event, steer.as_ref())
                }
                None => parent(Event::Sub {
                    label: label.clone(),
                    slot: slot.clone(),
                    event: Box::new(event),
                }),
            }
        })
    }

    /// `steer` is the subagent's message queue, when it has one to answer `agent_message`.
    pub(super) fn detach(
        &self,
        background: &Rc<RefCell<Background>>,
        id: u32,
        steer: Option<Steer>,
    ) {
        *self.detached.borrow_mut() = Some((background.clone(), id, steer));
    }

    /// This route for the subagent itself, started by the agent that keeps `cut_off`.
    pub(super) fn under(&self, cut_off: &Rc<RefCell<Stats>>) -> Self {
        Self {
            detached: self.detached.clone(),
            parent: Some(cut_off.clone()),
        }
    }

    /// The background task this subagent runs as, once it moved there.
    pub(super) fn id(&self) -> Option<u32> {
        self.detached.borrow().as_ref().map(|(_, id, _)| *id)
    }

    /// Leaves what a subagent dropped before its end had used: with its background task
    /// when it runs as one (a stopped task brings no report, but its requests were made), else
    /// with the agent that started it, whose interrupted turn dropped it. Called from a drop,
    /// so a place in use loses the counts rather than panicking.
    pub(super) fn spent(&self, stats: &Stats) {
        let target = self.detached.borrow().clone();
        match (target, &self.parent) {
            (Some((background, id, _)), _) => {
                if let Ok(mut registry) = background.try_borrow_mut()
                    && let Some(task) = registry.tasks.get_mut(&id)
                {
                    subagent::add_stats(&mut task.stats, stats);
                }
            }
            (None, Some(parent)) => {
                if let Ok(mut cut_off) = parent.try_borrow_mut() {
                    subagent::add_stats(&mut cut_off, stats);
                }
            }
            (None, None) => {}
        }
    }
}

/// What a background task's work ends with: its report and what its subagents used.
pub(super) type BgWork = Pin<Box<dyn Future<Output = (tools::Output, Stats)>>>;

/// Where a task's work waits and runs: the terminal polls it through here, and a stop
/// empties it.
type WorkSlot = Rc<RefCell<Option<BgWork>>>;

/// What the members of a swarm that have ended so far leave if the swarm is stopped.
pub(super) struct Partial {
    /// Their reports, with the rest marked as stopped; none while no member has ended.
    pub(super) report: Box<dyn Fn() -> Option<tools::Output>>,
    /// What they used, which the work's own end would otherwise have returned.
    pub(super) spent: Rc<RefCell<Stats>>,
}

/// What starting a background task needs to know about it.
pub(super) struct BgStart {
    pub(super) label: String,
    pub(super) members: usize,
    pub(super) logs: Vec<String>,
    /// What each subagent was first sent, for a resume that finds it never got it.
    pub(super) sent: Vec<String>,
    /// Swarm items, for the log; empty for an `agent` call.
    pub(super) items: Vec<String>,
    /// The message queues of the subagents still working, for `agent_message`.
    pub(super) steers: Vec<Steer>,
    /// Work already under way when it moved here: it keeps running without waiting for a slot.
    pub(super) started: bool,
    /// When its call started, so the clock of work that moved here doesn't start over.
    pub(super) since: Instant,
    /// A swarm's report of the members that ended so far, for `task_stop`.
    pub(super) partial: Option<Partial>,
}

/// The prompt of a turn the terminal starts by itself when a report arrives while the session
/// is idle. The reports themselves come just before it, so taking the prompt back keeps them.
pub const WAKE_PROMPT: &str = "<system-reminder>The user sent nothing: you were idle when the background work above ended. Tell the user in a few sentences what it found or did, and take the next step the task needs, dispatching more work if it does. If nothing is left to do, say so briefly.</system-reminder>";
