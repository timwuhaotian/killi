use std::collections::VecDeque;
use std::pin::Pin;
use std::task::{Context as TaskContext, Poll};

use super::*;

use crate::agent::background::Steer;

pub(in crate::agent) struct Child {
    pub(in crate::agent) agent: Agent,
    pub(in crate::agent) sent: String,
    pub(in crate::agent) route: Route,
}

pub(in crate::agent) type Job = std::result::Result<Child, tools::Output>;

pub(in crate::agent) struct ChildDone {
    pub(in crate::agent) index: usize,
    pub(in crate::agent) output: tools::Output,
    pub(in crate::agent) stats: Option<Stats>,
    pub(in crate::agent) limited: Option<ErrorKind>,
}

pub(in crate::agent) struct Children {
    pub(in crate::agent) outputs: Vec<tools::Output>,
    pub(in crate::agent) unrun: Vec<usize>,
}

pub(in crate::agent) struct Tagged {
    pub(in crate::agent) index: usize,
    fut: Pin<Box<dyn Future<Output = ChildDone>>>,
}

impl Future for Tagged {
    type Output = ChildDone;

    fn poll(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<ChildDone> {
        self.fut.as_mut().poll(cx)
    }
}

pub(in crate::agent) enum Unfinished {
    Started(Tagged),
    Waiting(Box<Job>),
}

pub(in crate::agent) struct Meta {
    pub(in crate::agent) route: Route,
    pub(in crate::agent) steer: Rc<RefCell<VecDeque<Steered>>>,

    pub(in crate::agent) log: String,

    pub(in crate::agent) sent: String,
}

pub(in crate::agent) type Results = Rc<RefCell<Vec<Option<tools::Output>>>>;

pub(in crate::agent) struct Crew {
    pending: VecDeque<(usize, Job)>,
    running: FuturesUnordered<Tagged>,
    limit: usize,
    limited: Option<(usize, ErrorKind)>,
    outputs: Results,
    pub(in crate::agent) meta: Vec<Option<Meta>>,

    parent: Rc<tools::Context>,
}

impl Crew {
    pub(in crate::agent) fn new(jobs: Vec<Job>, limit: usize, parent: Rc<tools::Context>) -> Self {
        let meta = jobs
            .iter()
            .map(|job| {
                job.as_ref().ok().map(|child| Meta {
                    route: child.route.clone(),
                    steer: child.agent.controls.steer.clone(),
                    log: log_name(&child.agent),
                    sent: child.sent.clone(),
                })
            })
            .collect();
        let mut crew = Self {
            outputs: Rc::new(RefCell::new((0..jobs.len()).map(|_| None).collect())),
            pending: jobs.into_iter().enumerate().collect(),
            running: FuturesUnordered::new(),
            limit: limit.max(1),
            limited: None,
            meta,
            parent,
        };
        while crew.running.len() < crew.limit && crew.start_next() {}
        crew
    }

    fn start_next(&mut self) -> bool {
        let Some((index, job)) = self.pending.pop_front() else {
            return false;
        };
        self.running.push(tag(index, job, self.parent.clone()));
        true
    }

    pub(in crate::agent) async fn next(&mut self) -> Option<ChildDone> {
        let done = self.running.next().await?;
        if self.limited.is_none()
            && let Some(kind) = done.limited
        {
            self.limited = Some((done.index, kind));
        }
        if self.limited.is_none() {
            self.start_next();
        }
        Some(done)
    }

    pub(in crate::agent) fn done(&self) -> usize {
        self.outputs.borrow().iter().flatten().count()
    }

    pub(in crate::agent) fn results(&self) -> Results {
        self.outputs.clone()
    }

    pub(in crate::agent) fn store(&mut self, index: usize, output: tools::Output) {
        if let Some(slot) = self.outputs.borrow_mut().get_mut(index) {
            *slot = Some(output);
        }
    }

    pub(in crate::agent) fn finish(self) -> Children {
        let mut outputs = self.outputs.take();
        let mut unrun = Vec::new();
        if let Some((hit, kind)) = self.limited {
            let note = not_run_note(hit, kind);
            for (index, slot) in outputs.iter_mut().enumerate() {
                if slot.is_none() {
                    unrun.push(index);
                    *slot = Some(tools::Output::error(note.clone()));
                }
            }
        }
        Children {
            outputs: outputs
                .into_iter()
                .map(|output| output.unwrap_or_else(|| tools::Output::error("No result.")))
                .collect(),
            unrun,
        }
    }

    pub(in crate::agent) fn split(self) -> (Vec<Option<tools::Output>>, Vec<(usize, Unfinished)>) {
        let mut unfinished: Vec<(usize, Unfinished)> = self
            .running
            .into_iter()
            .map(|tagged| (tagged.index, Unfinished::Started(tagged)))
            .collect();
        unfinished.extend(
            self.pending
                .into_iter()
                .map(|(index, job)| (index, Unfinished::Waiting(Box::new(job)))),
        );
        unfinished.sort_by_key(|(index, _)| *index);
        (self.outputs.take(), unfinished)
    }

    pub(in crate::agent) fn live_steers(&self) -> Vec<Steer> {
        let running = self.running.iter().map(|tagged| tagged.index);
        let waiting = self.pending.iter().map(|(index, _)| *index);
        running
            .chain(waiting)
            .filter_map(|index| {
                self.meta
                    .get(index)
                    .and_then(Option::as_ref)
                    .map(|meta| meta.steer.clone())
            })
            .collect()
    }
}

struct Running(Agent);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.count_cut_off();
        self.0.route.spent(&self.0.stats);
    }
}

pub(in crate::agent) fn tag(index: usize, job: Job, parent: Rc<tools::Context>) -> Tagged {
    Tagged {
        index,
        fut: Box::pin(run_child(index, job, parent)),
    }
}

pub(in crate::agent) fn add_stats(total: &mut Stats, stats: &Stats) {
    total.usage.prompt += stats.usage.prompt;
    total.usage.cached += stats.usage.cached;
    total.usage.completion += stats.usage.completion;
    total.usage.reasoning += stats.usage.reasoning;
    total.requests += stats.requests;
    total.tool_calls += stats.tool_calls;
}

async fn run_child(index: usize, job: Job, parent: Rc<tools::Context>) -> ChildDone {
    let Child { agent, sent, .. } = match job {
        Ok(child) => child,
        Err(output) => {
            return ChildDone {
                index,
                output,
                stats: None,
                limited: None,
            };
        }
    };
    let mut running = Running(agent);
    let agent = &mut running.0;
    (agent.sink)(Event::Started);
    let limit = agent.settings.subagent_timeout;
    let ran = if limit.is_zero() {
        Some(agent.run(&sent, &[]).await)
    } else {
        tokio::time::timeout(limit, agent.run(&sent, &[]))
            .await
            .ok()
    };
    let (mut output, limited) = match ran {
        None => (
            tools::Output::error(format!(
                "The subagent timed out after {:?} ({} requests, {} tool calls) with no report. It may have performed work or caused side effects; inspect its log {} before retrying, and run it again on a narrower task or at a lower /effort.",
                limit,
                agent.stats.requests,
                agent.stats.tool_calls,
                log_name(agent),
            )),
            None,
        ),
        Some(Ok((text, Stop::MaxTokens))) if !text.trim().is_empty() => (
            tools::Output::error(format!(
                "The subagent's report was truncated (MaxTokens). Partial report:\n{text}"
            )),
            None,
        ),
        Some(Ok((text, Stop::StepLimit))) if !text.trim().is_empty() => (
            tools::Output::ok(format!("{text}\n\n(stopped at the step limit)")),
            None,
        ),
        Some(Ok((text, stop))) if !text.trim().is_empty() && stop != Stop::RepeatBreaker => {
            (tools::Output::ok(text), None)
        }
        Some(Ok((_, stop))) => (
            tools::Output::error(format!(
                "The subagent stopped without a final report ({stop:?})."
            )),
            None,
        ),
        Some(Err(e)) => (
            tools::Output::error(format!("The subagent failed: {e:#}")),
            provider_limit(&e),
        ),
    };
    if !Rc::ptr_eq(&agent.ctx, &parent) {
        let adopted = parent
            .tasks
            .borrow_mut()
            .adopt(&mut agent.ctx.tasks.borrow_mut());
        if !adopted.is_empty() {
            let list: Vec<String> = adopted
                .iter()
                .map(|(id, command)| format!("task {id} `{command}`"))
                .collect();
            output.text.push_str(&format!(
                "\n[It left running, now your background tasks: {}. task_output reads them, task_stop ends them.]",
                list.join(", ")
            ));
        }
    }
    (agent.sink)(Event::Finished {
        is_error: output.is_error,
    });

    ChildDone {
        index,
        output,
        stats: Some(std::mem::take(&mut agent.stats)),
        limited,
    }
}
