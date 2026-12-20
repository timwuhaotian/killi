//! Running a pair: the children it starts, the turns the two roles take and the loop that
//! hands each turn its next step.

use anyhow::Context;

use super::prompts::{handoff_prompt, kickoff_prompt, replan_prompt, review_prompt};
use super::types::{Step, is_done};
use super::*;

/// A forwarding sink for a pair child: its text, tools and tasks show as the session's own,
/// under the role header the loop prints before each turn. Tool ids carry the role so the
/// two agents' providers can't hand out the same one; usage stays off the context meter,
/// which measures the session's own conversation.
fn forward_sink(parent: &Sink, role: Role) -> Sink {
    let parent = parent.clone();
    let prefix = role.label().to_lowercase();
    Rc::new(move |event| {
        let tag = |id: String| format!("{prefix}:{id}");
        match event {
            Event::ToolStart { id, name, summary } => parent(Event::ToolStart {
                id: tag(id),
                name,
                summary,
            }),
            Event::ToolEnd {
                id,
                is_error,
                brief,
                display,
                output,
            } => parent(Event::ToolEnd {
                id: tag(id),
                is_error,
                brief,
                display,
                output,
            }),
            Event::Usage(usage) => parent(Event::Sub {
                label: role.label().into(),
                slot: None,
                event: Box::new(Event::Usage(usage)),
            }),
            Event::Swarm {
                id,
                description,
                items,
            } => parent(Event::Swarm {
                id: tag(id),
                description,
                items,
            }),
            Event::Sub { label, slot, event } => parent(Event::Sub {
                label: format!("{} {label}", role.label()),
                // The swarm panel matches the call's id, which ToolEnd carries role-tagged.
                slot: slot.map(|Slot { swarm, index }| Slot {
                    swarm: tag(swarm),
                    index,
                }),
                event,
            }),
            // The loop's role headers cover these; children can't ask anyway.
            Event::Started | Event::Finished { .. } => {}
            Event::Ask(question) => {
                let _ = question.reply.send(String::new());
            }
            other => parent(other),
        }
    })
}

impl Agent {
    /// Starts a pair on `task`: a read-only mentor and a full executor, each with its own
    /// model, effort and history. The session's own history is untouched.
    pub fn pair_begin(
        &mut self,
        config: &PairConfig,
        mentor: Client,
        executor: Client,
        task: &str,
        images: Vec<Image>,
    ) -> Result<()> {
        let mut pending = VecDeque::new();
        pending.push_back(Step::MentorPlan(kickoff_prompt(task), images));
        let mentor = self
            .pair_child(Role::Mentor, mentor)
            .with_context(|| "could not start the mentor's log")?;
        let executor = match self.pair_child(Role::Executor, executor) {
            Ok(executor) => executor,
            Err(e) => {
                // Without the pair the mentor's log would orphan the session folder.
                let _ = std::fs::remove_file(&mentor.session.log_path);
                return Err(e).context("could not start the executor's log");
            }
        };
        self.pair = Some(Pair {
            mentor: Some(Box::new(mentor)),
            executor: Some(Box::new(executor)),
            ctl: PairControls::default(),
            config: config.clone(),
            task: task.to_string(),
            rounds: 0,
            pending,
            outcome: None,
            executor_marked_done: false,
            stats: None,
        });
        Ok(())
    }

    /// A pair child: its own model and history, the session's system prompt and `child_tools`.
    /// The mentor is plan-locked and reports its plan; the executor keeps the rest, subagents
    /// included.
    fn pair_child(&mut self, role: Role, client: Client) -> Result<Agent> {
        let (mut session, used) = self.session.child(self.children + 1)?;
        self.children = used;
        let tools = self.child_tools();
        let messages = Rc::new(vec![self.messages[0].clone()]);
        session.record(&json!({"type": "session", "id": session.id, "version": env!("CARGO_PKG_VERSION"), "model": client.model.alias, "context_window": client.model.context_window, "tools": *tools}))?;
        session.record(&json!({"type": "compaction", "messages": *messages}))?;
        let mut agent = Agent {
            client: Rc::new(client),
            backup: self.backup.clone(),
            advisor: None,
            tools,
            messages,
            ctx: self.ctx.clone(),
            cache_key: self.cache_key.clone(),
            session,
            stats: Stats::default(),
            controls: Controls {
                steer: Rc::default(),
                plan: Rc::new(Cell::new(role == Role::Mentor)),
                swarm: Rc::default(),
                verbosity: Rc::default(),
                mode: Rc::default(),
                goal: Rc::default(),
                interactive: false,
                aside: Rc::default(),
                here: self.controls.here.clone(),
                peer_notes: Rc::default(),
                background: Rc::default(),
            },
            settings: self.settings.clone(),
            swarm_parallel: Cell::new(self.swarm_parallel.get()),
            swarm_cap: Cell::new(0),
            sink: forward_sink(&self.sink, role),
            ids: self.ids.clone(),
            repeats: HashMap::new(),
            awake: self.awake.clone(),
            near_repeats: NearRepeats::default(),
            deferred_messages: Vec::new(),
            accounted_messages: 0,
            compact_floor: 0,
            swarm_used: 0,
            learned_this_turn: false,
            partial_swarm: None,
            partial_agents: HashMap::new(),
            reasoning_noted: false,
            todos: Vec::new(),
            calls_since_todo: 0,
            plan_announced: false,
            swarm_announced: false,
            concise_announced: false,
            orchestrate_announced: false,
            goal_announced: None,
            model_announced: None,
            peers_announced: Vec::new(),
            interrupted: false,
            failed_on: None,
            depth: self.depth + 1,
            route: Default::default(),
            cut_off: Rc::default(),
            paused: Default::default(),
            children: 0,
            current_reply: 0,
            session_started: true,
            date: String::new(),
            snapshot_wait: None,
            #[cfg(target_os = "macos")]
            computer_window: Default::default(),
            #[cfg(target_os = "macos")]
            computer: Default::default(),
            instructions: self.instructions.clone(),
            next_notes: Vec::new(),
            pending_prompt: None,
            hook_notified: RefCell::default(),
            pair: None,
            pair_exec: role == Role::Executor,
        };
        if role == Role::Mentor {
            agent.push(json!({"role": "user", "content": super::super::subagent::CHILD_PLAN_ON}))?;
            agent.plan_announced = true;
        }
        Ok(agent)
    }

    /// Runs pair turns until the mentor ends it, the budget runs out, or the terminal stops
    /// or interrupts the loop. Each step queues the next, so an interruption resumes where
    /// the queue stands. The drive is the session's turn: the roles run below it, so it keeps
    /// the machine awake and marks the main agent busy until it returns.
    pub async fn pair_drive(&mut self) -> Result<(String, Stop)> {
        let _awake = self.awake.hold();
        let _busy = background::Busy::new(&self.controls.background);
        loop {
            let ended = self
                .pair
                .as_ref()
                .is_some_and(|pair| pair.outcome.is_some());
            if ended {
                return Ok((String::new(), Stop::Completed));
            }
            let stop = self.pair.as_ref().is_some_and(|pair| pair.ctl.stop.get());
            if stop {
                self.pair_finish(Outcome::Stopped);
                return Ok((String::new(), Stop::Completed));
            }
            // Peek, don't pop: a step stays queued until its turn finishes, so an
            // interruption or a failed turn leaves it for `/pair resume` to retry.
            let step = self
                .pair
                .as_mut()
                .and_then(|pair| pair.pending.front().cloned());
            let Some(step) = step else {
                return Ok((String::new(), Stop::Completed));
            };
            match step {
                Step::MentorPlan(prompt, images) => {
                    self.pair_header(Role::Mentor, "planning");
                    let text = self
                        .pair_run(Role::Mentor, &prompt, &images)
                        .await
                        .map_err(|e| anyhow!("the mentor's turn failed: {e:#}"))?;
                    let pair = self.pair.as_mut().expect("a pair is running");
                    pair.pending.pop_front();
                    let marked = pair.executor_marked_done;
                    pair.pending
                        .push_back(Step::Executor(handoff_prompt(&text, marked)));
                }
                Step::Executor(prompt) => {
                    // The budget is a hard cap: an interjection at the boundary must not let a
                    // hundred-and-first executor turn run.
                    if self
                        .pair
                        .as_ref()
                        .is_some_and(|pair| pair.rounds >= MAX_ROUNDS)
                    {
                        self.pair_finish(Outcome::Budget);
                        return Ok((String::new(), Stop::Completed));
                    }
                    let round = self.pair.as_ref().map_or(1, |pair| pair.rounds + 1);
                    self.pair_header(Role::Executor, &format!("round {round}"));
                    let text = self
                        .pair_run(Role::Executor, &prompt, &[])
                        .await
                        .map_err(|e| anyhow!("the executor's turn failed: {e:#}"))?;
                    let pair = self.pair.as_mut().expect("a pair is running");
                    pair.pending.pop_front();
                    pair.rounds = round;
                    pair.executor_marked_done = is_done(&text);
                    pair.pending.push_back(Step::MentorReview(text));
                }
                Step::MentorReview(report) => {
                    let round = self.pair.as_ref().map_or(0, |pair| pair.rounds);
                    self.pair_header(Role::Mentor, &format!("reviewing round {round}"));
                    let text = self
                        .pair_run(Role::Mentor, &review_prompt(round, &report), &[])
                        .await
                        .map_err(|e| anyhow!("the mentor's review failed: {e:#}"))?;
                    if is_done(&text) {
                        self.pair_finish(Outcome::Done);
                        return Ok((String::new(), Stop::Completed));
                    }
                    let budget_out = self
                        .pair
                        .as_ref()
                        .is_some_and(|pair| pair.rounds >= MAX_ROUNDS);
                    if budget_out {
                        self.pair_finish(Outcome::Budget);
                        return Ok((String::new(), Stop::Completed));
                    }
                    let pair = self.pair.as_mut().expect("a pair is running");
                    pair.pending.pop_front();
                    let marked = pair.executor_marked_done;
                    pair.pending
                        .push_back(Step::Executor(handoff_prompt(&text, marked)));
                }
            }
        }
    }

    /// Runs one role's turn; the other role's agent is untouched. An empty turn breaks the
    /// protocol (a plan, report or review of nothing), so it fails the drive and the
    /// terminal pauses the pair where it stands.
    async fn pair_run(&mut self, role: Role, prompt: &str, images: &[Image]) -> Result<String> {
        let pair = self.pair.as_mut().expect("a pair is running");
        let child = match role {
            Role::Mentor => pair.mentor.as_mut().expect("the mentor runs"),
            Role::Executor => pair.executor.as_mut().expect("the executor runs"),
        };
        let (text, _) = child.run(prompt, images).await?;
        if text.trim().is_empty() {
            bail!(
                "the {} ended its turn with no reply",
                role.label().to_lowercase()
            );
        }
        Ok(text)
    }

    /// Prints the role header a turn shows under.
    fn pair_header(&mut self, role: Role, what: &str) {
        let Some(pair) = self.pair.as_ref() else {
            return;
        };
        let config = &pair.config;
        let (model, effort) = match role {
            Role::Mentor => (&config.mentor_model, &config.mentor_effort),
            Role::Executor => (&config.executor_model, &config.executor_effort),
        };
        let header = format!("{} · {model} ({effort}) — {what}", role.label());
        *pair.ctl.progress.borrow_mut() = format!("round {} · {header}", pair.rounds.max(1));
        (self.sink)(Event::PairTurn {
            role,
            model: model.clone(),
            effort: effort.clone(),
            what: what.to_string(),
        });
    }

    /// Answers the tool calls an interruption left without results in both roles, so either
    /// resumes with a valid history.
    pub fn pair_recover(&mut self) -> Result<()> {
        let Some(pair) = self.pair.as_mut() else {
            return Ok(());
        };
        if let Some(mentor) = pair.mentor.as_mut() {
            mentor.recover()?;
        }
        if let Some(executor) = pair.executor.as_mut() {
            executor.recover()?;
        }
        Ok(())
    }

    /// Hands the queued interjections to the mentor as a replan: whatever was queued is
    /// dropped, and the mentor plans again from its full context. True when any waited.
    pub fn pair_interject(&mut self) -> bool {
        let Some(pair) = self.pair.as_mut() else {
            return false;
        };
        if pair.outcome.is_some() {
            // An interjection that raced the done mark: the pair is over.
            pair.ctl.interject.borrow_mut().clear();
            return false;
        }
        let steered: Vec<Steered> = pair.ctl.interject.borrow_mut().drain(..).collect();
        if steered.is_empty() {
            return false;
        }
        let images: Vec<Image> = steered
            .iter()
            .flat_map(|(_, images)| images.clone())
            .collect();
        let messages: Vec<String> = steered.into_iter().map(|(text, _)| text).collect();
        pair.pending.clear();
        pair.pending
            .push_back(Step::MentorPlan(replan_prompt(&messages), images));
        true
    }
}
