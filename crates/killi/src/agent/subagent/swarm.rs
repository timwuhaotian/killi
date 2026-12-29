use crate::{session::BgRecord, swarm};

use super::group::{Step, steered};
use super::*;

impl Agent {
    pub fn has_paused_swarm(&self) -> bool {
        !self.controls.background.borrow().paused_swarms.is_empty()
    }

    pub fn resume_swarm(&mut self) -> Result<u32> {
        let record = self
            .controls
            .background
            .borrow()
            .paused_swarms
            .last()
            .map(|(_, record)| record.clone())
            .ok_or_else(|| anyhow!("No paused swarm to resume."))?;
        let id = self.restart_swarm(record)?;
        self.controls.background.borrow_mut().paused_swarms.pop();
        Ok(id)
    }

    pub(in crate::agent) async fn run_swarm(&mut self, id: &str, call: &ToolCall) -> tools::Output {
        let (mut report, args) = self.swarm_call(id, call).await;
        match args {
            Some(args) => self.post_hook("agent_swarm", &args, &mut report).await,
            None => neutralize_in_place(&mut report.text),
        }
        report
    }

    async fn swarm_call(&mut self, id: &str, call: &ToolCall) -> (tools::Output, Option<Value>) {
        self.stats.tool_calls += 1;
        let args = match parse_args(call) {
            Ok(args) => args,
            Err(why) => {
                self.tool_start(id, "agent_swarm", "agent_swarm (invalid arguments)");
                return (invalid_arguments(call, &why, false), None);
            }
        };
        self.tool_start(
            id,
            "agent_swarm",
            &tools::summary("agent_swarm", &args, &self.ctx.cwd),
        );
        let before = self
            .hook(
                "PreToolUse",
                Some("agent_swarm"),
                tool_payload("agent_swarm", &args, None),
            )
            .await;
        if let Some(reason) = before.block {
            let blocked = format!("A hook blocked this call: {reason}");
            return (tools::Output::error(blocked), None);
        }
        let prompts = match swarm::prompts(&args) {
            Ok(prompts) => prompts,
            Err(why) => return (tools::Output::error(why), None),
        };
        if let Err(why) = reserve_swarm(self.swarm_used, prompts.len()) {
            return (tools::Output::error(why), None);
        }
        if let Some(budget) = &self.budget
            && let Err(reason) = budget.admit_subagents(prompts.len())
        {
            return (
                tools::Output::error(format!("Could not start the swarm: {reason}.")),
                None,
            );
        }
        self.swarm_used += prompts.len();
        let description = args["description"]
            .as_str()
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .unwrap_or("swarm")
            .to_string();
        let items: Vec<String> = prompts.iter().map(|(item, _)| item.clone()).collect();
        let mut jobs = Vec::new();
        for (n, (_, prompt)) in prompts.into_iter().enumerate() {
            let slot = Slot {
                swarm: id.into(),
                index: n,
            };
            jobs.push(self.reserved_child(
                &format!("{description} #{}", n + 1),
                Some(slot),
                prompt,
            ));
        }

        let logs: Vec<String> = jobs
            .iter()
            .map(|job| match job {
                Ok(child) => log_name(&child.agent),
                Err(_) => String::new(),
            })
            .collect();
        let since = Instant::now();
        let crew = Crew::new(jobs, self.swarm_parallel.get(), self.ctx.clone());
        let record = BgRecord {
            label: description.clone(),
            items: items.clone(),
            logs: logs.clone(),
            sent: crew
                .meta
                .iter()
                .map(|m| m.as_ref().map(|m| m.sent.clone()).unwrap_or_default())
                .collect(),
        };
        if self.orchestrating() {
            let report = self.move_swarm(crew, record, false, since);
            return (report, Some(args));
        }
        let _ = self
            .session
            .record(&json!({"type": "swarm", "id": id, "items": items, "logs": logs}));
        self.partial_swarm = Some(PartialSwarm {
            id: id.into(),
            items: items.clone(),
            results: vec![None; items.len()],
            logs: logs.clone(),
        });
        (self.sink)(Event::Swarm {
            id: id.into(),
            description: description.clone(),
            items: items.clone(),
        });
        let checkpoint = self.background_ready().then(|| {
            let mut registry = self.controls.background.borrow_mut();
            let index = registry.paused_swarms.len();
            registry.paused_swarms.push((Some(id.into()), record));
            index
        });
        let steer = self.controls.steer.clone();
        let mut crew = crew;
        loop {
            let step = if checkpoint.is_some() {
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
                Step::Steered => {
                    let (_, record) = self
                        .controls
                        .background
                        .borrow_mut()
                        .paused_swarms
                        .remove(checkpoint.expect("steering requires background work"));
                    self.partial_swarm = None;
                    let report = self.move_swarm(crew, record, true, since);
                    return (report, Some(args));
                }
            };
            let index = done.index;
            let output = self.child_ended(done.output, done.stats.as_ref());
            if let Some(partial) = &mut self.partial_swarm
                && let Some(result) = partial.results.get_mut(index)
            {
                *result = Some((output.text.clone(), output.is_error));
                let _ = self.session.record(&json!({
                    "type": "swarm_result",
                    "id": partial.id,
                    "index": index,
                    "is_error": output.is_error,
                    "text": output.text,
                }));
            }
            crew.store(index, output);
        }
        if let Some(index) = checkpoint
            && !crew.limited()
        {
            self.controls
                .background
                .borrow_mut()
                .paused_swarms
                .remove(index);
        }
        let children = crew.finish();
        let logs = unrun_logs(logs, &children.unrun);
        let report = swarm::report(
            &self.ctx,
            &items,
            &children.outputs,
            &logs,
            MAX_RESULT_BYTES,
        );
        (report, Some(args))
    }

    fn move_swarm(
        &mut self,
        mut crew: Crew,
        record: BgRecord,
        by_message: bool,
        since: Instant,
    ) -> tools::Output {
        let steers = crew.live_steers();
        let metas = std::mem::take(&mut crew.meta);
        let done_so_far = crew.done();
        let (work, partial) = swarm_work(
            crew,
            self.ctx.clone(),
            record.clone(),
            self.controls.background.clone(),
        );
        let id = self.launch(
            BgStart {
                label: record.label,
                members: record.items.len(),
                logs: record.logs,
                sent: record.sent,
                items: record.items,
                steers,
                started: by_message,
                since,
                partial: Some(partial),
            },
            work,
        );
        if let Some(task) = self.controls.background.borrow_mut().tasks.get_mut(&id) {
            task.finished_members = done_so_far;
        }
        for meta in metas.into_iter().flatten() {
            meta.route
                .detach(&self.controls.background, id, Some(meta.steer.clone()));
        }
        moved_note(id, by_message)
    }
}

fn unrun_logs(logs: Vec<String>, unrun: &[usize]) -> Vec<String> {
    logs.into_iter()
        .enumerate()
        .map(|(n, log)| {
            if unrun.contains(&n) {
                String::new()
            } else {
                log
            }
        })
        .collect()
}

const STOPPED_MEMBER: &str = "Stopped with its task before it finished.";

pub(in crate::agent) fn swarm_work(
    mut crew: Crew,
    ctx: Rc<tools::Context>,
    record: BgRecord,
    registry: Rc<RefCell<background::Background>>,
) -> (BgWork, Partial) {
    let results = crew.results();
    let spent: Rc<RefCell<Stats>> = Rc::default();
    let report: Box<dyn Fn() -> Option<tools::Output>> = {
        let (ctx, items, logs) = (ctx.clone(), record.items.clone(), record.logs.clone());
        Box::new(move || {
            let results = results.borrow();
            if results.iter().flatten().count() == 0 {
                return None;
            }
            let outputs: Vec<tools::Output> = results
                .iter()
                .map(|result| match result {
                    Some(output) if output.is_error => tools::Output::error(output.text.clone()),
                    Some(output) => tools::Output::ok(output.text.clone()),
                    None => tools::Output::error(STOPPED_MEMBER),
                })
                .collect();
            Some(swarm::report(
                &ctx,
                &items,
                &outputs,
                &logs,
                MAX_RESULT_BYTES,
            ))
        })
    };
    let partial = Partial {
        report,
        spent: spent.clone(),
    };
    let work: BgWork = Box::pin(async move {
        while let Some(done) = crew.next().await {
            if let Some(used) = &done.stats {
                add_stats(&mut spent.borrow_mut(), used);
            }
            crew.store(done.index, done.output);
        }
        if crew.limited() {
            registry
                .borrow_mut()
                .paused_swarms
                .push((None, record.clone()));
        }
        let children = crew.finish();
        let logs = unrun_logs(record.logs, &children.unrun);
        let report = swarm::report(
            &ctx,
            &record.items,
            &children.outputs,
            &logs,
            MAX_RESULT_BYTES,
        );
        (report, spent.take())
    });
    (work, partial)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::tests::{idle_agent, ok, recording_stub, sse, test_client_at};

    #[tokio::test(flavor = "current_thread")]
    async fn resumed_swarm_keeps_shared_findings_once_for_running_and_queued_children() {
        let controls = Controls {
            interactive: true,
            ..Controls::default()
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        controls.background.borrow_mut().attach(tx);
        let mut agent = idle_agent("shared-swarm", controls, Rc::new(|_| {}));
        agent.swarm_parallel.set(1);
        agent
            .push(json!({"role": "system", "content": "sys"}))
            .unwrap();
        agent
            .push(json!({"role": "user", "content": "parent-only detail"}))
            .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        agent.client = Rc::new(test_client_at("test", &url));
        let context = "src/router.rs:21 dispatches {{item}}";
        let call = ToolCall {
            extra_content: None,
            id: "s".into(),
            name: "agent_swarm".into(),
            arguments: json!({
                "prompt_template": "Review {{item}}",
                "items": ["alpha.rs", "beta.rs"],
                "shared_context": context,
            })
            .to_string(),
        };
        tokio::select! {
            result = listener.accept() => { result.unwrap(); }
            output = agent.run_swarm("s", &call) => panic!("{}", output.text),
            () = tokio::time::sleep(Duration::from_secs(5)) => panic!("first request never started"),
        }
        let (url, seen) = recording_stub(vec![ok(&sse("done Status: ready", "stop")); 2]).await;
        agent.client = Rc::new(test_client_at("test", &url));
        let id = agent.resume_swarm().unwrap();
        assert_eq!(rx.try_recv().unwrap().await, id);
        let requests = seen.lock().unwrap();
        assert_eq!(requests.len(), 2);
        for (request, own, other) in [
            (&requests[0], "alpha.rs", "beta.rs"),
            (&requests[1], "beta.rs", "alpha.rs"),
        ] {
            assert_eq!(request.matches(context).count(), 1);
            assert_eq!(request.matches(own).count(), 1);
            assert!(!request.contains(other));
            assert!(!request.contains("parent-only detail"));
        }
    }
}
