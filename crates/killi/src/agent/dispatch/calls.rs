use super::*;

impl Agent {
    /// Runs a consecutive read-only group without a `Send` bound, then returns outputs in call
    /// order. Parsing, summaries and instruction-file discovery stay the same as for `execute`.
    pub(super) async fn execute_reads(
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
                    self.tool_start(
                        id,
                        &call.name,
                        &tools::summary(&call.name, &args, &self.ctx.cwd),
                    );
                    if let Some(path) = args["path"].as_str() {
                        self.touched(tools::resolve(&self.ctx, path));
                    }
                    args
                }
                Err(why) => {
                    self.tool_start(
                        id,
                        &call.name,
                        &format!("{} (invalid arguments)", call.name),
                    );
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
    pub(in crate::agent) async fn execute(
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
                self.tool_start(
                    id,
                    &call.name,
                    &format!("{} (invalid arguments)", call.name),
                );
                return neutralized(output);
            }
        };
        self.tool_start(
            id,
            &call.name,
            &tools::summary(&call.name, &args, &self.ctx.cwd),
        );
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
        if self.route(&call.name) == tools::route::Route::Bash
            && let Some(cwd) = args["cwd"].as_str().filter(|cwd| !cwd.is_empty())
        {
            self.touched(tools::resolve(&self.ctx, cwd));
        }
        let mut output = self.dispatch(call, &args).await;
        self.post_hook(&call.name, &args, &mut output).await;
        output
    }

    /// The route a tool name takes in this session: the registry in `tools::route` says
    /// which tool a name is, and the MCP servers say which names are their own.
    pub(super) fn route(&self, name: &str) -> tools::route::Route {
        tools::route::route(name, self.settings.mcp.is_native(name))
    }

    pub(in crate::agent) async fn dispatch(
        &mut self,
        call: &ToolCall,
        args: &Value,
    ) -> tools::Output {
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
            match self.route(&call.name) {
                tools::route::Route::TaskOutput => return self.background_output(id, &args).await,
                tools::route::Route::TaskStop => return self.background_stop(id),
                tools::route::Route::Message => return self.background_message(id, &args),
                _ => {}
            }
        }
        match self.route(&call.name) {
            #[cfg(target_os = "macos")]
            tools::route::Route::Computer => {
                if self.depth > 0 || self.settings.peer_task {
                    return tools::Output::error("Only the main session can use computer.");
                }
                if !self.ctx.images.get() {
                    return tools::Output::error("Computer requires a model that accepts images.");
                }
                let Some(app) = self.computer.active.upgrade() else {
                    return tools::Output::error("Computer is disabled for this turn.");
                };
                crate::tools::computer::run(&args, &mut self.computer_window, &app).await
            }
            tools::route::Route::Skill => self.settings.skills.run(&args),
            tools::route::Route::Mcp => self.settings.mcp.run(&args, self.ctx.images.get()).await,
            tools::route::Route::McpNative => {
                self.settings
                    .mcp
                    .call_native(&call.name, args, self.ctx.images.get())
                    .await
            }
            tools::route::Route::TodoWrite => self.todo_write(&args),
            tools::route::Route::Later => self.later(&args),
            tools::route::Route::Memory
                if (self.depth > 0 || self.settings.peer_task) && crate::memory::writes(&args) =>
            {
                tools::Output::error(
                    "Only the main session changes the user's memory. Read it with `memory` if you need it, and report anything worth keeping to your parent.",
                )
            }
            tools::route::Route::Memory
                if crate::memory::learns(&args) && self.learned_this_turn =>
            {
                tools::Output::error(
                    "You already learned one note this turn; keep this one until the user shows it again.",
                )
            }
            tools::route::Route::Memory => {
                let output = crate::memory::run(&args);
                if crate::memory::writes(&args) {
                    self.instructions.refresh_memory();
                }
                if crate::memory::learns(&args) && output.brief == "learned" {
                    self.learned_this_turn = true;
                }
                output
            }
            tools::route::Route::AskUserQuestion => self.ask(&args).await,
            tools::route::Route::Advisor => self.consult_advisor().await,
            tools::route::Route::ExitPlanMode => self.exit_plan(&args).await,
            tools::route::Route::Subagent
            | tools::route::Route::Swarm
            | tools::route::Route::Message
                if self.depth > 0 && !self.pair_exec =>
            {
                tools::Output::error(
                    "Subagents can't start or message other subagents. Do the assigned work yourself and report any blockers to your parent.",
                )
            }
            tools::route::Route::Subagent | tools::route::Route::Swarm => tools::Output::error(
                "Subagents can't start other subagents. Do the assigned work yourself and report any blockers to your parent.",
            ),
            tools::route::Route::Message => tools::Output::error(match tools::uint(&args, "id") {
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
}

/// `output` with its untrusted text neutralized.
pub(super) fn neutralized(mut output: tools::Output) -> tools::Output {
    neutralize_in_place(&mut output.text);
    output
}
