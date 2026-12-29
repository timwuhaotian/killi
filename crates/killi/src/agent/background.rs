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

pub type BgFuture = Pin<Box<dyn Future<Output = u32>>>;

pub const MAX_BACKGROUND: usize = 4;

const POLL: Duration = Duration::from_millis(100);

pub(super) const STOPPED_FOR_MESSAGE: &str =
    "[Stopped waiting: a message from the user is waiting.";

pub(super) const UNANSWERED_MESSAGE: &str =
    "[Not waited: a message from the user is still waiting for your reply.";

pub(super) type Steer = Rc<RefCell<VecDeque<Steered>>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BgState {
    Queued,
    Running,

    Done,

    Stopped,
}

pub struct BgTask {
    pub label: String,

    pub members: usize,
    pub finished_members: usize,
    pub state: BgState,
    pub started: Instant,

    pub started_ms: u64,
    pub ended_ms: Option<u64>,

    pub calls: u32,
    pub last: Option<String>,

    pub report: Option<(String, bool)>,

    pub stats: Stats,

    pub delivered: bool,
    cancel: Rc<Cell<bool>>,

    work: Weak<RefCell<Option<BgWork>>>,

    partial: Option<Partial>,

    pub(super) steers: Vec<Steer>,
}

impl BgTask {
    pub fn ended(&self) -> bool {
        matches!(self.state, BgState::Done | BgState::Stopped)
    }

    pub fn secs(&self) -> u64 {
        self.started.elapsed().as_secs()
    }
}

pub struct Background {
    pub tasks: BTreeMap<u32, BgTask>,
    pub(super) paused_swarms: Vec<(Option<String>, crate::session::BgRecord)>,

    spawn: Option<mpsc::UnboundedSender<BgFuture>>,
    slots: Arc<Semaphore>,

    pub main_busy: bool,
    pub(super) deferred_at: Option<usize>,
}

impl Default for Background {
    fn default() -> Self {
        Self {
            tasks: BTreeMap::new(),
            paused_swarms: Vec::new(),
            spawn: None,
            slots: Arc::new(Semaphore::new(MAX_BACKGROUND)),
            main_busy: false,
            deferred_at: None,
        }
    }
}

impl Background {
    pub fn attach(&mut self, spawn: mpsc::UnboundedSender<BgFuture>) {
        self.spawn = Some(spawn);
    }

    pub fn attached(&self) -> bool {
        self.spawn.as_ref().is_some_and(|tx| !tx.is_closed())
    }

    pub fn paused_swarm_id(&self) -> Option<&str> {
        self.paused_swarms.last()?.0.as_deref()
    }

    pub fn working(&self) -> usize {
        self.tasks.values().filter(|task| !task.ended()).count()
    }

    pub fn undelivered(&self) -> usize {
        self.tasks
            .values()
            .filter(|task| task.ended() && !task.delivered)
            .count()
    }

    pub fn clear(&mut self) {
        self.tasks.clear();
        self.deferred_at = None;
        self.paused_swarms.clear();
        self.slots = Arc::new(Semaphore::new(MAX_BACKGROUND));
    }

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

    #[cfg(test)]
    pub(super) fn work_slot(&self, id: u32) -> Option<WorkSlot> {
        self.tasks.get(&id)?.work.upgrade()
    }

    pub fn worked_since(&self, since: u64) -> Vec<u32> {
        self.tasks
            .iter()
            .filter(|(_, task)| task.ended_ms.is_none_or(|ended| ended >= since))
            .map(|(id, _)| *id)
            .collect()
    }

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

#[derive(Clone, Default)]
pub(super) struct Route {
    detached: Rc<RefCell<Option<Detached>>>,

    parent: Option<Rc<RefCell<Stats>>>,
}

type Detached = (Rc<RefCell<Background>>, u32, Option<Steer>);

impl Route {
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

    pub(super) fn detach(
        &self,
        background: &Rc<RefCell<Background>>,
        id: u32,
        steer: Option<Steer>,
    ) {
        *self.detached.borrow_mut() = Some((background.clone(), id, steer));
    }

    pub(super) fn under(&self, cut_off: &Rc<RefCell<Stats>>) -> Self {
        Self {
            detached: self.detached.clone(),
            parent: Some(cut_off.clone()),
        }
    }

    pub(super) fn id(&self) -> Option<u32> {
        self.detached.borrow().as_ref().map(|(_, id, _)| *id)
    }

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

pub(super) type BgWork = Pin<Box<dyn Future<Output = (tools::Output, Stats)>>>;

type WorkSlot = Rc<RefCell<Option<BgWork>>>;

pub(super) struct Partial {
    pub(super) report: Box<dyn Fn() -> Option<tools::Output>>,

    pub(super) spent: Rc<RefCell<Stats>>,
}

pub(super) struct BgStart {
    pub(super) label: String,
    pub(super) members: usize,
    pub(super) logs: Vec<String>,

    pub(super) sent: Vec<String>,

    pub(super) items: Vec<String>,

    pub(super) steers: Vec<Steer>,

    pub(super) started: bool,

    pub(super) since: Instant,

    pub(super) partial: Option<Partial>,
}

pub const WAKE_PROMPT: &str = "<system-reminder>The user sent nothing: you were idle when the background work above ended. Tell the user in a few sentences what it found or did, and take the next step the task needs, dispatching more work if it does. If nothing is left to do, say so briefly.</system-reminder>";
