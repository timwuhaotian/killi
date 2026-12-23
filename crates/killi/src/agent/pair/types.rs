use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Mentor,
    Executor,
}

impl Role {
    pub fn label(self) -> &'static str {
        match self {
            Role::Mentor => "Mentor",
            Role::Executor => "Executor",
        }
    }
}

pub const DONE_MARK: &str = "TASK_COMPLETE";

pub const MAX_ROUNDS: u32 = 100;

#[derive(Clone, Debug, Default)]
pub struct PairConfig {
    pub mentor_model: String,
    pub mentor_effort: String,
    pub executor_model: String,
    pub executor_effort: String,
}

#[derive(Clone, Default)]
pub struct PairControls {
    pub stop: Rc<Cell<bool>>,

    pub interject: Rc<RefCell<VecDeque<Steered>>>,

    pub progress: Rc<RefCell<String>>,
}

pub struct RoleCounts {
    pub requests: u32,
    pub tool_calls: u32,
    pub prompt: u64,
    pub cached: u64,
    pub completion: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Done,

    Budget,

    Stopped,
    TurnBudget(budget::BudgetExhausted),
}

impl Outcome {
    pub(super) fn label(self) -> &'static str {
        match self {
            Outcome::Done => "done",
            Outcome::Budget => "budget",
            Outcome::Stopped => "stopped",
            Outcome::TurnBudget(_) => "turn budget",
        }
    }
}

#[derive(Clone)]
pub enum Step {
    MentorPlan(String, Vec<Image>),
    MentorReview(String),
    Executor(String),
}

pub struct Pair {
    pub(super) mentor: Option<Box<Agent>>,
    pub(super) executor: Option<Box<Agent>>,
    pub(super) ctl: PairControls,
    pub(super) config: PairConfig,
    pub(super) task: String,

    pub(super) rounds: u32,
    pub(super) pending: VecDeque<Step>,
    pub(super) outcome: Option<Outcome>,

    pub(super) executor_marked_done: bool,

    pub(super) stats: Option<(Stats, Stats)>,
}

impl Pair {
    pub(super) fn task_first_line(&self) -> String {
        self.task
            .lines()
            .next()
            .unwrap_or_default()
            .trim()
            .to_string()
    }
}

pub fn is_done(text: &str) -> bool {
    text.lines().any(|line| {
        line.trim()
            .trim_matches('`')
            .trim()
            .eq_ignore_ascii_case(DONE_MARK)
    })
}
