use super::*;

use crate::agent::subagent::{Child, Crew, Job, swarm_work, tag};
use crate::session::BgRecord;

const RESUMED: &str = "<system-reminder>The session you work for stopped while you were working and has now resumed. Your last tool calls may not have finished: check the state of what you were doing, then finish your task and end with your report as you were asked.</system-reminder>";

enum Paused {
    Reported(tools::Output),

    Child(Box<Child>),
}

impl Agent {
    pub fn resume_background(&mut self) -> usize {
        if !self.background_ready() || self.paused.is_empty() {
            return 0;
        }
        let paused = std::mem::take(&mut self.paused);
        let mut names = Vec::new();
        let recovery = budget::Budget::new(self.settings.budget);
        for (id, record) in paused {
            names.push(format!("task {id} (“{}”)", record.label));
            self.resume_task(id, record, &recovery);
        }
        self.note_for_next_prompt(format!(
            "Background work you started was paused when this session stopped and goes on now: {}. Each report arrives as a reminder when it ends.",
            names.join(", ")
        ));
        names.len()
    }

    pub(in crate::agent) fn restart_swarm(&mut self, record: BgRecord) -> Result<u32> {
        if !self.background_ready() {
            bail!("This session isn't taking background work.");
        }
        if record.items.is_empty()
            || record.logs.len() != record.items.len()
            || record.sent.len() != record.items.len()
        {
            bail!("The swarm's recovery record is incomplete.");
        }
        let recovery = budget::Budget::new(self.settings.budget);
        let paused = self.paused_members(&record).collect::<Result<Vec<_>>>()?;
        admit(&recovery, &paused)?;
        let id = self.ctx.tasks.borrow_mut().reserve_id();
        self.launch_recovered(id, record, paused, Ok(&recovery));
        Ok(id)
    }

    fn paused_members(&self, record: &BgRecord) -> impl Iterator<Item = Result<Paused>> {
        record.logs.iter().enumerate().map(move |(n, log)| {
            let swarm = !record.items.is_empty();
            let label = if swarm {
                format!("{} #{}", record.label, n + 1)
            } else {
                record.label.clone()
            };
            let sent = record.sent.get(n).map(String::as_str).unwrap_or_default();
            self.paused_child(log, &label, sent)
                .map_err(|e| anyhow!("{label}: {e:#}"))
        })
    }

    fn resume_task(&mut self, id: u32, record: BgRecord, recovery: &budget::Budget) {
        let paused: Vec<_> = self
            .paused_members(&record)
            .map(|member| {
                member.unwrap_or_else(|e| {
                    Paused::Reported(tools::Output::error(format!(
                        "Could not go on after the session resumed: {e:#}"
                    )))
                })
            })
            .collect();
        let admission = admit(recovery, &paused).map(|()| recovery);
        self.launch_recovered(id, record, paused, admission);
    }

    fn launch_recovered(
        &mut self,
        id: u32,
        record: BgRecord,
        paused: Vec<Paused>,
        admission: Result<&budget::Budget, budget::BudgetExhausted>,
    ) {
        let mut jobs: Vec<Job> = Vec::new();
        let mut reported = 0;
        for paused in paused {
            match (paused, admission) {
                (Paused::Child(mut child), Ok(recovery)) => {
                    child.agent.budget = Some(recovery.clone());
                    jobs.push(Ok(*child));
                }
                (Paused::Child(_), Err(reason)) => {
                    reported += 1;
                    jobs.push(Err(tools::Output::error(format!(
                        "Could not resume this subagent because {reason}."
                    ))));
                }
                (Paused::Reported(output), _) => {
                    reported += 1;
                    jobs.push(Err(output));
                }
            }
        }
        let routes: Vec<(Route, Steer)> = jobs
            .iter()
            .filter_map(|job| {
                job.as_ref()
                    .ok()
                    .map(|child| (child.route.clone(), child.agent.controls.steer.clone()))
            })
            .collect();
        let steers = routes.iter().map(|(_, steer)| steer.clone()).collect();
        let ctx = self.ctx.clone();
        let (work, partial): (BgWork, _) = if !record.items.is_empty() {
            let crew = Crew::new(jobs, self.swarm_parallel.get(), ctx.clone());
            let (work, partial) =
                swarm_work(crew, ctx, record.clone(), self.controls.background.clone());
            (work, Some(partial))
        } else {
            let job = jobs
                .into_iter()
                .next()
                .unwrap_or_else(|| Err(tools::Output::error("Its log is gone.")));
            let work = Box::pin(async move {
                let done = tag(0, job, ctx).await;
                (done.output, done.stats.unwrap_or_default())
            });
            (work, None)
        };
        self.launch_as(
            id,
            BgStart {
                label: record.label.clone(),
                members: record.logs.len().max(1),
                logs: record.logs.clone(),
                sent: record.sent.clone(),
                items: record.items.clone(),
                steers,
                started: false,
                since: Instant::now(),
                partial,
            },
            work,
        );
        if let Some(task) = self.controls.background.borrow_mut().tasks.get_mut(&id) {
            task.finished_members = reported;
        }
        for (route, steer) in routes {
            route.detach(&self.controls.background, id, Some(steer));
        }
    }

    fn paused_child(&self, log: &str, label: &str, sent: &str) -> Result<Paused> {
        if log.is_empty() {
            bail!("it never started");
        }
        let path = self.session.dir.join(log);
        let got = was_sent(&path, sent);
        let (session, report) = Session::resume(&path)?;
        let context = report.loaded.context;
        let messages = report.loaded.messages;
        if got
            && let Some(last) = messages.last()
            && last["role"] == "assistant"
            && last["tool_calls"].as_array().is_none_or(Vec::is_empty)
            && let Some(text) = last["content"].as_str().filter(|t| !t.trim().is_empty())
        {
            return Ok(Paused::Reported(tools::Output::ok(text)));
        }
        let route = Route::default();
        let len = messages.len();
        let mut agent = self.child_agent(
            session,
            Rc::new(messages),
            self.child_tools(),
            label,
            None,
            &route,
            context,
            len,
        );

        if report.loaded.worker_override {
            agent.restore_child_choice(&report.loaded.choice)?;
        }
        agent.recover()?;
        agent.interrupted = false;
        Ok(Paused::Child(Box::new(Child {
            agent,
            sent: if got {
                RESUMED.to_string()
            } else {
                sent.to_string()
            },
            route,
        })))
    }
}

fn admit(recovery: &budget::Budget, paused: &[Paused]) -> Result<(), budget::BudgetExhausted> {
    let children = paused
        .iter()
        .filter(|p| matches!(p, Paused::Child(_)))
        .count();
    recovery.admit_subagents(children)
}

fn was_sent(log: &Path, sent: &str) -> bool {
    if sent.is_empty() {
        return false;
    }
    std::fs::read(log).is_ok_and(|bytes| {
        String::from_utf8_lossy(&bytes)
            .lines()
            .filter(|line| line.contains("\"type\":\"message\""))
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .any(|entry| {
                let message = &entry["message"];
                entry["type"] == "message"
                    && message["role"] == "user"
                    && message["content"]
                        .as_str()
                        .is_some_and(|text| text.ends_with(sent))
            })
    })
}
