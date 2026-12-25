use super::*;
use crate::config::CompactAt;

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
        name: String,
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

    Advice {
        stage: &'static str,
        alias: String,
        text: String,
        took: Duration,
    },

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

#[derive(Clone, Default)]
pub struct Controls {
    pub steer: Rc<RefCell<VecDeque<Steered>>>,
    pub plan: Rc<Cell<bool>>,

    pub swarm: Rc<Cell<bool>>,

    pub verbosity: Rc<Cell<crate::verbosity::Verbosity>>,

    pub skydive: Rc<Cell<Option<i32>>>,

    pub mode: Rc<Cell<crate::mode::Mode>>,

    pub goal: Rc<RefCell<Option<crate::goal::Goal>>>,

    pub interactive: bool,

    pub aside: Rc<RefCell<Aside>>,

    pub here: Option<Rc<live::Here>>,

    pub peer_notes: Rc<RefCell<VecDeque<String>>>,

    pub background: Rc<RefCell<Background>>,
}

#[derive(Clone, Default)]
pub struct Aside {
    pub(super) client: Option<Rc<Client>>,
    pub(super) backup: Option<Rc<Client>>,
    pub(super) tools: Rc<Vec<Value>>,
    pub(super) settings: Option<Rc<Settings>>,
    pub(super) messages: Weak<Vec<Value>>,

    pub(super) ctx: Weak<tools::Context>,
    pub(super) cache_key: String,
}

impl Aside {
    pub fn ask(&self, question: &str) -> impl Future<Output = Result<(String, Usage)>> + 'static {
        self.ask_with(BTW_NOTE, question)
    }

    pub fn ask_with(
        &self,
        note: &str,
        question: &str,
    ) -> impl Future<Output = Result<(String, Usage)>> + 'static {
        let answer = self.side(note, question, self.waiting().as_deref());
        async move {
            let (text, usage) = answer.await?;
            Ok((
                if text.trim().is_empty() {
                    "(No answer: the model tried to use tools.)".to_string()
                } else {
                    text
                },
                usage,
            ))
        }
    }

    pub fn recap(&self) -> impl Future<Output = Result<(String, Usage)>> + 'static {
        let answer = self.side(RECAP_NOTE, "", None);
        async move {
            let (text, usage) = answer.await?;
            let text = fit_recap(&text);
            if text.is_empty() {
                bail!("the model sent no recap");
            }
            Ok((text, usage))
        }
    }

    pub fn suggest(&self, typed: &str) -> impl Future<Output = Result<String>> + 'static {
        let typed = typed.to_string();
        let answer = if typed.is_empty() {
            self.side(SUGGEST_NOTE, "", None)
        } else {
            self.side(COMPLETE_NOTE, &format!("<draft>\n{typed}\n</draft>"), None)
        };
        async move {
            let (text, _) = answer.await?;
            if typed.is_empty() {
                let text = fit_suggestion(&text);
                if text.is_empty() {
                    bail!("the model sent no suggestion");
                }
                return Ok(text);
            }
            match fit_completion(&typed, &text) {
                Some(more) => Ok(typed + &more),
                None => bail!("the model sent no continuation of the draft"),
            }
        }
    }

    pub fn waiting(&self) -> Option<String> {
        self.ctx
            .upgrade()
            .and_then(|ctx| ctx.running.borrow().describe())
    }

    fn side(
        &self,
        note: &str,
        question: &str,
        running: Option<&str>,
    ) -> impl Future<Output = Result<(String, Usage)>> + 'static + use<> {
        let request = self
            .messages
            .upgrade()
            .map(|history| side_request(&history, note, question, running));
        let (client, tools, cache_key) = (
            self.client.clone(),
            self.tools.clone(),
            self.cache_key.clone(),
        );
        async move {
            let (Some(client), Some(request)) = (client, request) else {
                bail!("there is no conversation to ask about yet")
            };
            let reply = client
                .complete(&request, &tools, &cache_key, &mut |_| {})
                .await?;
            Ok((reply.text, reply.usage))
        }
    }
}

pub(super) fn fit_recap(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= RECAP_MAX {
        return text;
    }
    let ends = |i: usize| {
        matches!(chars[i], '.' | '!' | '?' | '。' | '！' | '？')
            && chars.get(i + 1).is_none_or(|c| *c == ' ' || !c.is_ascii())
    };
    if let Some(end) = (0..RECAP_MAX).rev().find(|&i| ends(i)) {
        return chars[..=end].iter().collect();
    }
    let cut: String = chars[..RECAP_MAX - 1].iter().collect();
    format!("{}…", cut.trim_end())
}

pub(super) fn fit_suggestion(text: &str) -> String {
    let line = text.lines().next().unwrap_or("").trim();
    let line = line.trim_matches(['"', '\'', '“', '”', '‘', '’', '「', '」']);
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    cut_at_word(&line, SUGGEST_MAX)
}

fn cut_at_word(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.to_string();
    }
    let cut: String = chars[..max].iter().collect();
    match cut.trim_start().rfind(char::is_whitespace) {
        Some(word) if word > 0 => {
            let lead = cut.len() - cut.trim_start().len();
            cut[..lead + word].trim_end().to_string()
        }
        _ => cut,
    }
}

pub(super) fn fit_completion(typed: &str, reply: &str) -> Option<String> {
    let reply = reply.lines().find(|l| !l.trim().is_empty())?;
    let last = typed.rsplit('\n').next().unwrap_or("").trim_start();
    let reply = reply.trim_start();
    let reply = if last.starts_with(['"', '\'']) {
        reply
    } else {
        reply.trim_start_matches(['"', '\'', '“', '‘', '「'])
    };
    let rest = reply.strip_prefix(last)?.trim_end();
    let rest = rest.trim_end_matches(['"', '“', '”', '’', '」']);
    let rest = if typed.ends_with(char::is_whitespace) {
        rest.trim_start()
    } else {
        rest
    };

    let lead = if rest.starts_with(char::is_whitespace) {
        " "
    } else {
        ""
    };
    let words = rest.split_whitespace().collect::<Vec<_>>().join(" ");
    let more = cut_at_word(&format!("{lead}{words}"), COMPLETE_MAX);
    (!more.trim().is_empty()).then_some(more)
}

pub(super) fn side_request(
    history: &[Value],
    note: &str,
    question: &str,
    running: Option<&str>,
) -> Vec<Value> {
    let mut request = history.to_vec();
    for id in unanswered(history) {
        request.push(
            json!({"role": "tool", "tool_call_id": id, "content": "Still running; no result yet."}),
        );
    }
    let running = running
        .map(|r| format!("<system-reminder>Waiting on right now:\n{r}</system-reminder>\n\n"))
        .unwrap_or_default();
    request.push(
        json!({"role": "user", "content": format!("{note}\n\n{running}{question}").trim_end()}),
    );
    request
}

pub(super) fn model_note(client: &Client) -> Option<String> {
    let model = &client.model;
    if model.model.is_empty() {
        return None;
    }
    let display = model
        .display_name
        .as_deref()
        .unwrap_or(model.alias.as_str());
    let display = if display.is_empty() {
        model.model.as_str()
    } else {
        display
    };
    Some(format!(
        "<system-reminder>Your model id is `{}` (display name `{}`) and your thinking effort is `{}`. Report exactly these when a skill asks for the model and effort.</system-reminder>",
        model.model,
        display,
        model.thinking.label()
    ))
}

pub(super) const MODEL_NOTE_START: &str = "<system-reminder>Your model id is";

pub(super) fn last_model_state(messages: &[Value]) -> Option<String> {
    messages
        .iter()
        .rev()
        .filter(|message| message["role"] == "user")
        .find_map(|message| {
            message["content"]
                .as_str()
                .filter(|text| text.starts_with(MODEL_NOTE_START))
                .map(String::from)
        })
}

pub(super) fn last_plan_state(messages: &[Value]) -> bool {
    messages
        .iter()
        .rev()
        .filter(|message| message["role"] == "user")
        .find_map(|message| {
            let text = message["content"].as_str()?;
            if text == plan::ON {
                Some(true)
            } else if text == plan::OFF {
                Some(false)
            } else {
                None
            }
        })
        .unwrap_or(false)
}

pub(super) fn unanswered(messages: &[Value]) -> Vec<String> {
    let Some(index) = messages.iter().rposition(|m| m["role"] == "assistant") else {
        return Vec::new();
    };
    let answered: HashSet<&str> = messages[index + 1..]
        .iter()
        .filter_map(|m| m["tool_call_id"].as_str())
        .collect();
    messages[index]["tool_calls"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["id"].as_str())
        .filter(|id| !answered.contains(id))
        .map(String::from)
        .collect()
}

#[derive(Clone, Default)]
pub struct Settings {
    pub compact_at: Option<CompactAt>,
    pub budget: budget::BudgetLimits,

    pub plan_allow: Vec<String>,

    pub swarm_parallel: usize,

    pub subagent_timeout: Duration,
    pub search: crate::tools::SearchSettings,
    pub skills: Skills,
    pub hooks: Rc<HooksConfig>,
    pub mcp: Rc<crate::mcp::Mcp>,

    pub instruction_files: Vec<std::path::PathBuf>,

    pub max_steps: Option<u32>,

    pub max_steps_interactive: Option<u32>,

    pub peer_task: bool,

    pub orchestrator: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Stop {
    #[default]
    Completed,
    MaxTokens,
    RepeatBreaker,

    StepLimit,
    Budget(budget::BudgetExhausted),
}

pub(super) struct PendingPrompt {
    pub(super) at: usize,
    pub(super) count: usize,
    pub(super) notes: Vec<String>,
}

#[derive(Default)]
pub(super) struct Repeat {
    pub(super) count: u32,
    pub(super) result: u64,

    pub(super) same: bool,

    pub(super) tail: String,
}

impl Repeat {
    pub(super) fn note(&mut self, result: u64, tail: &str) -> (u32, bool) {
        let same = self.count > 0 && self.result == result;
        self.count += 1;
        self.result = result;
        self.same = same;
        self.tail = tail.to_string();
        (self.count, same)
    }
}

#[derive(Default)]
pub struct Stats {
    pub requests: u32,
    pub tool_calls: u32,
    pub usage: Usage,

    pub first_prompt: Option<u64>,

    pub context: u64,
}

pub(super) struct PartialSwarm {
    pub(super) id: String,
    pub(super) items: Vec<String>,
    pub(super) results: Vec<Option<(String, bool)>>,
    pub(super) logs: Vec<String>,
}

#[cfg(test)]
pub(super) const RECAP_CHARS: usize = 100;

pub(super) const RECAP_MAX: usize = 160;

pub(super) const RECAP_NOTE: &str = "<system-reminder>The user is back at this session and wants a recap. Reply with the recap only: what they are after, what was done, and the latest result or what is left. Use their language, at most 100 characters, one or two plain sentences, no markdown. Don't call tools. This request and your reply won't be kept in the conversation.</system-reminder>";

pub(super) const SUGGEST_MAX: usize = 20;

pub(super) const SUGGEST_NOTE: &str = "<system-reminder>The user's turn is over. Suggest what they would ask next, written as the prompt they would type. Reply with that prompt only, in the user's language, at most 20 characters, one line, no quotes and no explanation. Don't call tools. This request and your reply won't be kept in the conversation.</system-reminder>";

pub(super) const COMPLETE_MAX: usize = 30;

pub(super) const COMPLETE_NOTE: &str = "<system-reminder>The user is typing their next prompt and paused; the draft so far is in <draft> tags. Don't answer it: guess how they go on. Reply with the draft's last line exactly as typed, continued by at most 30 characters in the same language. One line, no quotes and no explanation. Don't call tools. This request and your reply won't be kept in the conversation.</system-reminder>";

pub(super) const BTW_NOTE: &str = "<system-reminder>A side question from the user. Answer it briefly from what this conversation already shows. Don't call tools. The question and your answer won't be kept in the conversation.</system-reminder>";
