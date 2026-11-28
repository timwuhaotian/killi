use super::*;

pub(super) const REPEAT_WARNINGS: [u32; 3] = [3, 5, 7];
pub(super) const REPEAT_STOP: u32 = 8;
/// An identical call that has already returned the same result twice is not run again.
pub(super) const REPEAT_BLOCK_AFTER: u32 = 2;
/// A call the breaker already refused to run again stops the turn on the second such
/// attempt: one "Not run again" is the chance to change course, trying it again is a loop.
pub(super) const REPEAT_BLOCK_STOP_AFTER: u32 = REPEAT_BLOCK_AFTER + 2;

/// The result of a call that didn't run because the user sent a message before its turn.
pub(super) const SKIPPED_FOR_MESSAGE: &str = "Not run: the user sent a message first, which follows. The request this call was for still stands unless that message replaces it; run it again if it is still needed, in an order that makes sense with the new message.";

/// Whether a history message is a call skipped for a message typed meanwhile.
pub(super) fn skipped_for_message(message: &Value) -> bool {
    message["role"] == "tool" && message["content"].as_str() == Some(SKIPPED_FOR_MESSAGE)
}

impl Agent {
    /// Runs a reply's tool calls in order; consecutive read-only file/search calls and `agent`
    /// calls run in parallel, and an `agent_swarm` call runs its subagents in parallel. Tool hooks
    /// keep every call serial. A message typed meanwhile waits for the calls running now, not
    /// for the ones after them: those are answered as not run. Reminders the results raise
    /// follow the batch's last result, never sit between two of them.
    /// Returns true when the repeat breaker trips.
    pub(super) async fn execute_calls(
        &mut self,
        calls: Vec<(String, ToolCall)>,
        truncated: bool,
    ) -> Result<bool> {
        if let Some(wait) = self.snapshot_wait.take() {
            let _ = wait.await;
        }
        let mut stop = false;
        let mut images = Vec::new();
        let mut i = 0;
        while i < calls.len() {
            // A subagent's messages come from its parent and wait for its next step.
            if self.depth == 0 && self.pending_steer() {
                for (id, _) in &calls[i..] {
                    self.push(
                        json!({"role": "tool", "tool_call_id": id, "content": SKIPPED_FOR_MESSAGE}),
                    )?;
                }
                break;
            }
            if let Some((same_as, output)) = self.repeat_block(&calls[i].1) {
                let (id, call) = &calls[i];
                self.tool_start(
                    id,
                    &tools::summary(
                        &call.name,
                        &parse_args(call).unwrap_or_default(),
                        &self.ctx.cwd,
                    ),
                );
                let started = Instant::now();
                stop |= self.finish_call(id, call, output, started.elapsed(), Some(same_as))?;
                i += 1;
                continue;
            }
            if !self.settings.hooks.has_tool_hooks() && parallel_read(&calls[i].1) {
                let end = calls[i..]
                    .iter()
                    .position(|(_, c)| !parallel_read(c) || self.repeat_block(c).is_some())
                    .map_or(calls.len(), |n| i + n);
                let started = Instant::now();
                let outputs = self.execute_reads(&calls[i..end], truncated).await;
                let took = started.elapsed();
                for ((id, call), output) in calls[i..end].iter().zip(outputs) {
                    if let Some(image) = &output.image {
                        images.push((
                            tools::summary(
                                &call.name,
                                &parse_args(call).unwrap_or_default(),
                                &self.ctx.cwd,
                            ),
                            image.clone(),
                        ));
                    }
                    stop |= self.finish_call(id, call, output, took, None)?;
                }
                i = end;
                continue;
            }
            if calls[i].1.name == "agent" && (self.depth == 0 || self.pair_exec) {
                let end = calls[i..]
                    .iter()
                    .position(|(_, c)| c.name != "agent")
                    .map_or(calls.len(), |n| i + n);
                let started = Instant::now();
                let outputs = self.run_subagents(&calls[i..end]).await;
                let took = started.elapsed();
                for ((id, call), output) in calls[i..end].iter().zip(outputs) {
                    stop |= self.finish_stored_call(id, call, output, took)?;
                }
                i = end;
                continue;
            }
            let (id, call) = &calls[i];
            if call.name == "agent_swarm" && (self.depth == 0 || self.pair_exec) {
                let started = Instant::now();
                let output = self.run_swarm(id, call).await;
                stop |= self.finish_stored_call(id, call, output, started.elapsed())?;
                i += 1;
                continue;
            }
            let started = Instant::now();
            let output = self.execute(id, call, truncated).await;
            let took = started.elapsed();
            if let Some(image) = &output.image {
                images.push((
                    tools::summary(
                        &call.name,
                        &parse_args(call).unwrap_or_default(),
                        &self.ctx.cwd,
                    ),
                    image.clone(),
                ));
            }
            stop |= self.finish_stored_call(id, call, output, took)?;
            i += 1;
        }
        if !images.is_empty() {
            let mut parts = Vec::new();
            for (label, url) in images {
                parts.extend(image_parts(&format!("Image from {label}:"), &url));
            }
            self.push(json!({"role": "user", "content": parts}))?;
        }
        Ok(stop)
    }

    /// The images pasted into a prompt, as a user message right after it with each image
    /// behind its placeholder, so the prompt itself stays a plain text message.
    pub(super) fn push_images(&mut self, images: &[Image]) -> Result<()> {
        if images.is_empty() {
            return Ok(());
        }
        let parts: Vec<Value> = images
            .iter()
            .flat_map(|image| image_parts(&format!("{}:", image.label), &image.url))
            .collect();
        self.push(json!({"role": "user", "content": parts}))
    }

    /// Runs a consecutive read-only group without a `Send` bound, then returns outputs in call
    /// order. Parsing, summaries and instruction-file discovery stay the same as for `execute`.
    async fn execute_reads(
        &mut self,
        group: &[(String, ToolCall)],
        truncated: bool,
    ) -> Vec<tools::Output> {
        let mut pending = Vec::with_capacity(group.len());
        for (id, call) in group {
            self.stats.tool_calls += 1;
            let mut invalid = None;
            let args = match parse_args(call) {
                Ok(args) => {
                    self.tool_start(id, &tools::summary(&call.name, &args, &self.ctx.cwd));
                    if let Some(path) = args["path"].as_str() {
                        self.touched(tools::resolve(&self.ctx, path));
                    }
                    args
                }
                Err(why) => {
                    self.tool_start(id, &format!("{} (invalid arguments)", call.name));
                    invalid = Some(invalid_arguments(call, &why, truncated));
                    json!({})
                }
            };
            let ctx = self.ctx.clone();
            let name = call.name.clone();
            let steer = (self.depth == 0).then(|| self.controls.steer.clone());
            pending.push(async move {
                if let Some(output) = invalid {
                    output
                } else {
                    dispatch_tool(&ctx, &name, args, steer).await
                }
            });
        }
        join_all(pending).await
    }

    /// Notes AGENTS.md files for `path`, including the one inside it when it is a directory.
    /// `touched` only walks the parents, so a directory is probed through a child that never
    /// matches a lookup itself.
    fn touched(&mut self, path: PathBuf) {
        self.instructions.touched(&path);
        if path.is_dir() {
            self.instructions.touched(&path.join("_"));
        }
    }

    /// Runs one call with its hooks and returns its result as history stores it (see
    /// `post_hook`).
    pub(super) async fn execute(
        &mut self,
        id: &str,
        call: &ToolCall,
        truncated: bool,
    ) -> tools::Output {
        self.stats.tool_calls += 1;
        let args = match parse_args(call) {
            Ok(args) => args,
            Err(why) => {
                let output = invalid_arguments(call, &why, truncated);
                self.tool_start(id, &format!("{} (invalid arguments)", call.name));
                return neutralized(output);
            }
        };
        self.tool_start(id, &tools::summary(&call.name, &args, &self.ctx.cwd));
        let before = self
            .hook(
                "PreToolUse",
                Some(&call.name),
                tool_payload(&call.name, &args, None),
            )
            .await;
        if let Some(reason) = before.block {
            return neutralized(tools::Output::error(format!(
                "A hook blocked this call: {reason}"
            )));
        }
        if let Some(path) = args["path"].as_str() {
            self.touched(tools::resolve(&self.ctx, path));
        }
        if call.name == "bash"
            && let Some(cwd) = args["cwd"].as_str().filter(|cwd| !cwd.is_empty())
        {
            self.touched(tools::resolve(&self.ctx, cwd));
        }
        let mut output = self.dispatch(call, &args).await;
        self.post_hook(&call.name, &args, &mut output).await;
        output
    }

    pub(super) async fn dispatch(&mut self, call: &ToolCall, args: &Value) -> tools::Output {
        let args = args.clone();
        if self.controls.plan.get()
            && let Some(output) = self.plan_block(call, &args)
        {
            return output;
        }
        if let Some(output) = self.peer_block(call, &args) {
            return output;
        }
        if let Some(output) = self.unanswered_wait(call, &args) {
            return output;
        }
        if let Some(id) = self.background_id(&args) {
            match call.name.as_str() {
                "task_output" => return self.background_output(id, &args).await,
                "task_stop" => return self.background_stop(id),
                "agent_message" => return self.background_message(id, &args),
                _ => {}
            }
        }
        match call.name.as_str() {
            "skill" => self.settings.skills.run(&args),
            "mcp" => self.settings.mcp.run(&args, self.ctx.images.get()).await,
            name if self.settings.mcp.is_native(name) => {
                self.settings
                    .mcp
                    .call_native(name, args, self.ctx.images.get())
                    .await
            }
            "todo_write" => self.todo_write(&args),
            "later" => self.later(&args),
            "memory"
                if (self.depth > 0 || self.settings.peer_task) && crate::memory::writes(&args) =>
            {
                tools::Output::error(
                    "Only the main session changes the user's memory. Read it with `memory` if you need it, and report anything worth keeping to your parent.",
                )
            }
            "memory" if crate::memory::learns(&args) && self.learned_this_turn => {
                tools::Output::error(
                    "You already learned one note this turn; keep this one until the user shows it again.",
                )
            }
            "memory" => {
                let output = crate::memory::run(&args);
                if crate::memory::writes(&args) {
                    self.instructions.refresh_memory();
                }
                if crate::memory::learns(&args) && output.brief == "learned" {
                    self.learned_this_turn = true;
                }
                output
            }
            "ask_user_question" => self.ask(&args).await,
            "advisor" => self.consult_advisor().await,
            "exit_plan_mode" => self.exit_plan(&args).await,
            "agent" | "agent_swarm" | "agent_message" if self.depth > 0 && !self.pair_exec => {
                tools::Output::error(
                    "Subagents can't start or message other subagents. Do the assigned work yourself and report any blockers to your parent.",
                )
            }
            "agent" | "agent_swarm" => tools::Output::error(
                "Subagents can't start other subagents. Do the assigned work yourself and report any blockers to your parent.",
            ),
            "agent_message" => tools::Output::error(match tools::uint(&args, "id") {
                Some(id) => format!(
                    "No subagent works in the background as task {id}; agent_message reaches only those (an agent or agent_swarm result names its task)."
                ),
                None => "agent_message needs `id`, the task an agent call moved to the background."
                    .to_string(),
            }),
            _ => {
                // Only the top-level agent hears the user; a subagent waits out its own commands.
                let steer = (self.depth == 0).then(|| self.controls.steer.clone());
                self.ctx.read_only.set(self.controls.plan.get());
                dispatch_tool(&self.ctx, &call.name, args, steer).await
            }
        }
    }

    /// What plan mode refuses before anything runs: writes, commands that aren't read-only,
    /// and MCP tool calls. Listing a server's tools stays allowed. `None` runs as usual.
    fn plan_block(&self, call: &ToolCall, args: &Value) -> Option<tools::Output> {
        if call.name == "mcp" {
            let lists_only = args["tool"].as_str().is_none_or(|tool| tool.is_empty());
            return (!lists_only).then(|| tools::Output::error(
                "Plan mode is on, so MCP tools can't run; listing a server's tools with `mcp` stays allowed. Finish the plan and call exit_plan_mode.",
            ));
        }
        if self.settings.mcp.is_native(&call.name) {
            return Some(tools::Output::error(
                "Plan mode is on, so MCP tools can't run; listing a server's tools with `mcp` stays allowed. Finish the plan and call exit_plan_mode.",
            ));
        }
        if matches!(call.name.as_str(), "write" | "edit") {
            return Some(tools::Output::error(format!(
                "Plan mode is on, so {} is blocked. Finish the plan and call exit_plan_mode.",
                call.name
            )));
        }
        if call.name == "memory" && crate::memory::writes(args) {
            return Some(tools::Output::error(
                "Plan mode is on, so the user's memory can't change yet; read it with `memory` and save the note once the plan is approved.",
            ));
        }
        if call.name == "bash"
            && let Some(segment) = plan::bash_refused(
                args["command"].as_str().unwrap_or_default(),
                &self.settings.plan_allow,
            )
        {
            let segment: String = segment.chars().take(120).collect();
            return Some(tools::Output::error(format!(
                "Plan mode is on: bash runs only read-only commands (ls, rg, git log, cargo check, …), without redirects; `{segment}` isn't one. Finish the plan and call exit_plan_mode."
            )));
        }
        None
    }

    /// What another session working in this tree refuses before anything runs: `bash`
    /// calls that move the tree (`checkout`, `switch`, `restore`, `reset`, `clean`, and
    /// `stash` other than `list`/`show`). Only the tool list's `bash` is checked, and the
    /// registry is read only when the command names such a verb. A linked worktree is a
    /// tree of its own, so it is not blocked; `[agent] peers = false` leaves `here` unset
    /// and turns this off. `None` runs as usual.
    fn peer_block(&self, call: &ToolCall, args: &Value) -> Option<tools::Output> {
        if call.name != "bash" {
            return None;
        }
        let command = args["command"].as_str().unwrap_or_default();
        let verb = super::peer_guard::moving_verb(command)?;
        let base = args["cwd"]
            .as_str()
            .filter(|cwd| !cwd.is_empty())
            .map(|cwd| tools::resolve(&self.ctx, cwd))
            .unwrap_or_else(|| self.ctx.cwd.clone());
        let dir = super::peer_guard::command_dir(command)
            .map(|target| resolve_target(&target, &base))
            .unwrap_or(base);
        let tree = live::work_tree(&dir);
        if tree == live::work_tree(&self.ctx.cwd)
            && let Some(other) = self.sibling_at_work()
        {
            return Some(tools::Output::error(format!(
                "Not run: {other} of this session works in this tree right now, and `git {verb}` can discard or move its changes. Leave the tree as it is, use a separate git worktree (`git worktree add ../<name>`), or run it once that work has ended."
            )));
        }
        let here = self.controls.here.as_ref()?;
        if tree != here.tree {
            return None;
        }
        let peer = here.others().into_iter().next()?;
        Some(tools::Output::error(format!(
            "Not run: another killi session (pid {}) works in this work tree, and `git {verb}` can discard or move its changes. Use a separate git worktree (`git worktree add ../<name>`) or ask the user to run it.",
            peer.pid,
        )))
    }

    pub(super) async fn hook(
        &self,
        event: &str,
        tool: Option<&str>,
        payload: Value,
    ) -> crate::hooks::Outcome {
        if self.settings.hooks.is_empty() {
            return crate::hooks::Outcome::default();
        }
        let outcome = self
            .settings
            .hooks
            .run(event, tool, &self.ctx.cwd, &self.session.id, payload)
            .await;
        for command in &outcome.failures {
            if self.hook_notified.borrow_mut().insert(command.clone()) {
                (self.sink)(Event::Notice(format!(
                    "Hook `{command}` timed out or failed to start, so it was skipped."
                )));
            }
        }
        outcome
    }

    /// Runs the `SessionEnd` hooks once, when the session's work is done. Sessions that never
    /// started (no turn ran, so no `SessionStart`) run none: there is nothing to close out, and
    /// neither does a peer task, which runs inside a session that goes on.
    pub async fn session_end(&self, reason: &str) {
        if self.session_started && !self.settings.peer_task {
            self.hook("SessionEnd", None, json!({"reason": reason}))
                .await;
        }
    }

    pub(super) fn tool_start(&self, id: &str, summary: &str) {
        (self.sink)(Event::ToolStart {
            id: id.into(),
            summary: summary.into(),
        });
    }

    /// Reports and records a call's result straight from a tool, neutralized first. Returns
    /// true when the repeat breaker trips. `same_as` is the previous result's hash for a call
    /// the repeat breaker refused to run again, so it counts as the same result instead of
    /// breaking the streak.
    pub(super) fn finish_call(
        &mut self,
        id: &str,
        call: &ToolCall,
        output: tools::Output,
        took: Duration,
        same_as: Option<u64>,
    ) -> Result<bool> {
        self.record_call(id, call, output, took, same_as, true)
    }

    /// Reports and records a result already as history stores it, from `execute`,
    /// `run_subagents` or `run_swarm`: neutralized, with what hooks say after it.
    fn finish_stored_call(
        &mut self,
        id: &str,
        call: &ToolCall,
        output: tools::Output,
        took: Duration,
    ) -> Result<bool> {
        self.record_call(id, call, output, took, None, false)
    }

    fn record_call(
        &mut self,
        id: &str,
        call: &ToolCall,
        mut output: tools::Output,
        took: Duration,
        same_as: Option<u64>,
        raw: bool,
    ) -> Result<bool> {
        if self
            .partial_swarm
            .as_ref()
            .is_some_and(|partial| partial.id == id)
        {
            self.partial_swarm = None;
        }
        if call.name == "todo_write" && !output.is_error {
            self.calls_since_todo = 0;
        } else {
            self.calls_since_todo += 1;
        }
        (self.sink)(Event::ToolEnd {
            id: id.into(),
            is_error: output.is_error,
            brief: output.brief.clone(),
            display: output.display.take(),
            output: output.text.clone(),
        });
        if raw {
            output = neutralized(output);
        }
        if output.text.len() > MAX_RESULT_BYTES {
            output.text = self.shorten(&output.text);
        }
        let result = same_as.unwrap_or_else(|| hash_text(&output.text));
        if same_as.is_none()
            && !parallel_read(call)
            && !matches!(call.name.as_str(), "todo_write" | "later" | "advisor")
        {
            // Calls that can change external state invalidate observations, even on error:
            // a command or subagent may have changed files before failing.
            self.repeats.retain(|key, _| {
                let kind = key & REPEAT_KIND_MASK;
                kind != REPEAT_READ && (call.name == "bash" || kind != REPEAT_BASH)
            });
        }
        let key = repeat_key(call, result);
        // A blocked repeat keeps the tail of the earlier result, so a further repeat still
        // points at the hint that should have changed the call.
        let tail = if same_as.is_some() {
            self.repeats
                .get(&key)
                .map(|r| r.tail.clone())
                .unwrap_or_default()
        } else {
            tail_of(&output.text)
        };
        let (count, same) = self.repeats.entry(key).or_default().note(result, &tail);
        let meta = json!({"name": call.name, "is_error": output.is_error, "brief": output.brief, "ms": millis(took)});
        self.push_meta(
            json!({"role": "tool", "tool_call_id": id, "content": output.text}),
            Some(meta),
        )?;
        self.partial_agents.remove(id);
        if REPEAT_WARNINGS.contains(&count) {
            let same_part = if same {
                let brief = if output.brief.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", output.brief)
                };
                format!(
                    "and got the same result each time{brief}. Repeating it won't change the result; change the call or reply in text."
                )
            } else {
                "and its result changed, so this is a repetition warning, not a stale-result loop."
                    .to_string()
            };
            self.push(json!({"role": "user", "content": format!(
                "<system-reminder>You have made this exact {} call {count} times {same_part}</system-reminder>",
                call.name
            )}))?;
        }
        // Near-duplicates: the same target or command, tuning arguments and output filters
        // aside. A successful write or edit may have changed what the target holds, so it
        // clears the count and reading after it is verification, not churn.
        if matches!(call.name.as_str(), "write" | "edit") && !output.is_error {
            self.near_repeats.clear();
        } else if let Some(key) = near_key(call) {
            let threshold = if call.name == "bash" {
                NEAR_BASH_WARN_AT
            } else {
                NEAR_REPEAT_WARN_AT
            };
            let warned = {
                let count = self.near_repeats.entry(key).or_insert(0);
                *count += 1;
                *count == threshold
            };
            if warned {
                let note = if call.name == "bash" {
                    format!(
                        "<system-reminder>You have run this same bash command {threshold} times in this turn, differing only in output filters (tail/grep/head) or redirects. When an earlier run's output was too long to show, its full output was saved to a file named in the result; read that file instead of running the command again.</system-reminder>"
                    )
                } else {
                    format!(
                        "<system-reminder>You have made this similar {} call {threshold} times against the same target in this turn, differing only in offset, pattern, limit or other tuning arguments. Similar calls slip past the exact repeat breaker; if you have what you need, change the call or reply in text instead of reading or searching the same target again.</system-reminder>",
                        call.name
                    )
                };
                self.push(json!({"role": "user", "content": note}))?;
            }
        }
        // A call the breaker refused to run again is close to a loop: one "Not run again"
        // result is the chance to change the call or reply, and sending it again after that
        // stops the turn instead of burning the requests up to REPEAT_STOP. Calls that ran
        // (same_as is None) get the full warning run-up before the turn stops.
        let limit = if same_as.is_some() {
            REPEAT_BLOCK_STOP_AFTER
        } else {
            REPEAT_STOP
        };
        Ok(same && count >= limit)
    }

    /// An identical call that has already returned the same result twice is not run again:
    /// re-running it cannot get anything new, and the model must change the call or reply in
    /// text instead of looping. Returns the previous result's hash (so `finish_call` counts
    /// this call as the same result) and the output to record. Waits on background tasks and
    /// `advisor` calls are never blocked: their key already carries the result.
    pub(super) fn repeat_block(&self, call: &ToolCall) -> Option<(u64, tools::Output)> {
        if answer_keyed(call) {
            return None;
        }
        let repeat = self.repeats.get(&hash_call(call))?;
        if repeat.count < REPEAT_BLOCK_AFTER || !repeat.same {
            return None;
        }
        let output = tools::Output::ok(format!(
            "Not run again: this exact `{}` call was already made {} times and returned the same result each time. The previous result ended with:\n{}\n\nChange the call (different arguments or another tool) or reply in text instead of repeating it.",
            call.name, repeat.count, repeat.tail
        ))
        .brief(format!("not run: repeated {}", call.name));
        Some((repeat.result, output))
    }

    /// Runs a call's PostToolUse hooks over its raw result, then makes the result what history
    /// stores: the tool's text neutralized, and what the hooks say after it as killi's own
    /// reminder, which stays real.
    pub(super) async fn post_hook(&self, name: &str, args: &Value, output: &mut tools::Output) {
        let note = self.hook_note(name, args, &output.text).await;
        neutralize_in_place(&mut output.text);
        if let Some(note) = note {
            output.text.push_str(&note);
        }
    }

    /// What a call's PostToolUse hooks say about its raw result, as the reminder to append once
    /// the result is neutralized.
    pub(super) async fn hook_note(&self, name: &str, args: &Value, text: &str) -> Option<String> {
        let after = self
            .hook(
                "PostToolUse",
                Some(name),
                tool_payload(name, args, Some(text)),
            )
            .await;
        after
            .block
            .or_else(|| (!after.context.is_empty()).then(|| after.context.join("\n")))
            .map(|note| format!("\n\n<system-reminder>A hook says: {note}</system-reminder>"))
    }
}

/// `output` with its untrusted text neutralized.
fn neutralized(mut output: tools::Output) -> tools::Output {
    neutralize_in_place(&mut output.text);
    output
}

/// Neutralizes untrusted text where it is (see `neutralize_reminder_tags`).
pub(super) fn neutralize_in_place(text: &mut String) {
    if let Cow::Owned(safe) = neutralize_reminder_tags(text) {
        *text = safe;
    }
}

/// Whether a built-in call only reads files or search results and can share a read-only batch.
pub(super) fn parallel_read(call: &ToolCall) -> bool {
    matches!(call.name.as_str(), "read" | "grep" | "glob")
}

/// A literal directory from a command, against the directory the call runs in: `~/…`
/// from home, an absolute path as is, anything else relative to the call's directory.
fn resolve_target(target: &str, base: &Path) -> PathBuf {
    match target.strip_prefix("~/") {
        Some(rest) => crate::config::home().join(rest),
        None => {
            let path = PathBuf::from(target);
            if path.is_absolute() {
                path
            } else {
                base.join(path)
            }
        }
    }
}

/// Dispatches the tools that need only their shared context, without borrowing the agent.
pub(super) async fn dispatch_tool(
    ctx: &tools::Context,
    name: &str,
    args: Value,
    steer: Option<Rc<RefCell<VecDeque<Steered>>>>,
) -> tools::Output {
    let wake = move || {
        steer
            .as_ref()
            .is_some_and(|steer| !steer.borrow().is_empty())
    };
    tools::run(ctx, name, args, &wake).await
}

/// Untrusted text as it is stored in history, from tools or `@` files: a reminder tag in it
/// would read with killi's authority, so the tag's `<` reads as text instead. A model reads
/// close variants as the tag too: any case, `_` for `-`, spaces or invisible characters
/// inside, fullwidth forms. This runs before killi's own reminders are appended, so those stay
/// real. Linear: each scan ends at the first character that can't continue the name.
pub(crate) fn neutralize_reminder_tags(text: &str) -> Cow<'_, str> {
    let mut out = String::new();
    let mut copied = 0;
    for (at, open) in text.match_indices(['<', '\u{FF1C}', '\u{FE64}']) {
        let after = at + open.len();
        if names_reminder(&text[after..]) {
            out.push_str(&text[copied..at]);
            out.push_str("&lt;");
            copied = after;
        }
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[copied..]);
    Cow::Owned(out)
}

/// Whether `rest`, the text after a `<`, spells `system-reminder` the way a model would read
/// it: in any case or fullwidth, with a `/`, separators or invisible characters anywhere.
fn names_reminder(rest: &str) -> bool {
    let mut name = "systemreminder".chars().peekable();
    for c in rest.chars() {
        let c = match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            _ => c,
        };
        if c.is_whitespace()
            || matches!(
                c,
                '/' | '-'
                    | '_'
                    | '\u{00AD}'
                    | '\u{180E}'
                    | '\u{200B}'..='\u{200F}'
                    | '\u{2010}'..='\u{2015}'
                    | '\u{2060}'..='\u{2064}'
                    | '\u{2212}'
                    | '\u{FEFF}'
            )
        {
            continue;
        }
        if name.next() != Some(c.to_ascii_lowercase()) {
            return false;
        }
        if name.peek().is_none() {
            return true;
        }
    }
    false
}

fn hash_text(text: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// The end of a tool result, enough for a blocked repeat to point at its continuation hint.
fn tail_of(text: &str) -> String {
    const TAIL_CHARS: usize = 300;
    let tail: String = text
        .chars()
        .rev()
        .take(TAIL_CHARS)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    if tail.chars().count() == text.chars().count() {
        tail
    } else {
        format!("…{tail}")
    }
}

const REPEAT_KIND_MASK: u64 = 3 << 62;
const REPEAT_READ: u64 = 1 << 62;
const REPEAT_BASH: u64 = 2 << 62;

/// Identifies a tool call by its name and exact arguments, without keeping the arguments.
/// Calls the repeat breaker keys by their result as well, and never refuses before they run.
fn answer_keyed(call: &ToolCall) -> bool {
    matches!(call.name.as_str(), "task_output" | "advisor")
}

pub(super) fn hash_call(call: &ToolCall) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    (&call.name, &call.arguments).hash(&mut hasher);
    let kind = if parallel_read(call) {
        REPEAT_READ
    } else if call.name == "bash" {
        REPEAT_BASH
    } else {
        0
    };
    (hasher.finish() & !REPEAT_KIND_MASK) | kind
}

/// What the repeat breaker counts as the same call. A wait on a background task is a poll:
/// asking again is the point, and its result says how long the task has run, so it only repeats
/// when the result does too. An `advisor` call has no arguments and reads a conversation that
/// has moved on since the last one, so it too repeats only when its answer does. Every other
/// call repeats whatever it returns.
pub(super) fn repeat_key(call: &ToolCall, result: u64) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    if !answer_keyed(call) {
        return hash_call(call);
    }
    let mut hasher = DefaultHasher::new();
    (hash_call(call), result).hash(&mut hasher);
    hasher.finish() & !REPEAT_KIND_MASK
}

/// An image in a user message: a line of text that says what it is, then the image.
pub(super) fn image_parts(label: &str, url: &str) -> [Value; 2] {
    [
        json!({"type": "text", "text": label}),
        json!({"type": "image_url", "image_url": {"url": url}}),
    ]
}

pub(super) fn parse_args(call: &ToolCall) -> Result<Value, String> {
    match call.arguments.trim() {
        "" => Ok(json!({})),
        raw => match serde_json::from_str::<Value>(raw) {
            Ok(args) if args.is_object() => Ok(args),
            Ok(_) => Err("arguments must be a JSON object".into()),
            Err(e) => match repair_json(raw)
                .and_then(|fixed| serde_json::from_str::<Value>(&fixed).ok())
            {
                Some(args) if args.is_object() => Ok(args),
                _ => Err(e.to_string()),
            },
        },
    }
}

/// Fixes common slips in tool-call JSON: a code fence around it, or trailing commas.
fn repair_json(raw: &str) -> Option<String> {
    let mut text = raw.trim();
    if let Some(inner) = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
    {
        text = inner.strip_suffix("```").unwrap_or(inner).trim();
    }
    let fixed = regex::Regex::new(r",\s*([}\]])")
        .ok()?
        .replace_all(text, "$1")
        .into_owned();
    (fixed != raw).then_some(fixed)
}

pub(super) fn invalid_arguments(call: &ToolCall, why: &str, truncated: bool) -> tools::Output {
    let cut = if truncated {
        " Your reply hit the output token limit, which cut the arguments off; send smaller pieces."
    } else {
        ""
    };
    tools::Output::error(format!(
        "Invalid arguments for {}: {why}.{cut} You sent: {}",
        call.name,
        truncate(&call.arguments, 2000)
    ))
}
