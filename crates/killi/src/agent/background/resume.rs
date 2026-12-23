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

    fn resume_task(&mut self, id: u32, record: BgRecord, recovery: &budget::Budget) {
        let swarm = !record.items.is_empty();
        let mut paused = Vec::new();
        for (n, log) in record.logs.iter().enumerate() {
            let label = if swarm {
                format!("{} #{}", record.label, n + 1)
            } else {
                record.label.clone()
            };
            let sent = record.sent.get(n).map(String::as_str).unwrap_or_default();
            paused.push(self.paused_child(log, &label, sent));
        }
        let children = paused
            .iter()
            .filter(|paused| matches!(paused, Ok(Paused::Child(_))))
            .count();
        let admission = recovery.admit_subagents(children);
        let mut jobs: Vec<Job> = Vec::new();
        let mut reported = 0;
        for paused in paused {
            match paused {
                Ok(Paused::Child(mut child)) if admission.is_ok() => {
                    child.agent.budget = Some(recovery.clone());
                    jobs.push(Ok(*child));
                }
                Ok(Paused::Child(_)) => {
                    reported += 1;
                    let reason = admission.expect_err("admission failed");
                    jobs.push(Err(tools::Output::error(format!(
                        "Could not resume this subagent because {reason}."
                    ))));
                }
                Ok(Paused::Reported(output)) => {
                    reported += 1;
                    jobs.push(Err(output));
                }
                Err(e) => {
                    reported += 1;
                    jobs.push(Err(tools::Output::error(format!(
                        "Could not go on after the session resumed: {e:#}"
                    ))));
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
        let (work, partial): (BgWork, _) = if swarm {
            let crew = Crew::new(jobs, self.swarm_parallel.get(), ctx.clone());
            let (work, partial) = swarm_work(crew, ctx, record.items.clone(), record.logs.clone());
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
