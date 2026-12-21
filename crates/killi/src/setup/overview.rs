use std::path::PathBuf;

#[derive(Debug, Default)]
pub struct Overview {
    pub custom_prompt: bool,

    pub instructions: Vec<PathBuf>,
    pub instruction_tokens: usize,

    pub memory: usize,
    pub skills: usize,

    pub mcp: Vec<String>,

    pub later: usize,

    pub problems: Vec<String>,
}
