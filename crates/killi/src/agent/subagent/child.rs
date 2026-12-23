use super::*;

impl Agent {
    pub fn count_cut_off(&mut self) {
        let left = self.cut_off.take();
        add_stats(&mut self.stats, &left);
    }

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

    pub(super) fn reserved_child(
        &mut self,
        label: &str,
        slot: Option<Slot>,
        prompt: String,
    ) -> Job {
        let route = Route::default();
        self.unreserved_subagent(label, slot, false, &route)
            .map(|agent| Child {
                agent,
                sent: child_prompt(&prompt),
                route,
            })
            .map_err(|e| tools::Output::error(format!("Could not start the subagent: {e:#}")))
    }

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

    pub(in crate::agent) fn subagent(
        &mut self,
        label: &str,
        slot: Option<Slot>,
        fork: bool,
        route: &Route,
    ) -> Result<Agent> {
        if let Some(budget) = &self.budget {
            budget.admit_subagent()?;
        }
        self.unreserved_subagent(label, slot, fork, route)
    }

    fn unreserved_subagent(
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

        if self.controls.plan.get() {
            agent.push(json!({"role": "user", "content": CHILD_PLAN_ON}))?;
            agent.plan_announced = true;
        }
        if !fork {
            agent.model_announced = None;
            agent.date = String::new();
            agent.instructions.take_found();
            agent.instructions.forget_told();
        }
        Ok(agent)
    }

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
            client: Rc::new(
                (*self.client)
                    .clone()
                    .with_surface(crate::config::Surface::Subagent),
            ),

            backup: self.backup.clone().map(|client| {
                Rc::new(
                    (*client)
                        .clone()
                        .with_surface(crate::config::Surface::Subagent),
                )
            }),
            advisor: None,
            tools,
            messages,

            ctx: Rc::new(self.ctx.detached()),
            cache_key: self.cache_key.clone(),
            session,
            stats: Stats {
                context: inherited_context,
                ..Stats::default()
            },
            controls: Controls {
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
            budget: self.budget.clone(),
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
