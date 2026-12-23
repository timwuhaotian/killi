use tokio::sync::{mpsc, oneshot};

use super::super::*;
use crate::agent::Aside;

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_peer_task(
    view: Rc<RefCell<live::TaskView>>,
    number: usize,
    prompt: String,
    aside: Rc<RefCell<Aside>>,
    here: Option<Rc<live::Here>>,
    watchers: Rc<RefCell<Vec<mpsc::UnboundedSender<String>>>>,
    cancel: oneshot::Receiver<()>,
    timeout: Duration,
) -> String {
    let id = view.borrow().id.clone();
    {
        let mut view = view.borrow_mut();
        view.state = live::TaskState::Working;
        view.since = live::now();
    }
    let built = {
        let aside = aside.borrow();
        let sink = Rc::new(task_sink(watchers, view.clone()));
        crate::agent::task_agent(&aside, here, sink, number)
    };
    let mut agent = match built {
        Ok(agent) => agent,
        Err(e) => {
            let mut view = view.borrow_mut();
            view.state = live::TaskState::Failed;
            view.message = Some(format!("{e:#}"));
            return id;
        }
    };
    agent.begin_budget();
    let asked = crate::agent::subagent_prompt(&prompt);
    let outcome = tokio::select! {
        result = agent.run(&asked, &[]) => match result {
            Ok((text, stop)) if !text.trim().is_empty() && stop != Stop::RepeatBreaker => Ok((text, stop)),
            Ok((_, stop)) => Err(format!("its agent stopped without a final report ({stop:?}).")),
            Err(e) => Err(format!("its agent failed: {e:#}")),
        },
        _ = cancel => Err("canceled".to_string()),
        _ = tokio::time::sleep(timeout) => {
            Err(format!("it didn't finish within {}s", timeout.as_secs()))
        }
    };

    agent.stop_tasks();
    agent.session_end("peer task").await;
    let mut view = view.borrow_mut();
    view.log = Some(agent.session.log_path.clone());
    match outcome {
        Ok((text, stop)) => {
            let (state, message, report) = ended_with(text, stop);
            view.state = state;
            view.report = Some(report);
            view.message = message;
        }
        Err(why) => {
            let canceled = why == "canceled";
            view.state = if canceled {
                live::TaskState::Canceled
            } else {
                live::TaskState::Failed
            };

            if !canceled {
                view.message = Some(why);
            }
        }
    }
    id
}

pub(super) fn ended_with(text: String, stop: Stop) -> (live::TaskState, Option<String>, String) {
    let (state, message) = outcome_of(&text);
    let (suffix, stopped) = match stop {
        Stop::StepLimit => (
            "(stopped at the step limit)".to_string(),
            "stopped at the step limit".to_string(),
        ),
        Stop::Budget(reason) => (
            format!("(stopped because {reason})"),
            format!("stopped because {reason}"),
        ),
        _ => return (state, message, text),
    };
    let state = match state {
        live::TaskState::InputRequired => state,
        _ => live::TaskState::Failed,
    };
    let message = match message {
        Some(why) => format!("{why} ({stopped})"),
        None => format!("it {stopped} before it finished"),
    };
    (state, Some(message), format!("{text}\n\n{suffix}"))
}

pub(super) fn outcome_of(text: &str) -> (live::TaskState, Option<String>) {
    let decoration = |c: char| c.is_whitespace() || matches!(c, '`' | '*' | '_' | '>' | '#');
    let last = text
        .lines()
        .rev()
        .map(|line| line.trim_matches(decoration))
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    let Some(rest) = last
        .get(..7)
        .filter(|label| label.eq_ignore_ascii_case("status:"))
        .map(|_| last[7..].trim_start_matches(decoration))
    else {
        return (live::TaskState::Completed, None);
    };
    let end = rest
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(rest.len());
    let word = rest[..end].to_ascii_lowercase();
    let why = rest[end..]
        .trim_start_matches(|c: char| {
            decoration(c) || matches!(c, ':' | '.' | ',' | '-' | '—' | '–')
        })
        .trim_end();
    let why = || {
        if why.is_empty() {
            format!("it reported `Status: {word}`")
        } else {
            why.to_string()
        }
    };
    match word.as_str() {
        "ready" => (live::TaskState::Completed, None),
        "blocked" | "waiting" => (live::TaskState::InputRequired, Some(why())),
        _ => (live::TaskState::Failed, Some(why())),
    }
}

fn task_sink(
    watchers: Rc<RefCell<Vec<mpsc::UnboundedSender<String>>>>,
    view: Rc<RefCell<live::TaskView>>,
) -> impl Fn(Event) + 'static {
    move |event| match event {
        Event::ToolStart { summary, .. } => {
            view.borrow_mut().message = Some(crate::llm::truncate(&summary, 200).to_string());
            send_event(&watchers, live::TaskState::Working, Some(&summary))
        }
        Event::Notice(text) => send_event(&watchers, live::TaskState::Working, Some(&text)),
        _ => {}
    }
}

fn send_event(
    watchers: &Rc<RefCell<Vec<mpsc::UnboundedSender<String>>>>,
    state: live::TaskState,
    message: Option<&str>,
) {
    let line = live::event_line(state, message);
    watchers
        .borrow_mut()
        .retain(|events| events.send(line.clone()).is_ok());
}
