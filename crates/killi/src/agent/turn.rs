use super::*;

const MAX_CONTINUATIONS: u32 = 3;

/// Told at the end of a turn that leaves commands running, after the list of them.
const LEFT_RUNNING: &str = "Stop with task_stop what nothing needs anymore, such as a server or watcher started for a test or a check. If one should keep running, say so in your reply.";

/// Appended after messages typed while the agent was working: they were sent mid-turn,
/// so without this a model can read the newest one as replacing the request it
/// interrupted and finish having done only that one.
pub(super) const STEERED: &str = "<system-reminder>The message(s) above arrived while you were working on an earlier message in this same turn. They add to it and don't replace it, unless one says to stop or change course: finish everything still standing from the earlier message too, in an order that makes sense, before your final reply.</system-reminder>";

/// Told once per batch of skipped calls when a reply would end the turn: a message typed
/// meanwhile stopped calls for an earlier request, and a reply that covers only the newer
/// message (even one noting the earlier work undone) must not be the turn's end.
pub(super) const SKIPPED_EARLIER: &str = "<system-reminder>Tool calls for an earlier user message in this turn were skipped when a newer message arrived, and your reply may cover only the newer one. Before you finish, re-check every user message in this turn: do anything still standing from the earlier ones now, in an order that makes sense, unless a later message told you to drop or replace it. If everything still standing is already done, say so in one short sentence. Don't repeat your last reply.</system-reminder>";

impl Agent {
    /// Runs one user turn to completion and returns the final reply text.
    pub async fn run(&mut self, user: &str, images: &[Image]) -> Result<(String, Stop)> {
        self.run_prompt(user, images, true).await
    }

    /// Runs a turn the terminal starts by itself because background work ended while the
    /// session sat idle. Its reports come before the prompt; no `UserPromptSubmit` hook runs,
    /// since the user typed nothing.
    pub async fn wake(&mut self) -> Result<(String, Stop)> {
        self.run_prompt(background::WAKE_PROMPT, &[], false).await
    }

    async fn run_prompt(
        &mut self,
        user: &str,
        images: &[Image],
        typed: bool,
    ) -> Result<(String, Stop)> {
        // Subagents share their parent's `awake` and run inside its turn's hold.
        let _awake = (self.depth == 0).then(|| self.awake.hold());
        let _busy = (self.depth == 0).then(|| background::Busy::new(&self.controls.background));
        // The breaker is for a loop inside one turn; a call the user asks for again is not one.
        self.repeats.clear();
        self.near_repeats.clear();
        self.swarm_used = 0;
        self.count_cut_off();
        self.learned_this_turn = false;
        self.pending_prompt = None;
        // Only a prompt someone typed into the session itself is the user's: a subagent's,
        // a pair role's or a peer task's comes from another agent.
        let typed = typed && self.depth == 0 && !self.settings.peer_task;
        // A blocked prompt leaves no trace: the notes below are taken only once this passes,
        // so nothing already consumed is lost to a prompt the model never sees.
        let submitted = if typed {
            self.hook("UserPromptSubmit", None, json!({"prompt": user}))
                .await
        } else {
            Default::default()
        };
        if let Some(reason) = submitted.block {
            return Err(anyhow!("a hook blocked this prompt: {reason}"));
        }
        #[cfg(target_os = "macos")]
        let computer = typed.then(|| self.computer.begin_turn()).flatten();
        let mut notes = Vec::new();
        let failed_on = self.failed_on.take();
        if std::mem::take(&mut self.interrupted) {
            notes.push(interrupted_note(
                &self.messages,
                &self.todos,
                failed_on.as_deref(),
            ));
        }
        notes.extend(std::mem::take(&mut self.next_notes));
        notes.extend(self.settings.mcp.take_notes());
        let changed = self.instructions.changed();
        if !changed.is_empty() {
            notes.push(format!(
                "These instruction files changed on disk since your instructions were loaded; read them again and follow the current version: {}",
                changed.join(", ")
            ));
        }
        if self.instructions.memory_changed() {
            notes.push(
                "The user's memory changed since your prompt was built; call `memory` with no arguments to read the current list before relying on the one in your prompt."
                    .to_string(),
            );
        }
        // A peer task runs inside another session, which already started.
        if !std::mem::replace(&mut self.session_started, true) && !self.settings.peer_task {
            // History beyond the system prompt is a log this session resumed.
            let source = if self.messages.len() > 1 {
                "resume"
            } else {
                "startup"
            };
            notes.extend(
                self.hook("SessionStart", None, json!({"source": source}))
                    .await
                    .context,
            );
        }
        // The notes so far are one-shot; the hook's context comes again with a prompt sent again.
        let carried = notes.clone();
        notes.extend(submitted.context);
        // The first request carries the date, so a session that starts (or resumes) late in
        // the day never works from one the fixed prompt couldn't hold. It follows the carried
        // notes: a taken-back prompt clears the day, so the resent one says it again.
        if let Some(note) = self.note_date() {
            notes.push(note);
        }
        // Messages left while the session was idle, and reports from background work, come
        // before the prompt, so it stays last.
        self.push_peer_notes()?;
        self.deliver_background()?;
        let at = self.messages.len();
        let content = if notes.is_empty() {
            user.to_string()
        } else {
            format!(
                "<system-reminder>{}</system-reminder>\n\n{user}",
                notes.join("\n")
            )
        };
        self.push(json!({"role": "user", "content": content}))?;
        self.push_images(images)?;
        // Said after every prompt, not only when the mode changes: a rule said once fades.
        if self.depth == 0 && self.controls.verbosity.get() == Verbosity::UltraConcise {
            self.push(json!({"role": "user", "content": verbosity::ON}))?;
            self.concise_announced = true;
        }
        #[cfg(target_os = "macos")]
        if let Some(app) = &computer {
            self.push(json!({"role": "user", "content": format!("<system-reminder>Computer enabled for {app} only this turn.</system-reminder>")}))?;
        }
        self.pending_prompt = Some(PendingPrompt {
            at,
            count: self.messages.len() - at,
            notes: carried,
        });
        let mut continuations = 0;
        // Every part of a reply cut off at the output token limit: only their whole text
        // answers the turn, whether shown, reported by a subagent or printed by `--json`.
        let mut continued_text = String::new();
        // Replies a reminder at the turn's end sent back, still part of its answer (`hold_reply`).
        let mut held = String::new();
        let mut overflow_compacted = false;
        let mut media_stripped = false;
        let mut screen = None;
        let mut computer_only = false;
        let mut stop_blocks = 0;
        let mut told_unfinished = 0;
        let mut told_left_running = false;
        let mut told_open_tasks = false;
        // The goal check comes back after tool calls, up to `goal::MAX_CHECKS` per turn.
        let mut goal_checks = 0;
        let mut goal_check_due = true;
        // Calls a message typed meanwhile skipped, not yet re-checked at a would-be end
        // of the turn: the work they were for may still be standing.
        let mut skipped_unchecked = false;
        // A turn of the user's that ends before any tool call is asked to go on once
        // (`unfinished`): the reminder licenses a one-sentence confirmation, so it
        // isn't sent twice. Only the user's own turns (`typed`): a subagent's, pair
        // role's or peer task's short reply is a report another agent consumes.
        let mut told_unstarted = false;
        let mut called = false;
        let (cap, _) = self.step_limit();
        let mut steps: u32 = 0;
        let mut wrapping = false;
        loop {
            self.before_request().await?;
            if !wrapping && let Some(cap) = cap.filter(|cap| steps >= *cap) {
                wrapping = true;
                self.ask_to_wrap_up(cap)?;
            }
            let sent_screen = screen.is_some();
            #[cfg(target_os = "macos")]
            if !sent_screen {
                self.computer_window = Default::default();
            }
            let reply = match self.request(screen.take()).await {
                Ok(reply) => reply,
                Err(error) if !overflow_compacted && is_overflow(&error) => {
                    overflow_compacted = true;
                    self.compact_with(None, CompactMode::Reduced).await?;
                    // The summary may have taken the step-limit reminder with it.
                    wrapping = false;
                    continue;
                }
                Err(error) if sent_screen && is_media(&error) => {
                    self.push(json!({"role": "user", "content": "<system-reminder>The provider rejected the computer screenshot. Retrying without it.</system-reminder>"}))?;
                    continue;
                }
                Err(error) if !media_stripped && is_media(&error) && self.has_images() => {
                    media_stripped = true;
                    self.strip_images(&error)?;
                    continue;
                }
                Err(error) => return Err(error),
            };
            steps += 1;
            // Each guards against a rewrite that changes nothing, not against a second one:
            // a long turn can outgrow the window, or meet a rejected image, more than once.
            overflow_compacted = false;
            media_stripped = false;
            let truncated = reply.finish_reason.as_deref() == Some("length");
            if truncated && thought_only(&reply) {
                self.drop_cut_thought(&reply)?;
                if continuations < MAX_CONTINUATIONS {
                    continuations += 1;
                    self.push(json!({"role": "user", "content": CUT_THINKING}))?;
                    continue;
                }
                // Nothing to answer and no call to run: the stop hook is told, as at a wrap-up.
                self.end_wrap_up(&[], stop_blocks > 0).await?;
                let stop = if wrapping {
                    Stop::StepLimit
                } else {
                    Stop::MaxTokens
                };
                return Ok((answer(held, continued_text), stop));
            }
            let calls = self.record_reply(&reply)?;
            if wrapping {
                self.end_wrap_up(&calls, stop_blocks > 0).await?;
                continued_text.push_str(&reply.text);
                return Ok((answer(held, continued_text), Stop::StepLimit));
            }
            if calls.is_empty() {
                if truncated && continuations < MAX_CONTINUATIONS {
                    continuations += 1;
                    continued_text.push_str(&reply.text);
                    self.push(json!({"role": "user", "content": "<system-reminder>Your reply was cut off at the output token limit. Continue exactly where it stopped.</system-reminder>"}))?;
                    continue;
                }
                if self.pending_steer() {
                    continue;
                }
                if !truncated && skipped_unchecked {
                    skipped_unchecked = false;
                    (self.sink)(Event::Notice(
                        "A message typed meanwhile skipped tool calls for an earlier request. Asked the agent to check it too before finishing."
                            .into(),
                    ));
                    self.push(json!({"role": "user", "content": SKIPPED_EARLIER}))?;
                    continue;
                }
                // A reply that says what runs in the background and ends is how a turn should end
                // while that work goes on: its report comes back by itself.
                if !truncated
                    && told_unfinished < MAX_UNFINISHED
                    && !self.background_working()
                    && let Some((notice, note)) = unfinished(
                        &reply.text,
                        typed && !called && !told_unstarted && continued_text.is_empty(),
                    )
                {
                    let again = told_unfinished > 0;
                    told_unfinished += 1;
                    told_unstarted |= note == UNSTARTED;
                    (self.sink)(Event::Notice(
                        if again {
                            "The reply stopped short again. Asked the agent to go on once more."
                        } else {
                            notice
                        }
                        .into(),
                    ));
                    self.push(json!({"role": "user", "content": if again { ANNOUNCED_AGAIN } else { note }}))?;
                    // An unstarted bounce may have sent back a complete short answer:
                    // keep it in the turn's answer, as the open-task reminder does.
                    if note == UNSTARTED && !again {
                        self.hold_reply(&mut held, &reply.text);
                    }
                    continue;
                }
                // `-p` stops everything as it exits, so only a session that goes on asks.
                if self.depth == 0 && self.controls.interactive && !truncated && !told_left_running
                {
                    let left = self.ctx.tasks.borrow_mut().left_running();
                    if !left.is_empty() {
                        told_left_running = true;
                        let left = left.join(", ");
                        (self.sink)(Event::Notice(format!(
                            "Still running: {left}. Asked the agent to stop what nothing needs."
                        )));
                        self.push(json!({"role": "user", "content": format!("<system-reminder>Still running: {left}. {LEFT_RUNNING}</system-reminder>")}))?;
                        continue;
                    }
                }
                // Items open while background work runs are that work's: asked to do what is
                // left, models went back to waiting on it instead of ending the turn.
                if !truncated
                    && !told_open_tasks
                    && !self.background_working()
                    && !ends_with_question(&reply.text)
                    && let Some(note) = open_tasks_note(&self.todos)
                {
                    told_open_tasks = true;
                    (self.sink)(Event::Notice(
                        "The task list still has open items. Asked the agent to update it.".into(),
                    ));
                    self.push(json!({"role": "user", "content": note}))?;
                    self.hold_reply(&mut held, &reply.text);
                    continue;
                }
                if !truncated
                    && goal_check_due
                    && goal_checks < goal::MAX_CHECKS
                    && let Some(note) = self.goal_check_note()
                {
                    goal_checks += 1;
                    goal_check_due = false;
                    (self.sink)(Event::Notice(
                        "The session goal still stands. Asked the agent to check it before ending the turn."
                            .into(),
                    ));
                    self.push(json!({"role": "user", "content": note}))?;
                    continue;
                }
                let stop = self
                    .hook(
                        self.stop_event(),
                        None,
                        json!({"stop_hook_active": stop_blocks > 0}),
                    )
                    .await;
                // `continue: false` ends the turn here, whatever another hook asked.
                if let Some(reason) = &stop.halt {
                    (self.sink)(Event::Notice(format!("A hook ended the turn: {reason}")));
                } else if let Some(reason) = stop.block.filter(|_| stop_blocks < 3) {
                    stop_blocks += 1;
                    self.push(json!({"role": "user", "content": format!("<system-reminder>A hook asked you to keep going: {reason}</system-reminder>")}))?;
                    self.hold_reply(&mut held, &reply.text);
                    continue;
                }
                continued_text.push_str(&reply.text);
                return Ok((
                    answer(held, continued_text),
                    if truncated {
                        Stop::MaxTokens
                    } else {
                        Stop::Completed
                    },
                ));
            }
            called = true;
            if !calls.iter().all(|(_, call)| bookkeeping(call)) {
                held.clear();
                // A cut-off reply the model left for tool calls is no part of the answer
                // that comes after them.
                continued_text.clear();
            }
            // A reminder that was followed by tool calls worked; a later stop earns its own.
            told_unfinished = 0;
            goal_check_due = true;
            let ran_from = self.messages.len();
            if computer_only && calls.iter().any(|(_, call)| call.name != "computer") {
                for (id, _) in calls {
                    self.push(json!({"role":"tool", "tool_call_id":id, "content":"Not run: after seeing a window, only computer is allowed until a new user turn."}))?;
                }
                return Ok((
                    "Window control stopped. Start a new turn to use other tools.".into(),
                    Stop::Completed,
                ));
            }
            let batch = self.execute_calls(calls, truncated).await?;
            screen = batch.screen;
            computer_only |= screen.is_some();
            if self
                .messages
                .get(ran_from..)
                .is_some_and(|ran| ran.iter().any(super::dispatch::skipped_for_message))
            {
                skipped_unchecked = true;
            }
            if batch.stop {
                return Ok((String::new(), Stop::RepeatBreaker));
            }
        }
    }

    /// The date the model hasn't heard yet: today's at the first request, or the new one once
    /// the day changes under the session. None while the date it last heard still holds; the
    /// system prompt is fixed at startup, so the date can't live there.
    fn note_date(&mut self) -> Option<String> {
        let today = crate::prompt::today();
        if today == self.date {
            return None;
        }
        let first = self.date.is_empty();
        self.date = today.clone();
        Some(if first {
            format!(
                "Today's date is {today}. A reminder restates it if the day changes mid-session."
            )
        } else {
            format!(
                "The date changed. Today's date is {today}; rely on this over any earlier date."
            )
        })
    }

    /// Everything that goes into the conversation between steps: compaction when it's due,
    /// then messages typed meanwhile, a plan- or swarm-mode change and finished background
    /// tasks. Compaction runs first so nothing just pushed is summarized away.
    pub(super) async fn before_request(&mut self) -> Result<()> {
        if self.compaction_due() {
            // Taken before the summary request accounts its own usage over these numbers.
            let (context, suffix, _, _) = self.compaction_pressure().unwrap_or_default();
            if let Err(error) = self.compact(None).await {
                // A summary that failed now would fail the same way before the next step:
                // proactive compaction waits for the history to grow as it does after one that
                // worked. A saving, not a need: the request may still fit, and an overflow
                // compacts the reduced history on the way back.
                self.compact_floor = context.saturating_add(suffix);
                (self.sink)(Event::Notice(format!(
                    "Compaction failed: {error:#}. Continuing without it."
                )));
            }
        }
        // The first date rides with the prompt; one whose day turned since is said again
        // before the model answers, so it never works from yesterday's date.
        if !self.date.is_empty()
            && let Some(note) = self.note_date()
        {
            self.push(json!({"role": "user", "content": format!("<system-reminder>{note}</system-reminder>")}))?;
        }
        let steered: Vec<_> = self.controls.steer.borrow_mut().drain(..).collect();
        let steered_any = !steered.is_empty();
        for (text, images) in steered {
            self.push(json!({"role": "user", "content": text}))?;
            self.push_images(&images)?;
        }
        if steered_any {
            self.push(json!({"role": "user", "content": STEERED}))?;
        }
        let plan = self.controls.plan.get();
        if plan != self.plan_announced && self.depth == 0 {
            self.plan_announced = plan;
            self.push(json!({"role": "user", "content": if plan { plan::ON } else { plan::OFF }}))?;
        }
        let swarming = self.controls.swarm.get();
        let cap = self.swarm_parallel.get();
        // The cap is the user's, and the model needs it to size a swarm: a changed cap is said
        // again, so a swarm that was told of the old one uses the new one.
        if self.depth == 0
            && (swarming != self.swarm_announced || (swarming && cap != self.swarm_cap.get()))
        {
            self.swarm_announced = swarming;
            self.swarm_cap.set(if swarming { cap } else { 0 });
            self.push(json!({"role": "user", "content": if swarming {
                swarm::on(cap)
            } else {
                swarm::OFF.to_string()
            }}))?;
        }
        let concise = self.controls.verbosity.get() == Verbosity::UltraConcise;
        if concise != self.concise_announced && self.depth == 0 {
            self.concise_announced = concise;
            self.push(json!({"role": "user", "content": if concise { verbosity::ON } else { verbosity::OFF }}))?;
        }
        let orchestrate = self.orchestrating();
        if orchestrate != self.orchestrate_announced && self.depth == 0 {
            self.orchestrate_announced = orchestrate;
            self.push(json!({"role": "user", "content": if orchestrate { crate::mode::ON } else { crate::mode::OFF }}))?;
        }
        let goal = self.controls.goal.borrow().clone();
        if goal != self.goal_announced && self.depth == 0 {
            let note = match goal.clone() {
                Some(text) => goal::set_note(&text),
                // Only reached from Some: the guard above rules out None == None.
                None => goal::end_note(self.goal_announced.as_deref().unwrap_or_default()),
            };
            self.goal_announced = goal;
            self.push(json!({"role": "user", "content": note}))?;
        }
        if let Some(note) = model_note(&self.client)
            && self.model_announced.as_deref() != Some(&note)
        {
            self.model_announced = Some(note.clone());
            self.push(json!({"role": "user", "content": note}))?;
        }
        self.push_peer_notes()?;
        self.deliver_background()?;
        if let Some(note) = self.peers_note() {
            self.push(json!({"role": "user", "content": note}))?;
        }
        if self.calls_since_todo >= STALE_TASKS_AFTER
            && let Some(note) = stale_tasks_note(&self.todos, self.calls_since_todo)
        {
            self.calls_since_todo = 0;
            self.push(json!({"role": "user", "content": note}))?;
        }
        if self.depth == 0 {
            // Subagents share this task list: reading it here would swallow the notices the
            // parent still has to report.
            let finished = self.ctx.tasks.borrow_mut().newly_finished();
            if !finished.is_empty() {
                let text = format!(
                    "<system-reminder>{} Read the output with task_output.</system-reminder>",
                    finished.join(" ")
                );
                self.push(json!({"role": "user", "content": text}))?;
            }
        }
        let found = self.instructions.take_found();
        if !found.is_empty() {
            let list: String = found.iter().map(|p| format!("\n- {p}")).collect();
            self.push(json!({"role": "user", "content": format!("<system-reminder>These AGENTS.md files apply to paths you just used but aren't in your instructions. Read them before changing anything in those folders:{list}</system-reminder>")}))?;
        }
        Ok(())
    }

    /// Takes back the turn's prompt when the model has answered none of it, as if it was never
    /// sent: the prompt and its images leave the history, the notes it carried wait for the next
    /// prompt, and the log records the shorter history. The reminders appended after it stay,
    /// and so does everything before it, so the cached prefix still hits. False once a reply or
    /// a rewrite has come after it. For the terminal, which owns that call.
    pub fn retract(&mut self) -> Result<bool> {
        let Some(prompt) = self.pending_prompt.take() else {
            return Ok(false);
        };
        let end = prompt.at + prompt.count;
        if prompt.count == 0
            || self.messages.len() < end
            || self.messages[prompt.at]["role"] != "user"
        {
            return Ok(false);
        }
        // The log takes the shorter history before memory does: a failed write leaves the
        // prompt in both, and still retractable.
        let mut kept = (*self.messages).clone();
        kept.drain(prompt.at..end);
        let recorded = self.session.record(&json!({
            "type": "compaction",
            "cause": {"retracted": prompt.at},
            "messages": kept,
        }));
        if let Err(error) = recorded {
            self.pending_prompt = Some(prompt);
            return Err(error);
        }
        self.messages = Rc::new(kept);
        self.accounted_messages = self.accounted_messages.min(prompt.at);
        // The prompt carried the date and none of it was seen: the resent one says it again.
        self.date.clear();
        let mut notes = prompt.notes;
        notes.append(&mut self.next_notes);
        self.next_notes = notes;
        self.share();
        Ok(true)
    }

    /// Appends the messages other sessions left since the last step.
    fn push_peer_notes(&mut self) -> Result<()> {
        let notes: Vec<String> = self.controls.peer_notes.borrow_mut().drain(..).collect();
        for note in notes {
            self.push(json!({"role": "user", "content": note}))?;
        }
        Ok(())
    }

    /// A note for the model when the other sessions working in its tree have changed since it
    /// was last told: someone started or ended. A session alone costs nothing.
    fn peers_note(&mut self) -> Option<String> {
        let here = self.controls.here.as_ref().filter(|_| self.depth == 0)?;
        let peers = here.others();
        let pids: Vec<u32> = peers.iter().map(|e| e.pid).collect();
        if pids == self.peers_announced {
            return None;
        }
        self.peers_announced = pids;
        let shown = match peers.as_slice() {
            [] => {
                "No other killi session works in this repository now; told the agent.".to_string()
            }
            [one] => format!(
                "Session {} also works in this repository; told the agent to leave its changes alone.",
                one.pid
            ),
            many => format!(
                "{} other sessions also work in this repository; told the agent to leave their changes alone.",
                many.len()
            ),
        };
        (self.sink)(Event::Notice(shown));
        Some(live::tree_note(&peers, live::now()))
    }
}
