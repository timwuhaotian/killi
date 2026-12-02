use std::path::PathBuf;

/// What a session starts with besides its model and folder, for the banner.
#[derive(Debug, Default)]
pub struct Overview {
    /// The prompt's guidance is `[prompt] system` from the config, not the built-in text.
    pub custom_prompt: bool,
    /// Instruction files (AGENTS.md), relative to the folder when they are in it.
    pub instructions: Vec<PathBuf>,
    pub instruction_tokens: usize,
    /// Facts saved in the user's memory, sent with every session's prompt.
    pub memory: usize,
    pub skills: usize,
    /// MCP servers that are on.
    pub mcp: Vec<String>,
    /// Open entries noted for later in this folder.
    pub later: usize,
    /// What went wrong starting up, such as an MCP server that didn't start.
    pub problems: Vec<String>,
}
