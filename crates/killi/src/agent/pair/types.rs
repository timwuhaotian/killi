//! A pair's two roles, the configuration `/pair` picked and the state it keeps while it
//! runs.

use super::*;

/// A pair's two roles.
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

/// The mentor ends the pair by putting this on a line of its own in a review.
pub const DONE_MARK: &str = "TASK_COMPLETE";

/// Executor turns before the pair stops by itself.
pub const MAX_ROUNDS: u32 = 100;

/// What each role runs on, as `/pair` picked it.
#[derive(Clone, Debug, Default)]
pub struct PairConfig {
    pub mentor_model: String,
    pub mentor_effort: String,
    pub executor_model: String,
    pub executor_effort: String,
}

/// The handles the terminal holds while a pair runs: stopping, interjecting and the round
/// on screen. Shared like `Controls`, since the driving future holds the agent.
#[derive(Clone, Default)]
pub struct PairControls {
    /// `/pair stop` while the pair works: the loop ends after the interrupted turn.
    pub stop: Rc<Cell<bool>>,
    /// Messages typed while the pair works, for the mentor's replan.
    pub interject: Rc<RefCell<VecDeque<Steered>>>,
    /// The round on screen, for `/pair status` while the pair works.
    pub progress: Rc<RefCell<String>>,
}

/// One role's counts: requests, tool calls, input, cached and output tokens.
pub struct RoleCounts {
    pub requests: u32,
    pub tool_calls: u32,
    pub prompt: u64,
    pub cached: u64,
    pub completion: u64,
}

/// How a pair ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    /// The mentor put `TASK_COMPLETE` on a line of its own in a review.
    Done,
    /// `MAX_ROUNDS` executor turns ran without it.
    Budget,
    /// The user ended it with `/pair stop`.
    Stopped,
}

impl Outcome {
    pub(super) fn label(self) -> &'static str {
        match self {
            Outcome::Done => "done",
            Outcome::Budget => "budget",
            Outcome::Stopped => "stopped",
        }
    }
}

/// The next turn to run: a mentor plan (the kickoff or a replan after an interjection), a
/// mentor review of an executor report, or an executor turn on the mentor's instructions.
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
    /// Executor turns run so far.
    pub(super) rounds: u32,
    pub(super) pending: VecDeque<Step>,
    pub(super) outcome: Option<Outcome>,
    /// The executor wrote the done mark: only the mentor may end the pair, so the next
    /// handoff repeats the ban.
    pub(super) executor_marked_done: bool,
    /// Each role's counts, kept when the pair ends and its agents are dropped.
    pub(super) stats: Option<(Stats, Stats)>,
}

impl Pair {
    /// The task's first line for the session log: the task itself only went to the
    /// children, so the log keeps one line to say what the pair was for.
    pub(super) fn task_first_line(&self) -> String {
        self.task
            .lines()
            .next()
            .unwrap_or_default()
            .trim()
            .to_string()
    }
}

/// Whether `text` ends the pair: the done mark on a line of its own, backticks tolerated.
pub fn is_done(text: &str) -> bool {
    text.lines().any(|line| {
        line.trim()
            .trim_matches('`')
            .trim()
            .eq_ignore_ascii_case(DONE_MARK)
    })
}
