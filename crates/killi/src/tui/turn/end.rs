use super::super::*;
use super::leaves_something_for_later;

impl App {
    pub(in crate::tui) fn begin_turn(&mut self, prompt: &str, images: &[Image]) {
        self.held_prompt = Some((prompt.to_string(), images.to_vec()));
        self.ask_past.clear();
        self.ask_view = None;
        self.ask_corrections.clear();

        self.drop_suggestion();
        self.begin_busy();
        report(TermState::Working, "");
    }

    pub(in crate::tui) fn begin_busy(&mut self) {
        self.idle_mark = None;
        self.busy = Some(Instant::now());
        self.spinner = 0;
        self.turn_out_base = self.status.completion;
        self.streamed_bytes = 0;
        self.stream_started = None;
        self.later_noted = false;
        self.last_end = None;
    }

    pub(in crate::tui) fn end_busy(&mut self) {
        self.flush_partial();
        self.end_thinking();
        self.running.clear();
        self.end_swarm();
        self.aside = None;
        self.retry = None;
        self.streamed_bytes = 0;
        self.settle_stream();
        self.busy = None;
        if let Some(panel) = &mut self.skydive {
            panel.acted = false;
        }
    }

    pub(in crate::tui) fn finish_turn(
        &mut self,
        agent: &mut Agent,
        ended: Ended,
        before: Totals,
        after: Totals,
    ) {
        let elapsed = self.busy.map(|t| t.elapsed()).unwrap_or_default();
        self.release_prompt();
        self.end_busy();
        if let Some(asking) = self.asking.take() {
            let _ = asking.question.reply.send(String::new());
        }
        self.ask_past.clear();
        self.ask_view = None;
        self.ask_corrections.clear();

        let typed = std::mem::take(&mut self.queued);
        let interrupted = matches!(ended, Ended::Interrupted);

        let mut notice_line = String::new();
        match ended {
            Ended::Interrupted => {
                self.last_end = Some(LastEnd::Interrupted);
                self.schedules.defer_due(tokio::time::Instant::now());
                self.wake_held = true;
                self.begin(Kind::Note);
                if self.send_now {
                    self.commit(format!(
                        "{WARN}Interrupted{RESET} {DIM}to send your message now.{RESET}"
                    ));
                } else {
                    self.commit(format!(
                        "{WARN}Interrupted.{RESET} {DIM}Tell killi what to do instead.{RESET}"
                    ));
                    self.controls.steer.borrow_mut().clear();
                }
            }
            Ended::Done(Err(e)) => {
                self.last_end = Some(LastEnd::Failed);
                let why = gist(&format!("{e:#}"));
                notice_line = first_line(&why, 120);
                self.error_report(&e);
            }
            Ended::Done(Ok((text, stop))) => {
                self.last_end = Some(LastEnd::Done);
                notice_line = first_line(&text, 120);
                match stop {
                    Stop::MaxTokens => {
                        let note = "The reply hit the output token limit.";
                        notice_line = note.into();
                        self.notice(note);
                    }
                    Stop::RepeatBreaker => {
                        let note = "Stopped: the agent kept repeating a tool call or its reasoning. Suggest a different approach or switch models with /model.";
                        notice_line = first_line(note, 120);
                        self.notice(note);
                    }
                    Stop::StepLimit => {
                        let (cap, key) = agent.step_limit();
                        let cap = cap.map(|n| format!(" ({n} requests)")).unwrap_or_default();
                        let note = format!(
                            "Stopped at the turn's step limit{cap}; the reply says what is left. Send a message to go on, or raise [agent] {key}."
                        );
                        notice_line = first_line(&note, 120);
                        self.notice(&note);
                    }
                    Stop::Budget(reason) => {
                        let note =
                            format!("Stopped: {reason}. Send a message to start a fresh turn.");
                        notice_line = first_line(&note, 120);
                        self.notice(&note);
                    }
                    Stop::Completed => {}
                }
                if !self.later_noted && leaves_something_for_later(&text) {
                    self.notice("The reply leaves something for later that wasn't noted; ask killi to note it with `later`, or see /later.");
                }
            }
        }
        if agent.has_paused_swarm() && self.paused_swarm().is_none() {
            self.notice("Swarm paused. Use /swarm resume to continue only unfinished members.");
        }
        if let Some(panel) = &mut self.skydive {
            panel.reply = if interrupted {
                "Stopped.".into()
            } else {
                notice_line.clone()
            };
        }
        if self.send_now {
            self.queued = typed;
        } else if !interrupted && agent.pending_steer() {
            let steered = agent.take_steered();
            if !steered.is_empty() {
                let restored: Vec<Steered> = steered
                    .into_iter()
                    .enumerate()
                    .map(|(i, (expanded, images))| {
                        (typed.get(i).cloned().unwrap_or(expanded), images)
                    })
                    .collect();
                restore_steered(&mut self.editor, restored);
                self.notice("Your queued message wasn't sent; it's back in the prompt.");
            }
        }
        let prompt = after.prompt - before.prompt;
        let cached = (after.cached - before.cached) * 100 / prompt.max(1);
        self.commit(String::new());
        let requests = after.requests - before.requests;
        let quick = matches!(self.last_end, Some(LastEnd::Done))
            && elapsed < Duration::from_secs(3)
            && requests <= 1;
        let spent = prompt > 0 || after.completion > before.completion;
        if spent && !quick {
            self.commit(format!(
                "{DIM}{} · {requests} request{} · {} in · {cached}% cached · {} out{RESET}",
                clock(elapsed),
                if requests == 1 { "" } else { "s" },
                short(prompt),
                short(after.completion - before.completion)
            ));
        }
        self.last_kind = Kind::None;
        match self.last_end {
            Some(LastEnd::Done) => report(TermState::Done, &notice_line),
            Some(LastEnd::Failed) => report(TermState::Failed, &notice_line),
            _ => report(TermState::Idle, ""),
        }
        if self.wants_notify(elapsed) {
            let outcome = match self.last_end {
                Some(LastEnd::Failed) => "Failed",
                _ => "Done",
            };
            notify(&format!("{outcome} · {}", clock(elapsed)), &notice_line);
        }
    }

    pub(in crate::tui) fn note_streamed(&mut self, bytes: u64) {
        if self.busy.is_none() {
            return;
        }
        if self.stream_started.is_none() {
            self.stream_started = Some(Instant::now());
        }
        self.streamed_bytes += bytes;
    }

    fn settle_stream(&mut self) {
        if let Some(started) = self.stream_started.take() {
            self.session_stream += started.elapsed();
        }
    }

    pub(in crate::tui) fn session_tps(&self) -> Option<u64> {
        let elapsed = self.session_stream
            + self
                .stream_started
                .map_or(Duration::ZERO, |started| started.elapsed());
        if elapsed < Duration::from_secs(1) {
            return None;
        }
        let tokens = self.session_out + self.streamed_bytes.saturating_add(3) / 4;
        if tokens == 0 {
            return None;
        }
        Some((tokens as f64 / elapsed.as_secs_f64()).round() as u64)
    }

    pub(in crate::tui) fn add_usage(&mut self, usage: &Usage, main: bool) {
        self.status.prompt += usage.prompt;
        self.status.cached += usage.cached;
        self.status.completion += usage.completion;
        if main {
            self.settle_stream();
            self.session_out += usage.completion;
            self.status.context = usage.prompt;

            self.streamed_bytes = 0;
        }
    }

    pub(in crate::tui) fn turn_out(&self) -> String {
        let settled = self.status.completion.saturating_sub(self.turn_out_base);
        match self.streamed_bytes {
            0 => format!("{} out", short(settled)),
            bytes => format!("~{} out", short(settled + bytes.saturating_add(3) / 4)),
        }
    }

    fn reset_usage(&mut self) {
        self.stream_started = None;
        self.session_out = 0;
        self.session_stream = Duration::ZERO;
        self.status.prompt = 0;
        self.status.cached = 0;
        self.status.completion = 0;
        self.status.context = 0;
    }

    pub(in crate::tui) fn reset_conversation(&mut self, snapshots: &mut Snapshots, cwd: &Path) {
        self.end_skydive();
        self.controls.steer.borrow_mut().clear();
        self.schedules = Schedule::default();
        self.queued.clear();
        self.send_now = false;
        self.swarm_send_armed = false;
        self.paused_swarms.clear();
        self.todos.clear();
        self.todos_expanded = false;
        self.todo_rows = None;
        self.reset_usage();
        self.details.clear();
        self.detail_back = 0;
        self.controls.peer_notes.borrow_mut().clear();
        self.peer_tells = 0;

        self.drop_suggestion();
        self.recap = None;
        self.recap_unsaved = None;

        *snapshots = Snapshots::new(cwd);
    }

    pub(in crate::tui) fn wants_notify(&self, elapsed: Duration) -> bool {
        !self.send_now
            && (matches!(self.last_end, Some(LastEnd::Failed))
                || matches!(self.last_end, Some(LastEnd::Done)) && elapsed >= self.notify_after)
    }
}
