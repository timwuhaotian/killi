//! A group of `agent` calls run together: in the foreground until the user sends a message,
//! which moves what is left to the background.

use super::*;

const MAX_PARALLEL_AGENTS: usize = 4;

/// One step of a group running in the foreground: a member ended, or the user sent a message.
pub(super) enum Step {
    Ended(Option<ChildDone>),
    Steered,
}

/// Resolves once the user has a message waiting.
pub(super) async fn steered(steer: &RefCell<VecDeque<Steered>>) {
    while steer.borrow().is_empty() {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

impl Agent {
    /// Runs a group of `agent` calls in parallel and returns each one's result as history
    /// stores it (see `post_hook`).
    /// Hooks see each call like any other: a blocked call reports why instead of starting. In
    /// orchestrate mode every call starts in the background at once; otherwise the group runs
    /// in the foreground until the user sends a message, which moves what is left there.
    pub(in crate::agent) async fn run_subagents(
        &mut self,
        group: &[(String, ToolCall)],
    ) -> Vec<tools::Output> {
        let orchestrate = self.orchestrating();
        let mut jobs = Vec::new();
        let mut labels = Vec::new();
        let mut hooked: Vec<Option<Value>> = Vec::new();
        for (id, call) in group {
            self.stats.tool_calls += 1;
            let args = match parse_args(call) {
                Ok(args) => args,
                Err(why) => {
                    self.tool_start(id, "agent", "agent (invalid arguments)");
                    jobs.push(Err(invalid_arguments(call, &why, false)));
                    labels.push(String::new());
                    hooked.push(None);
                    continue;
                }
            };
            let label = args["description"]
                .as_str()
                .unwrap_or("subagent")
                .to_string();
            labels.push(label.clone());
            self.tool_start(id, "agent", &tools::summary("agent", &args, &self.ctx.cwd));
            let before = self
                .hook(
                    "PreToolUse",
                    Some("agent"),
                    tool_payload("agent", &args, None),
                )
                .await;
            if let Some(reason) = before.block {
                jobs.push(Err(tools::Output::error(format!(
                    "A hook blocked this call: {reason}"
                ))));
                hooked.push(None);
                continue;
            }
            let prompt = args["prompt"].as_str().unwrap_or_default().to_string();
            if prompt.trim().is_empty() {
                jobs.push(Err(tools::Output::error("agent needs a `prompt`.")));
                hooked.push(None);
            } else {
                hooked.push(Some(args.clone()));
                // In orchestrate mode the main agent keeps the conversation, so a subagent
                // starts from it unless told otherwise.
                let fork = args["fork"].as_bool().unwrap_or(orchestrate);
                jobs.push(self.child(&label, None, fork, prompt));
            }
        }
        let ids: Vec<String> = group.iter().map(|(id, _)| id.clone()).collect();
        let mut outputs = if orchestrate {
            self.detach_agents(jobs, &labels)
        } else {
            self.run_agent_group(jobs, &labels, &ids).await
        };
        for ((args, output), id) in hooked.into_iter().zip(outputs.iter_mut()).zip(&ids) {
            let note = match &args {
                Some(args) => self.hook_note("agent", args, &output.text).await,
                None => None,
            };
            if args.is_some() || !self.partial_agents.contains_key(id) {
                self.save_agent_result(id, output);
            }
            neutralize_in_place(&mut output.text);
            if let Some(note) = note {
                output.text.push_str(&note);
            }
        }
        outputs
    }

    /// Whether this call starts its subagents in the background: orchestrate mode in a session
    /// that takes background work.
    pub(in crate::agent) fn orchestrating(&self) -> bool {
        self.background_ready() && self.controls.mode.get() == crate::mode::Mode::Orchestrate
    }

    /// Runs `agent` calls in the foreground, `MAX_PARALLEL_AGENTS` at once. A message from the
    /// user meanwhile moves every member still working to the background.
    async fn run_agent_group(
        &mut self,
        jobs: Vec<Job>,
        labels: &[String],
        ids: &[String],
    ) -> Vec<tools::Output> {
        let yields = self.background_ready();
        let steer = self.controls.steer.clone();
        let since = Instant::now();
        let mut crew = Crew::new(jobs, MAX_PARALLEL_AGENTS, self.ctx.clone());
        loop {
            let step = if yields {
                tokio::select! {
                    done = crew.next() => Step::Ended(done),
                    () = steered(&steer) => Step::Steered,
                }
            } else {
                Step::Ended(crew.next().await)
            };
            let done = match step {
                Step::Ended(Some(done)) => done,
                Step::Ended(None) => break,
                Step::Steered => return self.move_agents(crew, labels, since),
            };
            let output = self.child_ended(done.output, done.stats.as_ref());
            if let Some(id) = ids.get(done.index) {
                self.save_agent_result(id, &output);
            }
            crew.store(done.index, output);
        }
        crew.finish().outputs
    }

    /// A member's report with its counts on the screen, its usage added to this agent's.
    pub(super) fn child_ended(
        &mut self,
        mut output: tools::Output,
        stats: Option<&Stats>,
    ) -> tools::Output {
        if let Some(stats) = stats {
            add_stats(&mut self.stats, stats);
            if !output.is_error {
                output = output.brief(format!(
                    "{} requests, {} tool calls",
                    stats.requests, stats.tool_calls
                ));
            }
        }
        output
    }

    /// Moves every member of a foreground `agent` group that hasn't ended to the background,
    /// each as a task of its own, and returns the group's results: reports for the ones that
    /// ended, the task for each that moved.
    fn move_agents(
        &mut self,
        mut crew: Crew,
        labels: &[String],
        since: Instant,
    ) -> Vec<tools::Output> {
        let mut metas = std::mem::take(&mut crew.meta);
        let (outputs, unfinished) = crew.split();
        let mut outputs: Vec<tools::Output> = outputs
            .into_iter()
            .map(|output| output.unwrap_or_else(|| tools::Output::error("No result.")))
            .collect();
        for (index, member) in unfinished {
            let started = matches!(member, Unfinished::Started(_));
            let work: BgWork = match member {
                Unfinished::Started(tagged) => Box::pin(async move { ended(tagged.await) }),
                Unfinished::Waiting(job) => match *job {
                    Err(output) => {
                        outputs[index] = output;
                        continue;
                    }
                    job => {
                        let parent = self.ctx.clone();
                        Box::pin(async move { ended(tag(index, job, parent).await) })
                    }
                },
            };
            outputs[index] = self.detach(
                labels.get(index).cloned().unwrap_or_default(),
                metas.get_mut(index),
                work,
                started,
                true,
                since,
            );
        }
        outputs
    }

    /// Starts every `agent` call of a group in the background (orchestrate mode).
    fn detach_agents(&mut self, jobs: Vec<Job>, labels: &[String]) -> Vec<tools::Output> {
        let mut outputs = Vec::new();
        for (index, job) in jobs.into_iter().enumerate() {
            let child = match job {
                Ok(child) => child,
                Err(output) => {
                    outputs.push(output);
                    continue;
                }
            };
            let mut meta = Some(crew::Meta {
                route: child.route.clone(),
                steer: child.agent.controls.steer.clone(),
                log: log_name(&child.agent),
                sent: child.sent.clone(),
            });
            let parent = self.ctx.clone();
            let work: BgWork = Box::pin(async move { ended(tag(index, Ok(child), parent).await) });
            outputs.push(self.detach(
                labels.get(index).cloned().unwrap_or_default(),
                Some(&mut meta),
                work,
                false,
                false,
                Instant::now(),
            ));
        }
        outputs
    }

    /// Launches one `agent` call's work as a background task, points its events there, and
    /// returns the call's result.
    fn detach(
        &mut self,
        label: String,
        meta: Option<&mut Option<crew::Meta>>,
        work: BgWork,
        started: bool,
        by_message: bool,
        since: Instant,
    ) -> tools::Output {
        let meta = meta.and_then(Option::take);
        let id = self.launch(
            BgStart {
                label: label.clone(),
                members: 1,
                logs: meta.iter().map(|meta| meta.log.clone()).collect(),
                sent: meta.iter().map(|meta| meta.sent.clone()).collect(),
                items: Vec::new(),
                steers: meta.iter().map(|meta| meta.steer.clone()).collect(),
                started,
                since,
                partial: None,
            },
            work,
        );
        if let Some(meta) = meta {
            meta.route
                .detach(&self.controls.background, id, Some(meta.steer.clone()));
        }
        // Its calls in flight leave the screen's running rows; the registry follows it now.
        (self.sink)(Event::Sub {
            label,
            slot: None,
            event: Box::new(Event::Detached),
        });
        moved_note(id, by_message)
    }

    fn save_agent_result(&mut self, id: &str, output: &tools::Output) {
        self.partial_agents
            .insert(id.to_string(), (output.text.clone(), output.is_error));
        if let Err(error) = self.session.record(&json!({
            "type": "agent_result", "id": id, "text": output.text, "is_error": output.is_error
        })) {
            (self.sink)(Event::Notice(format!(
                "Could not save agent result for {id}; it may be lost on resume: {error:#}"
            )));
        }
    }
}

/// A background member's report and usage, from how it ended.
fn ended(done: ChildDone) -> (tools::Output, Stats) {
    (done.output, done.stats.unwrap_or_default())
}
