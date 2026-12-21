use super::super::*;


pub type Sink = Rc<dyn Fn(Event)>;

pub enum Event {
    Text(String),
    Reasoning(String),
    Retry {
        attempt: u32,
        wait: Duration,
        reason: String,
    },


    Discard {
        reason: String,
    },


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


    ToolDelta(usize),

    Usage(Usage),
    Todos(Vec<Todo>),
    Ask(Question),
    Notice(String),

    PairTurn {
        role: Role,
        model: String,
        effort: String,
        what: String,
    },


    Swarm {
        id: String,
        description: String,
        items: Vec<String>,
    },

    Started,

    Finished {
        is_error: bool,
    },


    Detached,


    Sub {
        label: String,
        slot: Option<Slot>,
        event: Box<Event>,
    },
}


#[derive(Clone, Debug, PartialEq)]
pub struct Slot {
    pub swarm: String,
    pub index: usize,
}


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


#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub label: String,
    pub url: String,
}


pub type Steered = (String, Vec<Image>);
