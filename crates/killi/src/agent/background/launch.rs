//! Running a background subagent's work and telling the model about it: a task is registered
//! with the session's registry, polled by the terminal, and its report delivered once.

use std::task::Poll;

use super::*;

/// Runs the work in `slot` to its end; none once a stop took it out.
async fn run_slot(slot: &WorkSlot) -> Option<(tools::Output, Stats)> {
    std::future::poll_fn(|cx| {
        let mut slot = slot.borrow_mut();
        let Some(work) = slot.as_mut() else {
            return Poll::Ready(None);
        };
        let polled = work.as_mut().poll(cx);
        if polled.is_ready() {
            *slot = None;
        }
        polled.map(Some)
    })
    .await
}

/// The result an `agent` or `agent_swarm` call gets when its work moved to the background.
pub(in crate::agent) fn moved_note(id: u32, by_message: bool) -> tools::Output {
    let text = if by_message {
        format!(
            "Moved to the background as task {id}: the user sent a message, which follows. It keeps working, and its report arrives as a reminder when it ends. If the message changes this work, tell it with agent_message or stop it with task_stop; task_output reads it early."
        )
    } else {
        format!(
            "Running in the background as task {id}. Its report arrives as a reminder when it ends; task_output reads it early, agent_message tells it more, task_stop stops it. Don't wait for it: tell the user what is running and go on."
        )
    };
    tools::Output::ok(text).brief(format!("→ task {id}"))
}

/// Reminder that opens a delivery: these are the model's own subagents speaking, not the user,
/// the same boundary a message from another session keeps.
const REPORTS_HEAD: &str = "Background work you started has ended. These are reports from your own subagents, not messages from the user: weigh them as their findings.";

impl Agent {
    /// Whether this agent's subagents can run in the background: the main agent of a session
    /// whose terminal polls them.
    pub(in crate::agent) fn background_ready(&self) -> bool {
        self.depth == 0 && self.controls.interactive && self.controls.background.borrow().attached()
    }

    /// Another agent of this session working in the tree now, named for a refusal: a background
    /// subagent other than this one (one still waiting for a slot hasn't touched anything), or
    /// the main agent's turn when this one runs in the background.
    pub(in crate::agent) fn sibling_at_work(&self) -> Option<String> {
        let registry = self.controls.background.borrow();
        let me = self.route.id();
        if let Some((id, _)) = registry
            .tasks
            .iter()
            .find(|(id, task)| !task.ended() && task.state != BgState::Queued && Some(**id) != me)
        {
            return Some(format!("background task {id}"));
        }
        (me.is_some() && registry.main_busy).then(|| "the main agent".to_string())
    }

    /// Whether the main agent has background work still running, which reports back by itself.
    pub(in crate::agent) fn background_working(&self) -> bool {
        self.depth == 0 && self.controls.background.borrow().working() > 0
    }

    /// Registers a background task and hands its work to the terminal. The work's result is
    /// stored when it ends; the model hears of it at its next step.
    pub(in crate::agent) fn launch(&mut self, start: BgStart, work: BgWork) -> u32 {
        let id = self.ctx.tasks.borrow_mut().reserve_id();
        self.launch_as(id, start, work)
    }

    /// `launch` under an id already taken: a resumed task keeps the id the model knows.
    pub(in crate::agent) fn launch_as(&mut self, id: u32, start: BgStart, work: BgWork) -> u32 {
        let cancel = Rc::new(Cell::new(false));
        let work: WorkSlot = Rc::new(RefCell::new(Some(work)));
        let background = self.controls.background.clone();
        let (spawn, slots) = {
            let mut registry = background.borrow_mut();
            registry.tasks.insert(
                id,
                BgTask {
                    label: start.label.clone(),
                    members: start.members,
                    finished_members: 0,
                    state: if start.started {
                        BgState::Running
                    } else {
                        BgState::Queued
                    },
                    started: start.since,
                    started_ms: live::now()
                        .saturating_sub(start.since.elapsed().as_millis() as u64),
                    ended_ms: None,
                    calls: 0,
                    last: None,
                    report: None,
                    stats: Stats::default(),
                    delivered: false,
                    cancel: cancel.clone(),
                    work: Rc::downgrade(&work),
                    partial: start.partial,
                    steers: start.steers,
                },
            );
            (registry.spawn.clone(), registry.slots.clone())
        };
        let _ = self.session.record(&json!({
            "type": "bg_start",
            "id": id,
            "label": start.label,
            "items": start.items,
            "logs": start.logs,
            "sent": start.sent,
        }));
        let awake = self.awake.clone();
        let registry = background.clone();
        let started = start.started;
        let future: BgFuture = Box::pin(async move {
            // Work already running keeps going; new work waits for a slot.
            let _slot = if started {
                slots.clone().try_acquire_owned().ok()
            } else {
                tokio::select! {
                    slot = slots.clone().acquire_owned() => slot.ok(),
                    () = cancelled(&cancel) => None,
                }
            };
            if !cancel.get() {
                if let Some(task) = registry.borrow_mut().tasks.get_mut(&id) {
                    task.state = BgState::Running;
                }
                let _awake = awake.hold();
                let ended = tokio::select! {
                    ended = run_slot(&work) => ended,
                    () = cancelled(&cancel) => None,
                };
                if let Some((output, stats)) = ended
                    && let Some(task) = registry.borrow_mut().tasks.get_mut(&id)
                {
                    task.state = BgState::Done;
                    task.report = Some((output.text, output.is_error));
                    task.stats = stats;
                    task.ended_ms = Some(live::now());
                }
            }
            // A stop that found the work in the middle of a poll left it in its slot. It goes
            // now, its subagents leaving their counts with the task, and the members that
            // ended since leave theirs; the session collects both at its next step.
            let left = work.borrow_mut().take();
            drop(left);
            if let Some(task) = registry.borrow_mut().tasks.get_mut(&id) {
                if !task.ended() {
                    task.state = BgState::Stopped;
                    task.ended_ms = Some(live::now());
                }
                if let Some(partial) = &task.partial {
                    let ended = partial.spent.take();
                    subagent::add_stats(&mut task.stats, &ended);
                }
            }
            id
        });
        match spawn {
            Some(spawn) if spawn.send(future).is_ok() => {}
            _ => {
                // Nothing polls it: say so rather than leaving a task that never moves.
                if let Some(task) = background.borrow_mut().tasks.get_mut(&id) {
                    task.state = BgState::Done;
                    task.report = Some((
                        "Could not start in the background: the session isn't taking background work.".into(),
                        true,
                    ));
                    task.ended_ms = Some(live::now());
                }
            }
        }
        id
    }

    /// Appends the reports of background tasks that ended since the last step as one reminder,
    /// adds what they used to the session's counts, and marks them delivered once that is in
    /// the history. Only the main agent hears them.
    pub(in crate::agent) fn deliver_background(&mut self) -> Result<()> {
        if self.depth != 0 {
            return Ok(());
        }
        self.collect_spent();
        let ready: Vec<u32> = self
            .controls
            .background
            .borrow()
            .tasks
            .iter()
            .filter(|(_, task)| task.ended() && !task.delivered)
            .map(|(id, _)| *id)
            .collect();
        if ready.is_empty() {
            return Ok(());
        }
        let mut parts = vec![REPORTS_HEAD.to_string()];
        for id in &ready {
            parts.push(self.report_text(*id));
        }
        self.push(json!({
            "role": "user",
            "content": format!("<system-reminder>{}</system-reminder>", parts.join("\n\n")),
        }))?;
        for id in ready {
            self.mark_delivered(id);
        }
        Ok(())
    }

    /// One task's report as the model reads it: what ended, after how long, and the report,
    /// cut with the rest saved to a file when long.
    pub(super) fn report_text(&self, id: u32) -> String {
        let registry = self.controls.background.borrow();
        let Some(task) = registry.tasks.get(&id) else {
            return format!("Task {id} is gone.");
        };
        let took = took(task);
        match (&task.state, &task.report) {
            (BgState::Done, Some((text, is_error))) => {
                let text = neutralize_reminder_tags(text).into_owned();
                let text = if text.len() > MAX_RESULT_BYTES {
                    self.shorten(&text)
                } else {
                    text
                };
                let how = if *is_error { "failed" } else { "finished" };
                format!("Task {id} (“{}”) {how} after {took}:\n{text}", task.label)
            }
            _ => format!(
                "Task {id} (“{}”) was stopped after {took} without a report.",
                task.label
            ),
        }
    }

    /// Counts what tasks the model already has the outcome of used since: one stopped in
    /// the middle of a step leaves its counts only once its work is dropped, after the stop.
    fn collect_spent(&mut self) {
        let mut late = Stats::default();
        let mut registry = self.controls.background.borrow_mut();
        for task in registry.tasks.values_mut().filter(|task| task.delivered) {
            subagent::add_stats(&mut late, &std::mem::take(&mut task.stats));
        }
        drop(registry);
        subagent::add_stats(&mut self.stats, &late);
    }

    /// The model has task `id`'s report: its usage joins the session's, and the log says the
    /// task is over, so a resume doesn't take it up again.
    pub(super) fn mark_delivered(&mut self, id: u32) {
        let stats = {
            let mut registry = self.controls.background.borrow_mut();
            let Some(task) = registry.tasks.get_mut(&id) else {
                return;
            };
            if task.delivered {
                return;
            }
            task.delivered = true;
            std::mem::take(&mut task.stats)
        };
        subagent::add_stats(&mut self.stats, &stats);
        let _ = self.session.record(&json!({"type": "bg_end", "id": id}));
    }

    /// The id `args` names, when it is one of this session's background subagents.
    pub(in crate::agent) fn background_id(&self, args: &Value) -> Option<u32> {
        if self.depth != 0 {
            return None;
        }
        let id = tools::uint(args, "id")? as u32;
        self.controls
            .background
            .borrow()
            .tasks
            .contains_key(&id)
            .then_some(id)
    }

    /// `agent_message`: queues `message` for each subagent of a background task still working
    /// (every member of a swarm) before its next step, marked as coming from the agent that
    /// started them.
    pub(in crate::agent) fn background_message(&mut self, id: u32, args: &Value) -> tools::Output {
        let message = args["message"].as_str().unwrap_or_default().trim();
        if message.is_empty() {
            return tools::Output::error("agent_message needs a `message`.");
        }
        let steers: Vec<Steer> = {
            let registry = self.controls.background.borrow();
            let Some(task) = registry.tasks.get(&id) else {
                return tools::Output::error(format!("No background task {id}."));
            };
            if task.ended() {
                return tools::Output::error(format!(
                    "Task {id} has already ended; its report comes as a reminder, or now with task_output."
                ));
            }
            task.steers.clone()
        };
        if steers.is_empty() {
            return tools::Output::error(format!(
                "No subagent of task {id} is still working to read it; its report comes as a reminder, or now with task_output."
            ));
        }
        let note = format!(
            "<system-reminder>A message from the agent that started you, not from the user: {}</system-reminder>",
            neutralize_reminder_tags(message)
        );
        for steer in &steers {
            steer.borrow_mut().push_back((note.clone(), Vec::new()));
        }
        let told = if steers.len() == 1 {
            format!("Told task {id}; it reads it before its next step.")
        } else {
            format!(
                "Told the {} subagents of task {id} still working; each reads it before its next step.",
                steers.len()
            )
        };
        tools::Output::ok(told).brief(format!("→ task {id}"))
    }

    /// Stops every background task still working, as the session ends: the log says they're
    /// over, so a resume doesn't take them up again. Gives how many there were.
    pub fn stop_background(&mut self) -> usize {
        let ids: Vec<u32> = self
            .controls
            .background
            .borrow()
            .tasks
            .iter()
            .filter(|(_, task)| !task.ended())
            .map(|(id, _)| *id)
            .collect();
        for id in &ids {
            self.cancel_task(*id);
        }
        ids.len()
    }

    /// `task_stop` on a background subagent. What it started stops with it, and the model,
    /// having stopped it, gets no report for it later. A swarm says here what the members
    /// that had finished reported, since their work is done and would be lost otherwise.
    pub(in crate::agent) fn background_stop(&mut self, id: u32) -> tools::Output {
        match self.cancel_task(id) {
            None => return tools::Output::error(format!("No background task {id}.")),
            Some(false) => return tools::Output::ok(format!("Task {id} had already finished.")),
            Some(true) => {}
        }
        let registry = self.controls.background.borrow();
        let partial = registry
            .tasks
            .get(&id)
            .and_then(|task| task.partial.as_ref())
            .and_then(|partial| (partial.report)());
        tools::Output::ok(match partial {
            Some(report) => format!(
                "Stopped task {id}. Its subagents that had finished reported:\n{}",
                report.text
            ),
            None => format!("Stopped task {id}."),
        })
    }

    /// Stops task `id` when it still works, and says whether it did; none when there is no
    /// such task. Its work is dropped here, not at the terminal's next poll, so what it ran is
    /// over when this returns and the tree is free for the call that follows. What its
    /// subagents used until then joins the session's counts.
    fn cancel_task(&mut self, id: u32) -> Option<bool> {
        let work = {
            let mut registry = self.controls.background.borrow_mut();
            let task = registry.tasks.get_mut(&id)?;
            if task.ended() {
                return Some(false);
            }
            task.cancel.set(true);
            // No slot left means the terminal already let go of the work.
            let slot = task.work.upgrade();
            match slot.as_ref().map(|slot| slot.try_borrow_mut()) {
                // Work in the middle of a poll can't be taken: its future stops it then.
                Some(Err(_)) => None,
                taken => {
                    task.state = BgState::Stopped;
                    task.ended_ms = Some(live::now());
                    task.steers.clear();
                    taken
                        .and_then(|slot| slot.ok())
                        .and_then(|mut slot| slot.take())
                }
            }
        };
        // Dropped outside the registry's borrow: each subagent still working leaves its
        // counts with the task as it goes.
        drop(work);
        if let Some(task) = self.controls.background.borrow_mut().tasks.get_mut(&id)
            && let Some(partial) = &task.partial
        {
            let ended = std::mem::take(&mut *partial.spent.borrow_mut());
            subagent::add_stats(&mut task.stats, &ended);
        }
        self.mark_delivered(id);
        Some(true)
    }
}

/// Resolves once `flag` is set.
async fn cancelled(flag: &Cell<bool>) {
    while !flag.get() {
        tokio::time::sleep(POLL).await;
    }
}

/// How long a task ran, as "3m 12s".
fn took(task: &BgTask) -> String {
    let secs = match task.ended_ms {
        Some(ended) => ended.saturating_sub(task.started_ms) / 1000,
        None => task.secs(),
    };
    if secs >= 60 {
        format!("{}m {}s", secs / 60, secs % 60)
    } else {
        format!("{secs}s")
    }
}
