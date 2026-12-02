use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::future::Future;
use std::rc::{Rc, Weak};
use std::time::Duration;

use anyhow::{Result, bail};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::llm::{Client, Usage};
use crate::live;
use crate::tools;

use super::session::Settings;
use super::super::Role;

/// What the user can change while the agent works, and the conversation they can ask about.
#[derive(Clone, Default)]
pub struct Controls {
    /// Messages typed during a turn, sent at the next step.
    pub steer: Rc<RefCell<VecDeque<Steered>>>,
    pub plan: Rc<Cell<bool>>,
    /// Swarm mode: the agent is told to split its work across `agent_swarm` subagents.
    pub swarm: Rc<Cell<bool>>,
    /// How long the model's text to the user runs (`/verbosity`).
    pub verbosity: Rc<Cell<crate::verbosity::Verbosity>>,
    /// How the session uses subagents (`/mode`).
    pub mode: Rc<Cell<crate::mode::Mode>>,
    /// The session goal set with `/goal`, if any: the model is reminded of it, and
    /// ending the session waits until it is done or cleared.
    pub goal: Rc<RefCell<Option<String>>>,
    /// Whether someone can answer questions; headless runs and subagents can't.
    pub interactive: bool,
    /// The conversation as it stands, for /btw while the agent works.
    pub aside: Rc<RefCell<Aside>>,
    /// Where this session works among the live ones, so the model hears about the others in
    /// its tree; none for subagents and with `[agent] peers = false`.
    pub here: Option<Rc<live::Here>>,
    /// Messages from other sessions, as reminders, for the model's next step or prompt.
    pub peer_notes: Rc<RefCell<VecDeque<String>>>,
    /// Subagents running beside the conversation; the terminal polls them.
    pub background: Rc<RefCell<Background>>,
}

/// What a side question needs: the model, the tools (sent unchanged so the cached prefix
/// hits) and the conversation. It holds the history weakly, so appending to it never copies it.
/// A task another session sent needs the same, plus the settings it runs under and the backup
/// model it falls back on.
#[derive(Clone, Default)]
pub struct Aside {
    pub(super) client: Option<Rc<Client>>,
    pub(super) backup: Option<Rc<Client>>,
    pub(super) tools: Rc<Vec<Value>>,
    pub(super) settings: Option<Rc<Settings>>,
    pub(super) messages: Weak<Vec<Value>>,
    /// What the tools are waiting on, for the question to mention.
    pub(super) ctx: Weak<tools::Context>,
    pub(super) cache_key: String,
}

impl Aside {
    /// Asks `question` about the conversation so far without adding to it. The answer and the
    /// request's usage come back; tool calls in the reply are ignored.
    pub fn ask(&self, question: &str) -> impl Future<Output = Result<(String, Usage)>> + 'static {
        self.ask_with(BTW_NOTE, question)
    }

    /// Like `ask`, under another note: for a question from another session.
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

    /// A recap of the conversation so far, cut to `RECAP_CHARS`, asked the same way as a side
    /// question so it adds nothing to the conversation and the cached prefix still hits.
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

    /// What the prompt `typed` so far could become, as the whole prompt: for an empty one, what
    /// the user might ask next, in one short line; else `typed` continued by a few words. Asked
    /// the same way as a side question, so it adds nothing to the conversation.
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

    /// What the calls in flight are waiting on, as `/btw` is told it.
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

/// A recap on one line of whitespace-collapsed text, at most `RECAP_MAX` characters. Models
/// overshoot the `RECAP_CHARS` they are asked for, so the hard limit leaves room, and a recap
/// beyond it keeps the sentences that fit whole; only when not even the first fits is it cut
/// with an ellipsis.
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

/// A suggestion as one line of at most `SUGGEST_MAX` characters: the model's first line,
/// without the quotes it may put around it, cut where the limit falls — at a word's end, so
/// no word is left half-spelled.
pub(super) fn fit_suggestion(text: &str) -> String {
    let line = text.lines().next().unwrap_or("").trim();
    let line = line.trim_matches(['"', '\'', '“', '”', '‘', '’', '「', '」']);
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    cut_at_word(&line, SUGGEST_MAX)
}

/// `text` cut to at most `max` characters, at a word's end where one falls within them.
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

/// What follows `typed` in the model's `reply` to `COMPLETE_NOTE`, at most `COMPLETE_MAX`
/// characters on one line; none when the reply doesn't continue the draft. The reply is the
/// draft's last line continued, which says whether the next word is new or ends the half-typed
/// one; a reply that changes that line is a different prompt, not a continuation, and is dropped.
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
    // Whitespace collapsed, a lead space kept: it says the next word is a new one.
    let lead = if rest.starts_with(char::is_whitespace) {
        " "
    } else {
        ""
    };
    let words = rest.split_whitespace().collect::<Vec<_>>().join(" ");
    let more = cut_at_word(&format!("{lead}{words}"), COMPLETE_MAX);
    (!more.trim().is_empty()).then_some(more)
}

/// The history with a side question at the end. Tool calls still running get a placeholder
/// result first, as providers reject a question between a call and its result; `running` says
/// what they are waiting on and for how long, so "is it stuck?" has facts to go on.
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

/// Length `RECAP_NOTE` asks the model to keep a recap to, in characters.
#[cfg(test)]
pub(super) const RECAP_CHARS: usize = 100;

/// Longest recap shown, in characters; see `fit_recap`.
pub(super) const RECAP_MAX: usize = 160;

pub(super) const RECAP_NOTE: &str = "<system-reminder>The user is back at this session and wants a recap. Reply with the recap only: what they are after, what was done, and the latest result or what is left. Use their language, at most 100 characters, one or two plain sentences, no markdown. Don't call tools. This request and your reply won't be kept in the conversation.</system-reminder>";

/// Longest suggestion shown, in characters; see `fit_suggestion`.
pub(super) const SUGGEST_MAX: usize = 20;

pub(super) const SUGGEST_NOTE: &str = "<system-reminder>The user's turn is over. Suggest what they would ask next, written as the prompt they would type. Reply with that prompt only, in the user's language, at most 20 characters, one line, no quotes and no explanation. Don't call tools. This request and your reply won't be kept in the conversation.</system-reminder>";

/// Longest continuation of a draft shown, in characters; see `fit_completion`.
pub(super) const COMPLETE_MAX: usize = 30;

pub(super) const COMPLETE_NOTE: &str = "<system-reminder>The user is typing their next prompt and paused; the draft so far is in <draft> tags. Don't answer it: guess how they go on. Reply with the draft's last line exactly as typed, continued by at most 30 characters in the same language. One line, no quotes and no explanation. Don't call tools. This request and your reply won't be kept in the conversation.</system-reminder>";

pub(super) const BTW_NOTE: &str = "<system-reminder>A side question from the user. Answer it briefly from what this conversation already shows. Don't call tools. The question and your answer won't be kept in the conversation.</system-reminder>";
