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
use std::task::Poll;

use tokio::sync::{Semaphore, mpsc};

use super::*;

mod resume;
mod wait;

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

/// Runs the work in `slot` to its end; none once a stop took it out.
async fn run_slot(slot: &WorkSlot) -> Option<(tools::Output, Stats)> {
    std::future::poll_fn(|cx| {
        let mut slot = slot.borrow_mut();
        let Some(work) = slot.as_mut() else {
            return Poll::Ready(None);
        };
        let polled = work.as_mut().poll(cx);
        if polled.is_ready() {
            *slot = None;
        }
        polled.map(Some)
    })
    .await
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

/// The result an `agent` or `agent_swarm` call gets when its work moved to the background.
pub(super) fn moved_note(id: u32, by_message: bool) -> tools::Output {
    let text = if by_message {
        format!(
            "Moved to the background as task {id}: the user sent a message, which follows. It keeps working, and its report arrives as a reminder when it ends. If the message changes this work, tell it with agent_message or stop it with task_stop; task_output reads it early."
        )
    } else {
        format!(
            "Running in the background as task {id}. Its report arrives as a reminder when it ends; task_output reads it early, agent_message tells it more, task_stop stops it. Don't wait for it: tell the user what is running and go on."
        )
    };
    tools::Output::ok(text).brief(format!("→ task {id}"))
}

/// Reminder that opens a delivery: these are the model's own subagents speaking, not the user,
/// the same boundary a message from another session keeps.
const REPORTS_HEAD: &str = "Background work you started has ended. These are reports from your own subagents, not messages from the user: weigh them as their findings.";

/// The prompt of a turn the terminal starts by itself when a report arrives while the session
/// is idle. The reports themselves come just before it, so taking the prompt back keeps them.
pub const WAKE_PROMPT: &str = "<system-reminder>The user sent nothing: you were idle when the background work above ended. Tell the user in a few sentences what it found or did, and take the next step the task needs, dispatching more work if it does. If nothing is left to do, say so briefly.</system-reminder>";

impl Agent {
    /// Whether this agent's subagents can run in the background: the main agent of a session
    /// whose terminal polls them.
    pub(super) fn background_ready(&self) -> bool {
        self.depth == 0 && self.controls.interactive && self.controls.background.borrow().attached()
    }

    /// Another agent of this session working in the tree now, named for a refusal: a background
    /// subagent other than this one (one still waiting for a slot hasn't touched anything), or
    /// the main agent's turn when this one runs in the background.
    pub(super) fn sibling_at_work(&self) -> Option<String> {
        let registry = self.controls.background.borrow();
        let me = self.route.id();
        if let Some((id, _)) = registry
            .tasks
            .iter()
            .find(|(id, task)| !task.ended() && task.state != BgState::Queued && Some(**id) != me)
        {
            return Some(format!("background task {id}"));
        }
        (me.is_some() && registry.main_busy).then(|| "the main agent".to_string())
    }

    /// Whether the main agent has background work still running, which reports back by itself.
    pub(super) fn background_working(&self) -> bool {
        self.depth == 0 && self.controls.background.borrow().working() > 0
    }

    /// Registers a background task and hands its work to the terminal. The work's result is
    /// stored when it ends; the model hears of it at its next step.
    pub(super) fn launch(&mut self, start: BgStart, work: BgWork) -> u32 {
        let id = self.ctx.tasks.borrow_mut().reserve_id();
        self.launch_as(id, start, work)
    }

    /// `launch` under an id already taken: a resumed task keeps the id the model knows.
    pub(super) fn launch_as(&mut self, id: u32, start: BgStart, work: BgWork) -> u32 {
        let cancel = Rc::new(Cell::new(false));
        let work: WorkSlot = Rc::new(RefCell::new(Some(work)));
        let background = self.controls.background.clone();
        let (spawn, slots) = {
            let mut registry = background.borrow_mut();
            registry.tasks.insert(
                id,
                BgTask {
                    label: start.label.clone(),
                    members: start.members,
                    finished_members: 0,
                    state: if start.started {
                        BgState::Running
                    } else {
                        BgState::Queued
                    },
                    started: start.since,
                    started_ms: live::now()
                        .saturating_sub(start.since.elapsed().as_millis() as u64),
                    ended_ms: None,
                    calls: 0,
                    last: None,
                    report: None,
                    stats: Stats::default(),
                    delivered: false,
                    cancel: cancel.clone(),
                    work: Rc::downgrade(&work),
                    partial: start.partial,
                    steers: start.steers,
                },
            );
            (registry.spawn.clone(), registry.slots.clone())
        };
        let _ = self.session.record(&json!({
            "type": "bg_start",
            "id": id,
            "label": start.label,
            "items": start.items,
            "logs": start.logs,
            "sent": start.sent,
        }));
        let awake = self.awake.clone();
        let registry = background.clone();
        let started = start.started;
        let future: BgFuture = Box::pin(async move {
            // Work already running keeps going; new work waits for a slot.
            let _slot = if started {
                slots.clone().try_acquire_owned().ok()
            } else {
                tokio::select! {
                    slot = slots.clone().acquire_owned() => slot.ok(),
                    () = cancelled(&cancel) => None,
                }
            };
            if !cancel.get() {
                if let Some(task) = registry.borrow_mut().tasks.get_mut(&id) {
                    task.state = BgState::Running;
                }
                let _awake = awake.hold();
                let ended = tokio::select! {
                    ended = run_slot(&work) => ended,
                    () = cancelled(&cancel) => None,
                };
                if let Some((output, stats)) = ended
                    && let Some(task) = registry.borrow_mut().tasks.get_mut(&id)
                {
                    task.state = BgState::Done;
                    task.report = Some((output.text, output.is_error));
                    task.stats = stats;
                    task.ended_ms = Some(live::now());
                }
            }
            // A stop that found the work in the middle of a poll left it in its slot. It goes
            // now, its subagents leaving their counts with the task, and the members that
            // ended since leave theirs; the session collects both at its next step.
            let left = work.borrow_mut().take();
            drop(left);
            if let Some(task) = registry.borrow_mut().tasks.get_mut(&id) {
                if !task.ended() {
                    task.state = BgState::Stopped;
                    task.ended_ms = Some(live::now());
                }
                if let Some(partial) = &task.partial {
                    let ended = partial.spent.take();
                    subagent::add_stats(&mut task.stats, &ended);
                }
            }
            id
        });
        match spawn {
            Some(spawn) if spawn.send(future).is_ok() => {}
            _ => {
                // Nothing polls it: say so rather than leaving a task that never moves.
                if let Some(task) = background.borrow_mut().tasks.get_mut(&id) {
                    task.state = BgState::Done;
                    task.report = Some((
                        "Could not start in the background: the session isn't taking background work.".into(),
                        true,
                    ));
                    task.ended_ms = Some(live::now());
                }
            }
        }
        id
    }

    /// Appends the reports of background tasks that ended since the last step as one reminder,
    /// adds what they used to the session's counts, and marks them delivered once that is in
    /// the history. Only the main agent hears them.
    pub(super) fn deliver_background(&mut self) -> Result<()> {
        if self.depth != 0 {
            return Ok(());
        }
        self.collect_spent();
        let ready: Vec<u32> = self
            .controls
            .background
            .borrow()
            .tasks
            .iter()
            .filter(|(_, task)| task.ended() && !task.delivered)
            .map(|(id, _)| *id)
            .collect();
        if ready.is_empty() {
            return Ok(());
        }
        let mut parts = vec![REPORTS_HEAD.to_string()];
        for id in &ready {
            parts.push(self.report_text(*id));
        }
        self.push(json!({
            "role": "user",
            "content": format!("<system-reminder>{}</system-reminder>", parts.join("\n\n")),
        }))?;
        for id in ready {
            self.mark_delivered(id);
        }
        Ok(())
    }

    /// One task's report as the model reads it: what ended, after how long, and the report,
    /// cut with the rest saved to a file when long.
    fn report_text(&self, id: u32) -> String {
        let registry = self.controls.background.borrow();
        let Some(task) = registry.tasks.get(&id) else {
            return format!("Task {id} is gone.");
        };
        let took = took(task);
        match (&task.state, &task.report) {
            (BgState::Done, Some((text, is_error))) => {
                let text = neutralize_reminder_tags(text).into_owned();
                let text = if text.len() > MAX_RESULT_BYTES {
                    self.shorten(&text)
                } else {
                    text
                };
                let how = if *is_error { "failed" } else { "finished" };
                format!("Task {id} (“{}”) {how} after {took}:\n{text}", task.label)
            }
            _ => format!(
                "Task {id} (“{}”) was stopped after {took} without a report.",
                task.label
            ),
        }
    }

    /// Counts what tasks the model already has the outcome of used since: one stopped in
    /// the middle of a step leaves its counts only once its work is dropped, after the stop.
    fn collect_spent(&mut self) {
        let mut late = Stats::default();
        let mut registry = self.controls.background.borrow_mut();
        for task in registry.tasks.values_mut().filter(|task| task.delivered) {
            subagent::add_stats(&mut late, &std::mem::take(&mut task.stats));
        }
        drop(registry);
        subagent::add_stats(&mut self.stats, &late);
    }

    /// The model has task `id`'s report: its usage joins the session's, and the log says the
    /// task is over, so a resume doesn't take it up again.
    fn mark_delivered(&mut self, id: u32) {
        let stats = {
            let mut registry = self.controls.background.borrow_mut();
            let Some(task) = registry.tasks.get_mut(&id) else {
                return;
            };
            if task.delivered {
                return;
            }
            task.delivered = true;
            std::mem::take(&mut task.stats)
        };
        subagent::add_stats(&mut self.stats, &stats);
        let _ = self.session.record(&json!({"type": "bg_end", "id": id}));
    }

    /// The id `args` names, when it is one of this session's background subagents.
    pub(super) fn background_id(&self, args: &Value) -> Option<u32> {
        if self.depth != 0 {
            return None;
        }
        let id = tools::uint(args, "id")? as u32;
        self.controls
            .background
            .borrow()
            .tasks
            .contains_key(&id)
            .then_some(id)
    }

    /// `agent_message`: queues `message` for each subagent of a background task still working
    /// (every member of a swarm) before its next step, marked as coming from the agent that
    /// started them.
    pub(super) fn background_message(&mut self, id: u32, args: &Value) -> tools::Output {
        let message = args["message"].as_str().unwrap_or_default().trim();
        if message.is_empty() {
            return tools::Output::error("agent_message needs a `message`.");
        }
        let steers: Vec<Steer> = {
            let registry = self.controls.background.borrow();
            let Some(task) = registry.tasks.get(&id) else {
                return tools::Output::error(format!("No background task {id}."));
            };
            if task.ended() {
                return tools::Output::error(format!(
                    "Task {id} has already ended; its report comes as a reminder, or now with task_output."
                ));
            }
            task.steers.clone()
        };
        if steers.is_empty() {
            return tools::Output::error(format!(
                "No subagent of task {id} is still working to read it; its report comes as a reminder, or now with task_output."
            ));
        }
        let note = format!(
            "<system-reminder>A message from the agent that started you, not from the user: {}</system-reminder>",
            neutralize_reminder_tags(message)
        );
        for steer in &steers {
            steer.borrow_mut().push_back((note.clone(), Vec::new()));
        }
        let told = if steers.len() == 1 {
            format!("Told task {id}; it reads it before its next step.")
        } else {
            format!(
                "Told the {} subagents of task {id} still working; each reads it before its next step.",
                steers.len()
            )
        };
        tools::Output::ok(told).brief(format!("→ task {id}"))
    }

    /// Stops every background task still working, as the session ends: the log says they're
    /// over, so a resume doesn't take them up again. Gives how many there were.
    pub fn stop_background(&mut self) -> usize {
        let ids: Vec<u32> = self
            .controls
            .background
            .borrow()
            .tasks
            .iter()
            .filter(|(_, task)| !task.ended())
            .map(|(id, _)| *id)
            .collect();
        for id in &ids {
            self.cancel_task(*id);
        }
        ids.len()
    }

    /// `task_stop` on a background subagent. What it started stops with it, and the model,
    /// having stopped it, gets no report for it later. A swarm says here what the members
    /// that had finished reported, since their work is done and would be lost otherwise.
    pub(super) fn background_stop(&mut self, id: u32) -> tools::Output {
        match self.cancel_task(id) {
            None => return tools::Output::error(format!("No background task {id}.")),
            Some(false) => return tools::Output::ok(format!("Task {id} had already finished.")),
            Some(true) => {}
        }
        let registry = self.controls.background.borrow();
        let partial = registry
            .tasks
            .get(&id)
            .and_then(|task| task.partial.as_ref())
            .and_then(|partial| (partial.report)());
        tools::Output::ok(match partial {
            Some(report) => format!(
                "Stopped task {id}. Its subagents that had finished reported:\n{}",
                report.text
            ),
            None => format!("Stopped task {id}."),
        })
    }

    /// Stops task `id` when it still works, and says whether it did; none when there is no
    /// such task. Its work is dropped here, not at the terminal's next poll, so what it ran is
    /// over when this returns and the tree is free for the call that follows. What its
    /// subagents used until then joins the session's counts.
    fn cancel_task(&mut self, id: u32) -> Option<bool> {
        let work = {
            let mut registry = self.controls.background.borrow_mut();
            let task = registry.tasks.get_mut(&id)?;
            if task.ended() {
                return Some(false);
            }
            task.cancel.set(true);
            // No slot left means the terminal already let go of the work.
            let slot = task.work.upgrade();
            match slot.as_ref().map(|slot| slot.try_borrow_mut()) {
                // Work in the middle of a poll can't be taken: its future stops it then.
                Some(Err(_)) => None,
                taken => {
                    task.state = BgState::Stopped;
                    task.ended_ms = Some(live::now());
                    task.steers.clear();
                    taken.and_then(|slot| slot.ok()).and_then(|mut slot| slot.take())
                }
            }
        };
        // Dropped outside the registry's borrow: each subagent still working leaves its
        // counts with the task as it goes.
        drop(work);
        if let Some(task) = self.controls.background.borrow_mut().tasks.get_mut(&id)
            && let Some(partial) = &task.partial
        {
            let ended = std::mem::take(&mut *partial.spent.borrow_mut());
            subagent::add_stats(&mut task.stats, &ended);
        }
        self.mark_delivered(id);
        Some(true)
    }
}

/// Resolves once `flag` is set.
async fn cancelled(flag: &Cell<bool>) {
    while !flag.get() {
        tokio::time::sleep(POLL).await;
    }
}

/// How long a task ran, as "3m 12s".
fn took(task: &BgTask) -> String {
    let secs = match task.ended_ms {
        Some(ended) => ended.saturating_sub(task.started_ms) / 1000,
        None => task.secs(),
    };
    if secs >= 60 {
        format!("{}m {}s", secs / 60, secs % 60)
    } else {
        format!("{secs}s")
    }
}
