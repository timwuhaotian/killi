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
        let worker = if fork {
            None
        } else {
            self.settings.worker.fresh(&self.client)?
        };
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
        let model = &worker.as_ref().unwrap_or(&self.client).model;
        session.record(&json!({
            "type": "session", "id": session.id, "version": env!("CARGO_PKG_VERSION"),
            "model": model.alias, "context_window": model.context_window,
            "effort": model.thinking.label(), "tools": *tools, "worker_override": worker.is_some(),
        }))?;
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

        if let Some(client) = worker {
            agent.set_child_client(client);
        }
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

    fn set_child_client(&mut self, client: Rc<Client>) {
        self.ctx.images.set(client.model.capabilities.image_in);
        self.client = client;
    }

    pub(in crate::agent) fn restore_child_choice(
        &mut self,
        choice: &crate::session::Choice,
    ) -> Result<()> {
        self.model_announced = last_model_state(&self.messages);
        let Some(alias) = choice.model.as_deref() else {
            return Ok(());
        };
        let mut client = if self.client.model.alias == alias {
            self.client.clone()
        } else if let Some(backup) = self.backup.as_ref().filter(|c| c.model.alias == alias) {
            backup.clone()
        } else if let Worker::Model { client, efforts } = &self.settings.worker
            && client.model.alias == alias
        {
            if let Some(value) = &choice.effort
                && !efforts.contains(value)
                && client.model.thinking.label() != value
            {
                bail!("saved effort `{value}` is unavailable for worker `{alias}`");
            }
            client.clone()
        } else {
            bail!(
                "saved subagent model `{alias}` is no longer the parent, worker_model or backup_model; refusing to send its history to another model"
            );
        };
        if let Some(value) = &choice.effort {
            let thinking = Thinking::parse(value);
            client
                .model
                .capabilities
                .validate_thinking(alias, &thinking)?;
            Rc::make_mut(&mut client).model.thinking = thinking;
        }
        self.set_child_client(client);
        Ok(())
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
            prior_stats: Stats::default(),
            controls: Controls {
                background: self.controls.background.clone(),
                steer: Rc::default(),
                plan: self.controls.plan.clone(),
                swarm: Rc::default(),
                verbosity: Rc::default(),
                mode: Rc::default(),
                skydive: Rc::default(),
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
            skydive_announced: false,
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
            current_reply: 0,
            session_started: true,
            date: self.date.clone(),
            snapshot_wait: None,
            #[cfg(target_os = "macos")]
            skydive_window: Default::default(),
            instructions: self.instructions.clone(),
            next_notes: Vec::new(),
            pending_prompt: None,
            hook_notified: RefCell::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::tests::{idle_agent, ok, recording_stub, sse, test_client_at};
    use crate::session::{Choice, load_reported};

    fn parent(worker: &str, url: &str) -> Agent {
        let config = toml::from_str(&format!(
            "{worker}\n\
             [providers.local]\ntype = 'openai'\napi_key = 'test'\nbase_url = '{url}'\n\
             [models.test]\nprovider = 'local'\nmodel = 'test'\n\
             [models.fast]\nprovider = 'local'\nmodel = 'fast-id'\nmax_context_size = 32000\n\
             capabilities = {{ image_in = true }}\nsupport_efforts = ['low', 'high']\ndefault_effort = 'high'"
        )).unwrap();
        let mut parent = idle_agent("worker", Controls::default(), Rc::new(|_| {}));
        Rc::make_mut(&mut parent.settings).worker = Worker::resolve(&config).unwrap();
        parent
            .push(json!({"role": "system", "content": "fixed"}))
            .unwrap();
        parent
            .push(json!({"role": "user", "content": "private history"}))
            .unwrap();
        parent.current_reply = parent.messages.len();
        parent.stats.context = 99;
        parent
    }

    #[test]
    fn worker_overrides_are_independent_and_forks_keep_the_parent() {
        for (config, model, effort) in [
            ("", "test", "off"),
            ("worker_effort = 'low'", "test", "low"),
            ("worker_model = 'fast'", "fast", "high"),
            (
                "worker_model = 'fast'\nworker_effort = 'low'",
                "fast",
                "low",
            ),
        ] {
            let mut parent = parent(config, "http://127.0.0.1:1");
            let child = parent
                .subagent("fresh", None, false, &Route::default())
                .unwrap();
            assert_eq!(child.model_alias(), model);
            assert_eq!(child.thinking().label(), effort);
            assert_eq!(child.ctx.images.get(), model == "fast");
            assert_eq!(child.messages.as_slice(), &parent.messages[..1]);
            assert_eq!(child.cache_key, parent.cache_key);
            assert_eq!(child.stats.context, 0);
            let fork = parent
                .subagent("fork", None, true, &Route::default())
                .unwrap();
            assert_eq!(fork.model_alias(), "test");
            assert_eq!(fork.thinking(), &Thinking::Off);
            assert_eq!(fork.messages, parent.messages);
            assert_eq!(fork.stats.context, 99);
            assert!(!parent.ctx.images.get());
        }
    }

    #[tokio::test]
    async fn swarm_worker_sends_and_logs_its_own_choice_and_shares_the_budget() {
        let reply = "data: {\"choices\":[{\"delta\":{\"content\":\"done\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":2}}\n\ndata: [DONE]\n\n";
        let (url, bodies) = recording_stub(vec![ok(reply)]).await;
        let mut parent = parent("worker_model = 'fast'\nworker_effort = 'low'", &url);
        Rc::make_mut(&mut parent.settings).budget.tokens = Some(12);
        parent.begin_budget();
        let mut child = parent
            .reserved_child("swarm", None, "do it".into())
            .ok()
            .unwrap()
            .agent;
        child.run("do it", &[]).await.unwrap();
        let body: Value = serde_json::from_str(&bodies.lock().unwrap()[0]).unwrap();
        assert_eq!(body["model"], "fast-id");
        assert_eq!(body["reasoning_effort"], "low");
        assert!(!body.to_string().contains("private history"));
        assert_eq!(child.stats.requests, 1);
        assert_eq!(
            parent.budget.as_ref().unwrap().exhausted(),
            Some(budget::BudgetExhausted::Tokens)
        );
        let log = std::fs::read_to_string(&child.session.log_path).unwrap();
        let records: Vec<Value> = log
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(records[0]["model"], "fast");
        assert_eq!(records[0]["context_window"], 32000);
        assert_eq!(records[0]["effort"], "low");
        assert!(
            records
                .iter()
                .any(|entry| entry["type"] == "usage" && entry["model"] == "fast")
        );
    }

    #[test]
    fn recovery_uses_the_logged_choice_not_the_new_worker_default() {
        let mut original = parent(
            "worker_model = 'fast'\nworker_effort = 'low'",
            "http://127.0.0.1:1",
        );
        let worker = original
            .subagent("worker", None, false, &Route::default())
            .unwrap();
        let loaded = load_reported(&worker.session.log_path).unwrap().loaded;
        assert!(loaded.worker_override);
        let saved = loaded.choice;
        let mut parent = parent("worker_model = 'fast'", "http://127.0.0.1:1");
        let mut recovered = parent
            .subagent("fork", None, true, &Route::default())
            .unwrap();
        let fork = load_reported(&recovered.session.log_path).unwrap().loaded;
        assert!(!fork.worker_override);
        recovered.restore_child_choice(&fork.choice).unwrap();
        assert_eq!(recovered.model_alias(), "test");
        recovered.restore_child_choice(&Choice::default()).unwrap();
        assert_eq!(recovered.model_alias(), "test");
        recovered
            .restore_child_choice(&Choice {
                model: Some("gone".into()),
                effort: None,
            })
            .unwrap_err();
        recovered.messages = worker.messages.clone();
        recovered.restore_child_choice(&saved).unwrap();
        assert_eq!(recovered.model_alias(), "fast");
        assert_eq!(recovered.thinking().label(), "low");
        assert!(recovered.ctx.images.get());
    }

    #[tokio::test]
    async fn a_worker_falls_back_without_switching_the_parent() {
        let failure = "HTTP/1.1 401 Unauthorized\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}";
        let (url, _) = recording_stub(vec![failure.into()]).await;
        let (backup, _) = recording_stub(vec![ok(&sse("backup reply", "stop"))]).await;
        let mut parent = parent("worker_model = 'fast'", &url);
        parent.set_backup(test_client_at("backup", &backup));
        let mut child = parent
            .subagent("worker", None, false, &Route::default())
            .unwrap();
        assert_eq!(child.request(None).await.unwrap().text, "backup reply");
        assert_eq!(child.model_alias(), "backup");
        assert_eq!(parent.model_alias(), "test");
        let saved = load_reported(&child.session.log_path)
            .unwrap()
            .loaded
            .choice;
        let mut recovered = parent
            .subagent("recovered", None, true, &Route::default())
            .unwrap();
        recovered.restore_child_choice(&saved).unwrap();
        assert_eq!(recovered.model_alias(), "backup");
        assert_eq!(recovered.backup_alias(), None);
    }
}
