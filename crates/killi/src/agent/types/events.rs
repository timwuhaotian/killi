use super::super::*;

/// Receives everything the agent does, for a terminal to show.
pub type Sink = Rc<dyn Fn(Event)>;

pub enum Event {
    Text(String),
    Reasoning(String),
    Retry {
        attempt: u32,
        wait: Duration,
        reason: String,
    },
    /// The request's last attempt failed after it streamed part of a reply: what it streamed
    /// is not the answer. The backup answers next, or the request fails; `reason` says which.
    Discard {
        reason: String,
    },
    /// The reply streamed so far is in the history now: a later retry or discard takes back
    /// only what streams after this, such as the continuation of a reply cut off at the
    /// output token limit.
    Settled,
    ToolStart {
        id: String,
        summary: String,
    },
    ToolEnd {
        id: String,
        is_error: bool,
        brief: String,
        display: Option<String>,
        output: String,
    },
    /// Bytes of tool-call arguments streamed by the request in flight: feed for a live
    /// output estimate, nothing to show.
    ToolDelta(usize),
    /// After each request: that request's usage, and the context it used.
    Usage(Usage),
    Todos(Vec<Todo>),
    Ask(Question),
    Notice(String),
    /// A pair role begins its turn.
    PairTurn {
        role: Role,
        model: String,
        effort: String,
        what: String,
    },
    /// An `agent_swarm` call began: its tool call id, its description, and each subagent's item
    /// in order. Subagents are told apart from the call's other work by their `Slot`.
    Swarm {
        id: String,
        description: String,
        items: Vec<String>,
    },
    /// A subagent began its work. Only seen inside `Sub`.
    Started,
    /// A subagent ended, and whether it failed. Only seen inside `Sub`.
    Finished {
        is_error: bool,
    },
    /// A subagent moved to the background: its events go to the session's registry from
    /// now on. Only seen inside `Sub`.
    Detached,
    /// Something a subagent did, labeled with its description, and where it sits in an
    /// `agent_swarm` call when it belongs to one.
    Sub {
        label: String,
        slot: Option<Slot>,
        event: Box<Event>,
    },
}

/// A subagent's place in an `agent_swarm` call: the call's tool id and its item's index.
#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub swarm: String,
    pub index: usize,
}

/// A question for the user. `plan` marks a plan waiting for approval.
pub struct Question {
    pub text: String,
    pub options: Vec<String>,
    pub plan: bool,
    pub reply: oneshot::Sender<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Todo {
    pub content: String,
    pub status: String,
}

/// An image pasted into a prompt: the `[Image #N]` placeholder that stands for it in the
/// text, and the image as a data URL.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub label: String,
    pub url: String,
}

/// A message typed during a turn, with the images pasted into it.
pub type Steered = (String, Vec<Image>);
