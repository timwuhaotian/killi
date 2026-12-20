use super::*;

impl Agent {
    /// What plan mode refuses before anything runs: writes, commands that aren't read-only,
    /// and MCP tool calls. Listing a server's tools stays allowed. `None` runs as usual.
    pub(super) fn plan_block(&self, call: &ToolCall, args: &Value) -> Option<tools::Output> {
        let route = self.route(&call.name);
        #[cfg(target_os = "macos")]
        if route == tools::route::Route::Computer {
            return Some(tools::Output::error(
                "Plan mode is on, so computer is blocked. Finish the plan and call exit_plan_mode.",
            ));
        }
        if route == tools::route::Route::Mcp {
            let lists_only = args["tool"].as_str().is_none_or(|tool| tool.is_empty());
            return (!lists_only).then(|| tools::Output::error(
                "Plan mode is on, so MCP tools can't run; listing a server's tools with `mcp` stays allowed. Finish the plan and call exit_plan_mode.",
            ));
        }
        if route == tools::route::Route::McpNative {
            return Some(tools::Output::error(
                "Plan mode is on, so MCP tools can't run; listing a server's tools with `mcp` stays allowed. Finish the plan and call exit_plan_mode.",
            ));
        }
        if matches!(
            route,
            tools::route::Route::Write | tools::route::Route::Edit
        ) {
            return Some(tools::Output::error(format!(
                "Plan mode is on, so {} is blocked. Finish the plan and call exit_plan_mode.",
                call.name
            )));
        }
        if route == tools::route::Route::Memory && crate::memory::writes(args) {
            return Some(tools::Output::error(
                "Plan mode is on, so the user's memory can't change yet; read it with `memory` and save the note once the plan is approved.",
            ));
        }
        if route == tools::route::Route::Bash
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
    pub(super) fn peer_block(&self, call: &ToolCall, args: &Value) -> Option<tools::Output> {
        if self.route(&call.name) != tools::route::Route::Bash {
            return None;
        }
        let command = args["command"].as_str().unwrap_or_default();
        let verb = super::super::peer_guard::moving_verb(command)?;
        let base = args["cwd"]
            .as_str()
            .filter(|cwd| !cwd.is_empty())
            .map(|cwd| tools::resolve(&self.ctx, cwd))
            .unwrap_or_else(|| self.ctx.cwd.clone());
        let dir = super::super::peer_guard::command_dir(command)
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
