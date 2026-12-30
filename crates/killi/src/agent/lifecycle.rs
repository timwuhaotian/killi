use super::*;

fn has_recorded_history(path: &std::path::Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|text| {
        text.lines().any(|line| {
            serde_json::from_str::<serde_json::Value>(line).is_ok_and(|entry| {
                entry["logs"]
                    .as_array()
                    .is_some_and(|logs| !logs.is_empty())
            })
        })
    })
}

fn note_crash_log(session: &Session) {
    if let Ok(mut crash_log) = CRASH_LOG.lock() {
        *crash_log = Some(session.log_path.clone());
    }
}

impl Agent {
    pub fn new(
        client: Client,
        cwd: &Path,
        system: &str,
        tools: Vec<Value>,
        settings: Settings,
        controls: Controls,
        sink: Sink,
    ) -> Result<Self> {
        let session = Session::create(cwd)?;

        controls.steer.borrow_mut().clear();
        controls.goal.borrow_mut().take();
        note_crash_log(&session);
        Self::begin(
            client, cwd, system, tools, settings, controls, sink, session,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn begin(
        client: Client,
        cwd: &Path,
        system: &str,
        tools: Vec<Value>,
        settings: Settings,
        controls: Controls,
        sink: Sink,
        session: Session,
    ) -> Result<Self> {
        let mut agent = Self::assemble(client, cwd, tools, settings, controls, sink, session);
        agent.session.record(&json!({
            "type": "session",
            "id": agent.session.id,
            "version": env!("CARGO_PKG_VERSION"),
            "cwd": cwd,
            "model": agent.client.model.alias,
            "context_window": agent.client.model.context_window,
            "effort": agent.client.model.thinking.label(),
            "tools": *agent.tools,
        }))?;
        agent.push(json!({"role": "system", "content": system}))?;
        Ok(agent)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn resume_reported(
        client: Client,
        backup: Option<Client>,
        cwd: &Path,
        session: Session,
        report: crate::session::LoadReport,
        tools: Vec<Value>,
        settings: Settings,
        controls: Controls,
        sink: Sink,
    ) -> Result<Self> {
        let crate::session::LoadReport {
            mut loaded,
            stats,
            skipped,
            repaired,
        } = report;
        let log = session.log_path.clone();

        *controls.goal.borrow_mut() = loaded.goal.clone();

        controls.steer.borrow_mut().clear();
        note_crash_log(&session);
        let mut agent = Self::assemble(client, cwd, tools, settings, controls, sink, session);
        agent.backup = backup.map(Rc::new);
        agent.plan_announced = last_plan_state(&loaded.messages);
        agent.model_announced = last_model_state(&loaded.messages);
        agent.swarm_announced = swarm::last_swarm_state(&loaded.messages);
        agent
            .swarm_cap
            .set(swarm::last_swarm_cap(&loaded.messages).unwrap_or(0));
        agent.concise_announced = crate::verbosity::last_concise_state(&loaded.messages);
        agent.skydive_announced = skydive::last_skydive_state(&loaded.messages);
        agent.orchestrate_announced = crate::mode::last_orchestrate_state(&loaded.messages);
        for message in &loaded.messages {
            for call in message["tool_calls"].as_array().into_iter().flatten() {
                if let Some(id) = call["id"].as_str() {
                    agent.ids.insert(id.to_string());
                }
            }
        }
        agent.restore_todos(&loaded.messages, loaded.todos.as_ref());
        agent.accounted_messages = loaded.messages.len();
        agent.messages = Rc::new(loaded.messages);
        agent.stats.context = loaded.context;
        agent.prior_stats = stats;

        agent.compact_floor = loaded.floor;

        let current = crate::memory::section(&crate::memory::list());
        let stale = agent
            .messages
            .first()
            .and_then(|message| message["content"].as_str())
            .is_some_and(|text| {
                if current.is_empty() {
                    text.contains("# Memory\n")
                } else {
                    !text.contains(&current)
                }
            });
        if stale {
            agent.note_for_next_prompt(
                "The user's memory changed since this session started; call `memory` with no arguments to read the current list before relying on the prompt's version."
                    .to_string(),
            );
        }
        if repaired > 0 {
            agent.session.record(&json!({
                "type": "compaction",
                "cause": {"dangling_calls": repaired},
                "messages": *agent.messages,
            }))?;
        }
        if skipped > 0 {
            (agent.sink)(Event::Notice(format!(
                "Skipped {skipped} unreadable log {} while resuming; part of the conversation may be missing.",
                if skipped == 1 { "line" } else { "lines" }
            )));
        }
        if let Some(version) = loaded
            .version
            .as_deref()
            .filter(|version| *version != env!("CARGO_PKG_VERSION"))
        {
            (agent.sink)(Event::Notice(format!(
                "This session was started by killi {version}; you are resuming it with killi {}. Its tool calls and settings may not match this build.",
                env!("CARGO_PKG_VERSION")
            )));
        }
        if let Some(logged) = super::restore::logged_cwd(&log)
            && logged.as_path() != cwd
        {
            (agent.sink)(Event::Notice(format!(
                "This session started in {}, but you are in {}. Commands run here. To continue there instead, run: cd {} && killi -r {}",
                logged.display(),
                cwd.display(),
                logged.display(),
                log.display()
            )));
        }

        for id in unanswered(&agent.messages) {
            if let Some(swarm) = loaded.swarms.remove(&id) {
                agent.partial_swarm = Some(PartialSwarm {
                    id,
                    items: swarm.items,
                    results: swarm.results,
                    logs: swarm.logs,
                });
            }
        }
        agent.partial_agents = loaded.agents;

        let last = loaded.background.keys().next_back().copied().unwrap_or(0);
        agent
            .ctx
            .tasks
            .borrow_mut()
            .reserve_through(last.max(loaded.last_task));
        agent.paused = loaded.background;
        let answered = unanswered(&agent.messages).is_empty();
        agent.recover()?;

        if answered && !history::ends_unanswered(&agent.messages) {
            agent.interrupted = false;
        }

        if !agent.controls.interactive && !agent.paused.is_empty() {
            let names: Vec<String> = agent
                .paused
                .iter()
                .map(|(id, record)| format!("task {id} (“{}”)", record.label))
                .collect();
            agent.note_for_next_prompt(format!(
                "Background work you started was paused when this session stopped and is not running now: {}. No report will arrive from it in this run, so don't wait for one.",
                names.join(", ")
            ));
        }
        agent.share();
        Ok(agent)
    }

    pub(super) fn assemble(
        client: Client,
        cwd: &Path,
        tools: Vec<Value>,
        settings: Settings,
        controls: Controls,
        sink: Sink,
        session: Session,
    ) -> Self {
        let settings_files = settings.instruction_files.clone();
        let ctx = tools::Context::new(cwd.to_path_buf(), session.dir.clone());

        let children = session.child_logs();
        ctx.images.set(client.model.capabilities.image_in);
        *ctx.search.borrow_mut() = settings.search.clone();
        let swarm_parallel = Cell::new(settings.swarm_parallel.max(1));
        Self {
            client: Rc::new(client),
            backup: None,
            advisor: None,
            tools: Rc::new(tools),
            messages: Rc::default(),
            ctx: Rc::new(ctx),
            cache_key: session.id.clone(),
            session,
            stats: Stats::default(),
            prior_stats: Stats::default(),
            controls,
            settings: Rc::new(settings),
            budget: None,
            swarm_parallel,
            swarm_cap: Cell::new(0),
            sink,
            ids: HashSet::new(),
            repeats: HashMap::new(),
            awake: Default::default(),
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
            skydive_announced: false,
            orchestrate_announced: false,
            goal_announced: None,
            model_announced: None,
            peers_announced: Vec::new(),
            interrupted: false,
            failed_on: None,
            next_notes: Vec::new(),
            pending_prompt: None,
            hook_notified: RefCell::default(),
            depth: 0,
            route: Default::default(),
            cut_off: Rc::default(),
            paused: Default::default(),
            children,
            current_reply: 0,
            session_started: false,
            date: String::new(),
            snapshot_wait: None,
            #[cfg(target_os = "macos")]
            skydive_window: Default::default(),
            instructions: crate::prompt::Instructions::new(
                cwd,
                &settings_files,
                &crate::memory::path(),
            ),
        }
    }

    pub fn sink(&self) -> Sink {
        self.sink.clone()
    }

    #[allow(dead_code)]
    pub fn set_snapshot_wait(&mut self, wait: oneshot::Receiver<()>) {
        self.snapshot_wait = Some(wait);
    }

    pub fn set_swarm_parallel(&mut self, parallel: usize) {
        self.swarm_parallel.set(parallel.max(1));
    }

    pub fn switch_model(&mut self, client: Client) -> Result<()> {
        self.switch_client(client)
    }

    pub(super) fn switch_client(&mut self, client: Client) -> Result<()> {
        self.ctx.images.set(client.model.capabilities.image_in);
        self.client = Rc::new(client);
        self.compact_floor = 0;
        self.share();
        self.record_model()
    }

    pub fn set_backup(&mut self, client: Client) {
        self.backup = Some(Rc::new(client));
        self.share();
    }

    pub fn clear_backup(&mut self) {
        self.backup = None;
        self.share();
    }

    pub(super) fn armed_backup(&self) -> Option<&Rc<Client>> {
        self.backup
            .as_ref()
            .filter(|backup| backup.model.alias != self.client.model.alias)
    }

    pub fn backup_alias(&self) -> Option<&str> {
        self.armed_backup()
            .map(|client| client.model.alias.as_str())
    }

    pub fn goal(&self) -> Option<crate::goal::Goal> {
        self.controls.goal.borrow().clone()
    }

    pub fn record_recap(&mut self, text: &str) -> Result<()> {
        if text.trim().is_empty() {
            return Ok(());
        }
        self.session.record(&json!({"type": "recap", "text": text}))
    }

    pub fn set_thinking(&mut self, thinking: Thinking) -> Result<()> {
        self.client
            .model
            .capabilities
            .validate_thinking(&self.client.model.alias, &thinking)?;
        let mut client = (*self.client).clone();
        client.model.thinking = thinking;
        self.client = Rc::new(client);
        self.share();
        self.record_model()
    }

    pub(super) fn share(&self) {
        *self.controls.aside.borrow_mut() = Aside {
            client: Some(Rc::new(
                (*self.client)
                    .clone()
                    .with_surface(crate::config::Surface::Utility),
            )),
            backup: self.backup.clone().map(|client| {
                Rc::new(
                    (*client)
                        .clone()
                        .with_surface(crate::config::Surface::Utility),
                )
            }),
            tools: self.tools.clone(),
            settings: Some(self.settings.clone()),
            messages: Rc::downgrade(&self.messages),
            ctx: Rc::downgrade(&self.ctx),
            cache_key: self.cache_key.clone(),
        };
    }

    fn record_model(&mut self) -> Result<()> {
        let model = &self.client.model;
        self.session.record(
            &json!({"type": "model", "model": model.alias, "effort": model.thinking.label()}),
        )
    }

    pub fn client(&self) -> Client {
        (*self.client).clone()
    }

    pub fn thinking(&self) -> &Thinking {
        &self.client.model.thinking
    }

    pub fn set_search(&mut self, search: crate::tools::SearchSettings) {
        let mut settings = (*self.settings).clone();
        settings.search = search.clone();
        self.settings = Rc::new(settings);
        *self.ctx.search.borrow_mut() = search;
        self.share();
    }

    pub fn reload_system(&mut self, system: &str, settings: Settings) -> Result<()> {
        let mut messages = (*self.messages).clone();
        messages[0] = json!({"role": "system", "content": system});
        self.session
            .record(&json!({"type": "compaction", "messages": messages}))?;
        self.messages = Rc::new(messages);
        self.instructions = crate::prompt::Instructions::new(
            &self.ctx.cwd,
            &settings.instruction_files,
            &crate::memory::path(),
        );
        *self.ctx.search.borrow_mut() = settings.search.clone();
        self.swarm_parallel.set(settings.swarm_parallel.max(1));
        self.settings = Rc::new(settings);
        self.share();
        Ok(())
    }

    pub fn model_alias(&self) -> &str {
        &self.client.model.alias
    }

    pub fn model_display(&self) -> &str {
        self.client
            .model
            .display_name
            .as_deref()
            .unwrap_or(&self.client.model.alias)
    }

    pub fn backup_display(&self) -> Option<&str> {
        self.armed_backup()
            .and_then(|c| c.model.display_name.as_deref())
    }

    pub(super) fn fallback_reason(error: &anyhow::Error) -> Option<&'static str> {
        let provider = error.downcast_ref::<ProviderError>()?;
        match provider.kind {
            ErrorKind::Overflow | ErrorKind::Media => None,
            ErrorKind::Refused | ErrorKind::Invalid => None,
            ErrorKind::RateLimited => Some("is rate-limited"),
            ErrorKind::Quota => Some("has spent its quota"),
            ErrorKind::Auth => Some("rejected its credentials"),
            ErrorKind::Transport => Some("can't be reached"),
            ErrorKind::BadResponse => Some("sent an unusable response"),
            ErrorKind::Other => Some("keeps failing"),
        }
    }

    pub fn sees_images(&self) -> bool {
        self.client.model.capabilities.image_in
    }

    pub fn context_window(&self) -> Option<u64> {
        self.client.model.context_window
    }

    pub fn refresh_memory(&mut self) {
        self.instructions.refresh_memory();
    }

    pub fn discard_if_unused(&self) {
        let compacted = |text: &str| text.starts_with(crate::session::COMPACTED_MARK);
        let said = !self.user_prompts().is_empty()
            || self
                .messages
                .iter()
                .skip(1)
                .any(|m| m["role"] != "user" || m["content"].as_str().is_none_or(compacted));
        if said {
            return;
        }
        if self.session.child_logs() > 0 || has_recorded_history(&self.session.log_path) {
            return;
        }
        let intact = crate::session::load_reported(&self.session.log_path)
            .is_ok_and(|report| report.skipped == 0);
        if intact {
            self.session.discard();
        }
    }

    pub fn stop_tasks(&self) -> Vec<String> {
        self.ctx.tasks.borrow_mut().stop_all()
    }

    pub fn session_stats(&self) -> Stats {
        let mut total = Stats::default();
        subagent::add_stats(&mut total, &self.prior_stats);
        subagent::add_stats(&mut total, &self.stats);
        total
    }

    pub fn user_prompts(&self) -> Vec<String> {
        crate::session::user_prompts(&self.messages)
    }
}
