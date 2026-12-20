//! One registry of the tools the model is offered: the name it calls and the route that
//! call takes. Every advertised name resolves to exactly one route, so a tool the model
//! can see is always reachable and is handled in one place only.

/// The `read` tool.
pub const READ: &str = "read";
/// The `write` tool.
pub const WRITE: &str = "write";
/// The `edit` tool.
pub const EDIT: &str = "edit";
/// The `bash` tool.
pub const BASH: &str = "bash";
/// The `task_output` tool.
pub const TASK_OUTPUT: &str = "task_output";
/// The `task_stop` tool.
pub const TASK_STOP: &str = "task_stop";
/// The `agent_message` tool.
pub const AGENT_MESSAGE: &str = "agent_message";
/// The `grep` tool.
pub const GREP: &str = "grep";
/// The `glob` tool.
pub const GLOB: &str = "glob";
/// The `fetch_url` tool.
pub const FETCH_URL: &str = "fetch_url";
/// The `web_search` tool.
pub const WEB_SEARCH: &str = "web_search";
/// The `todo_write` tool.
pub const TODO_WRITE: &str = "todo_write";
/// The `later` tool.
pub const LATER: &str = "later";
/// The `memory` tool.
pub const MEMORY: &str = "memory";
/// The `ask_user_question` tool.
pub const ASK_USER_QUESTION: &str = "ask_user_question";
/// The `exit_plan_mode` tool.
pub const EXIT_PLAN_MODE: &str = "exit_plan_mode";
/// The `agent` tool.
pub const AGENT: &str = "agent";
/// The `agent_swarm` tool.
pub const AGENT_SWARM: &str = "agent_swarm";
/// The `skill` tool, advertised when the session has skills.
pub const SKILL: &str = "skill";
/// The `mcp` gateway tool, advertised when the session has MCP servers.
pub const MCP: &str = "mcp";
/// The `advisor` tool, advertised when the session has an advisor model.
pub const ADVISOR: &str = "advisor";
#[cfg(target_os = "macos")]
pub const COMPUTER: &str = "computer";

/// Where a call with a given tool name goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// The `read` tool.
    Read,
    /// The `write` tool.
    Write,
    /// The `edit` tool.
    Edit,
    /// The `bash` tool.
    Bash,
    /// The `task_output` tool.
    TaskOutput,
    /// The `task_stop` tool.
    TaskStop,
    /// The `agent_message` tool.
    Message,
    /// The `grep` tool.
    Grep,
    /// The `glob` tool.
    Glob,
    /// The `fetch_url` tool.
    FetchUrl,
    /// The `web_search` tool.
    WebSearch,
    /// The `todo_write` tool.
    TodoWrite,
    /// The `later` tool.
    Later,
    /// The `memory` tool.
    Memory,
    /// The `ask_user_question` tool.
    AskUserQuestion,
    /// The `exit_plan_mode` tool.
    ExitPlanMode,
    /// The `agent` tool, which runs one subagent.
    Subagent,
    /// The `agent_swarm` tool, which runs many subagents.
    Swarm,
    /// The `skill` tool, which loads a skill.
    Skill,
    /// The `mcp` gateway tool, which reaches an MCP server's tools.
    Mcp,
    /// A native MCP tool, `mcp__server__tool`.
    McpNative,
    /// The `advisor` tool, which asks a stronger model.
    Advisor,
    #[cfg(target_os = "macos")]
    Computer,
    /// A name no tool answers to.
    Unknown,
}

/// The route a call with `name` takes. `native` says whether the name is one of the
/// session's native MCP tools, which are named after their server and their tool.
pub fn route(name: &str, native: bool) -> Route {
    match name {
        READ => Route::Read,
        WRITE => Route::Write,
        EDIT => Route::Edit,
        BASH => Route::Bash,
        TASK_OUTPUT => Route::TaskOutput,
        TASK_STOP => Route::TaskStop,
        AGENT_MESSAGE => Route::Message,
        GREP => Route::Grep,
        GLOB => Route::Glob,
        FETCH_URL => Route::FetchUrl,
        WEB_SEARCH => Route::WebSearch,
        TODO_WRITE => Route::TodoWrite,
        LATER => Route::Later,
        MEMORY => Route::Memory,
        ASK_USER_QUESTION => Route::AskUserQuestion,
        EXIT_PLAN_MODE => Route::ExitPlanMode,
        AGENT => Route::Subagent,
        AGENT_SWARM => Route::Swarm,
        SKILL => Route::Skill,
        MCP => Route::Mcp,
        ADVISOR => Route::Advisor,
        #[cfg(target_os = "macos")]
        COMPUTER => Route::Computer,
        _ if native => Route::McpNative,
        _ => Route::Unknown,
    }
}

/// The name a native MCP tool carries: `mcp__server__tool`, limited to the characters and
/// length tool names allow.
pub fn native_name(server: &str, tool: &str) -> String {
    format!("mcp__{server}__{tool}")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every route, so a test can check that none of them is unreachable.
    const ALL: &[Route] = &[
        Route::Read,
        Route::Write,
        Route::Edit,
        Route::Bash,
        Route::TaskOutput,
        Route::TaskStop,
        Route::Message,
        Route::Grep,
        Route::Glob,
        Route::FetchUrl,
        Route::WebSearch,
        Route::TodoWrite,
        Route::Later,
        Route::Memory,
        Route::AskUserQuestion,
        Route::ExitPlanMode,
        Route::Subagent,
        Route::Swarm,
        Route::Skill,
        Route::Mcp,
        Route::McpNative,
        Route::Advisor,
        #[cfg(target_os = "macos")]
        Route::Computer,
    ];

    /// The number each route gets, so a new route has to be given one: the match covers
    /// every variant, so adding one fails to compile until it is listed here too.
    fn number(route: Route) -> usize {
        match route {
            Route::Read => 0,
            Route::Write => 1,
            Route::Edit => 2,
            Route::Bash => 3,
            Route::TaskOutput => 4,
            Route::TaskStop => 5,
            Route::Message => 6,
            Route::Grep => 7,
            Route::Glob => 8,
            Route::FetchUrl => 9,
            Route::WebSearch => 10,
            Route::TodoWrite => 11,
            Route::Later => 12,
            Route::Memory => 13,
            Route::AskUserQuestion => 14,
            Route::ExitPlanMode => 15,
            Route::Subagent => 16,
            Route::Swarm => 17,
            Route::Skill => 18,
            Route::Mcp => 19,
            Route::McpNative => 20,
            Route::Advisor => 21,
            #[cfg(target_os = "macos")]
            Route::Computer => 22,
            Route::Unknown => 22 + usize::from(cfg!(target_os = "macos")),
        }
    }

    /// The names the agent advertises: its own tools, the skill, MCP and advisor tools, and
    /// a native MCP tool's name.
    fn advertised() -> Vec<String> {
        let mut names: Vec<String> = crate::tools::definitions()
            .iter()
            .filter_map(|tool| tool["function"]["name"].as_str().map(str::to_string))
            .collect();
        names.push(
            crate::skills::definition()["function"]["name"]
                .as_str()
                .unwrap()
                .to_string(),
        );
        names.push(MCP.to_string());
        names.push(
            crate::tools::advisor_definition()["function"]["name"]
                .as_str()
                .unwrap()
                .to_string(),
        );
        names.push(native_name("server", "tool"));
        names
    }

    /// Whether the name is one of the session's native MCP tools.
    fn is_native(name: &str) -> bool {
        name == native_name("server", "tool")
    }

    #[test]
    fn every_advertised_name_resolves_to_exactly_one_route() {
        for name in advertised() {
            assert_ne!(
                route(&name, is_native(&name)),
                Route::Unknown,
                "`{name}` is advertised but reaches no tool"
            );
        }
        assert_eq!(route("no_such_tool", false), Route::Unknown);
    }

    #[test]
    fn every_route_is_reachable() {
        let names = advertised();
        for expected in ALL {
            assert!(
                names
                    .iter()
                    .any(|name| route(name, is_native(name)) == *expected),
                "{expected:?} is unreachable"
            );
        }
    }

    #[test]
    fn every_route_has_its_own_number() {
        let mut numbers: Vec<usize> = ALL.iter().map(|route| number(*route)).collect();
        numbers.sort_unstable();
        numbers.dedup();
        assert_eq!(
            numbers,
            (0..ALL.len()).collect::<Vec<usize>>(),
            "every route but `Unknown` has a number of its own"
        );
        assert_eq!(number(Route::Unknown), ALL.len());
    }

    #[test]
    fn a_native_mcp_tool_is_named_after_its_server_and_tool() {
        assert_eq!(native_name("server", "tool"), "mcp__server__tool");
        assert_eq!(native_name("s r", "t/x"), "mcp__s_r__t_x");
        assert_eq!(route("mcp__server__tool", true), Route::McpNative);
    }
}
