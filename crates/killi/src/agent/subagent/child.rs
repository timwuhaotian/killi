//! A subagent of its own: the same model and prompt as its parent, its tools without the two
//! only the main session can use, one level down.

use super::*;

impl Agent {
    /// Adds to this agent's counts what its subagents had used when they were cut off: a turn
    /// the user interrupts drops the ones still working, and their requests were made all the
    /// same. For the terminal after such a turn; the next turn does it too.
    pub fn count_cut_off(&mut self) {
        let left = self.cut_off.take();
        add_stats(&mut self.stats, &left);
    }

    /// A subagent ready to run `prompt`, or why it couldn't start.
    pub(super) fn child(
        &mut self,
        label: &str,
        slot: Option<Slot>,
        fork: bool,
        prompt: String,
    ) -> Job {
        let route = Route::default();
        self.subagent(label, slot, fork, &route)
            .map(|agent| Child {
                agent,
                sent: child_prompt(&prompt),
                route,
            })
            .map_err(|e| tools::Output::error(format!("Could not start the subagent: {e:#}")))
    }

    /// The tools a child of this agent runs with: the session's list without `advisor` and
    /// `exit_plan_mode`. Both refuse every call below the main session (only it consults the
    /// advisor and leaves plan mode), so offering them only drew refused calls: 3 of the last
    /// 50 sessions' 7 `advisor` calls. The parent's own list stays as it started, so its
    /// cached prefix doesn't change. A fork still inherits the parent's history, where a reply
    /// may have called `advisor`: a call to a tool the list no longer offers, as a session
    /// resumed without the advisor it once had already sends.
    pub(in crate::agent) fn child_tools(&self) -> Rc<Vec<Value>> {
        Rc::new(
            self.tools
                .iter()
                .filter(|tool| {
                    !matches!(
                        tool["function"]["name"].as_str(),
                        Some(tools::route::ADVISOR | tools::route::EXIT_PLAN_MODE)
                    )
                })
                .cloned()
                .collect(),
        )
    }

    /// A subagent with the same model and system prompt, and `child_tools`. The tools are part
    /// of a cached prefix, so its first request doesn't reuse the parent's; the children of one
    /// session share a prefix from there on. A fork also starts with this conversation so far,
    /// already accounted as billed, so its size isn't estimated a second time on top of the
    /// parent's billing.
    pub(in crate::agent) fn subagent(
        &mut self,
        label: &str,
        slot: Option<Slot>,
        fork: bool,
        route: &Route,
    ) -> Result<Agent> {
        self.children += 1;
        let (mut session, used) = self.session.child(self.children)?;
        self.children = used;
        let tools = self.child_tools();
        let history: Vec<Value> = if fork {
            self.messages[..self.current_reply].to_vec()
        } else {
            vec![self.messages[0].clone()]
        };
        let messages = Rc::new(history);
        let (inherited_context, inherited_len) = if fork {
            (self.stats.context, messages.len())
        } else {
            (0, 0)
        };
        session.record(&json!({"type": "session", "id": session.id, "version": env!("CARGO_PKG_VERSION"), "model": self.client.model.alias, "context_window": self.client.model.context_window, "effort": self.client.model.thinking.label(), "tools": *tools}))?;
        session.record(&json!({"type": "compaction", "messages": *messages}))?;
        let mut agent = self.child_agent(
            session,
            messages,
            tools,
            label,
            slot,
            route,
            inherited_context,
            inherited_len,
        );
        // A child reports its plan: it has no `exit_plan_mode` to call, whatever the history
        // it inherited says.
        if self.controls.plan.get() {
            agent.push(json!({"role": "user", "content": CHILD_PLAN_ON}))?;
            agent.plan_announced = true;
        }
        if !fork {
            // A child that starts from the system prompt alone has never heard which model
            // and effort it runs on, so it says them itself on its first step. Nor has it
            // heard of the nested instruction files this conversation was told about, or
            // touched the paths behind the ones still waiting to be told here.
            agent.model_announced = None;
            agent.date = String::new();
            agent.instructions.take_found();
            agent.instructions.forget_told();
        }
        Ok(agent)
    }

    /// A subagent on `messages`, logging to `session`: this agent's model, `tools` and
    /// settings, one level down. `context` and `accounted` say how much of the history is
    /// already billed.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::agent) fn child_agent(
        &self,
        session: Session,
        messages: Rc<Vec<Value>>,
        tools: Rc<Vec<Value>>,
        label: &str,
        slot: Option<Slot>,
        route: &Route,
        inherited_context: u64,
        inherited_len: usize,
    ) -> Agent {
        let sink = route.sink(self.sink.clone(), label.to_string(), slot);
        Agent {
            client: self.client.clone(),
            // A subagent inherits the session's backup, so one the provider rate-limits
            // finishes its work on the backup instead of losing it: the swarm's report
            // still holds every item, and the model that takes over doesn't run it again.
            backup: self.backup.clone(),
            advisor: None,
            tools,
            messages,
            // Its background tasks are its own while it runs; what it leaves running moves to
            // this agent when it ends.
            ctx: Rc::new(self.ctx.detached()),
            cache_key: self.cache_key.clone(),
            session,
            stats: Stats {
                context: inherited_context,
                ..Stats::default()
            },
            controls: Controls {
                // The session's registry, so the git guard knows who else works in the tree.
                background: self.controls.background.clone(),
                steer: Rc::default(),
                plan: self.controls.plan.clone(),
                swarm: Rc::default(),
                verbosity: Rc::default(),
                mode: Rc::default(),
                goal: Rc::default(),
                interactive: false,
                aside: Rc::default(),
                here: self.controls.here.clone(),
                peer_notes: Rc::default(),
            },
            settings: self.settings.clone(),
            swarm_parallel: Cell::new(self.swarm_parallel.get()),
            swarm_cap: Cell::new(0),
            sink,
            ids: self.ids.clone(),
            repeats: HashMap::new(),
            awake: self.awake.clone(),
            near_repeats: NearRepeats::default(),
            deferred_messages: Vec::new(),
            accounted_messages: inherited_len,
            compact_floor: 0,
            swarm_used: 0,
            learned_this_turn: false,
            partial_swarm: None,
            partial_agents: HashMap::new(),
            reasoning_noted: false,
            todos: Vec::new(),
            calls_since_todo: 0,
            plan_announced: self.plan_announced,
            swarm_announced: false,
            concise_announced: false,
            orchestrate_announced: false,
            goal_announced: None,
            model_announced: self.model_announced.clone(),
            peers_announced: Vec::new(),
            interrupted: false,
            failed_on: None,
            depth: self.depth + 1,
            route: route.under(&self.cut_off),
            cut_off: Rc::default(),
            paused: Default::default(),
            children: 0,
            pair: None,
            pair_exec: false,
            current_reply: 0,
            session_started: true,
            date: self.date.clone(),
            snapshot_wait: None,
            #[cfg(target_os = "macos")]
            computer_window: Default::default(),
            #[cfg(target_os = "macos")]
            computer: Default::default(),
            instructions: self.instructions.clone(),
            next_notes: Vec::new(),
            pending_prompt: None,
            hook_notified: RefCell::default(),
        }
    }
}
