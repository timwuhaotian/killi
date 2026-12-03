use anyhow::Result;

use crate::agent::Agent;
use crate::config::{Config, DEFAULT_SWARM_PARALLEL};
use crate::mcp::Mcp;
use crate::prompt;
use crate::skills::Skills;
use crate::tools;

use super::Overview;
use super::{Setup, advisor_client, subagent_timeout};

impl Setup {
    /// Applies an `/effort` pick as the model's `default_effort`, so the resolves of this
    /// run — `/model` switches, later sessions — begin on it too, as the config file does.
    pub fn set_effort(&mut self, alias: &str, effort: &str) {
        if let Some(model) = self.config.models.get_mut(alias) {
            model.default_effort = Some(effort.to_string());
        }
    }

    /// Re-reads the config, skills and instruction files for /reload, so the system prompt,
    /// the skill tool, `/name` skill commands and later sessions all see them as they are now.
    /// Models, MCP servers and the tool list stay as they started.
    pub fn reload(&mut self) -> Result<()> {
        self.refresh(Config::load()?);
        Ok(())
    }

    pub(super) fn refresh(&mut self, config: Config) {
        self.skills = Skills::discover(&self.cwd, &config.skills.dirs);
        self.rebuild_prompt(config.guidance());
        self.settings.skills = self.skills.clone();
        self.settings.search = config.search.settings();
        self.settings.swarm_parallel = config
            .agent
            .swarm_parallel
            .unwrap_or(DEFAULT_SWARM_PARALLEL)
            .max(1);
        self.settings.max_steps = config.agent.max_steps();
        self.settings.max_steps_interactive = config.agent.max_steps_interactive();
        self.settings.subagent_timeout = subagent_timeout(&config);
        self.config = config;
    }

    /// Rebuilds the prompt a session started now would get, without re-reading the config:
    /// `/new` calls it after `/remember` or a hand edit, so the session it starts carries the
    /// memory and instruction files as they stand.
    pub fn refresh_prompt(&mut self) {
        let guidance = self.config.guidance().to_string();
        self.rebuild_prompt(&guidance);
    }

    fn rebuild_prompt(&mut self, guidance: &str) {
        // Without the skill tool the model can't load skills, so the prompt doesn't name them.
        let listed = if self.has_skill_tool() {
            self.skills.clone()
        } else {
            Skills::default()
        };
        let memory = crate::memory::for_prompt();
        self.memory = memory.total;
        self.prompt = prompt::build(&self.cwd, &listed, guidance, &memory.items);
        self.settings.instruction_files = self.prompt.instruction_files.clone();
    }

    /// Applies `/swarm parallel <n>` to the sessions started later in this run.
    pub fn set_swarm_parallel(&mut self, parallel: usize) {
        self.settings.swarm_parallel = parallel.max(1);
    }

    /// Applies a `[search]` pick from /web-search-config: the settings stay the single
    /// source, so this session's agent and the sessions started later in this run of killi
    /// begin on it too.
    pub fn set_search(&mut self, search: crate::config::SearchConfig) {
        self.settings.search = search.settings();
        self.config.search = search;
    }

    /// Applies an `[image]` setup from `/image`, so later `/image` calls in this run use it
    /// without a reload.
    pub fn set_image(&mut self, image: crate::config::ImageConfig) {
        self.config.image = image;
    }

    /// Applies a `/backup-model` pick: sessions started later in this run of killi begin on
    /// it too, as every later run of killi does from the config file.
    pub fn set_backup_model(&mut self, alias: Option<&str>) {
        self.config.backup_model = alias.map(String::from);
    }

    /// Applies an `/advisor` pick: sessions started later in this run of killi have the
    /// `advisor` tool and ask `alias`, as every later run of killi does from the config file;
    /// `None` starts them without the tool. The tool goes last, where a fresh start puts it.
    pub fn set_advisor_model(&mut self, alias: Option<&str>) {
        self.config.advisor_model = alias.map(String::from);
        self.tools
            .retain(|tool| tool["function"]["name"] != "advisor");
        if alias.is_some() && advisor_client(&self.config).is_some() {
            self.tools.push(tools::advisor_definition());
        }
    }

    /// Applies a `/theme` pick to the config this run holds, so it says what the file says.
    pub fn set_ui_theme(&mut self, theme: &str) {
        self.config.ui.theme = Some(theme.to_string());
    }

    /// Gives `agent` the reloaded system prompt and skills.
    pub fn reload_agent(&self, agent: &mut Agent) -> Result<()> {
        agent.reload_system(&self.prompt.text, self.settings.clone())
    }

    /// Whether skills found by /reload need a restart before the model can load them: the
    /// session started with none, so it has no skill tool.
    pub fn skills_need_restart(&self) -> bool {
        !self.skills.is_empty() && !self.has_skill_tool()
    }

    fn has_skill_tool(&self) -> bool {
        self.tools
            .iter()
            .any(|tool| tool["function"]["name"] == "skill")
    }

    /// What the system prompt includes, in one line.
    /// What the session starts with besides its model and folder.
    pub fn overview(&self) -> Overview {
        Overview {
            custom_prompt: self.config.guidance() != prompt::DEFAULT,
            instructions: self
                .prompt
                .instruction_files
                .iter()
                .map(|p| p.strip_prefix(&self.cwd).unwrap_or(p).to_path_buf())
                .collect(),
            instruction_tokens: self.prompt.instruction_tokens,
            memory: self.memory,
            skills: self.skills.len(),
            mcp: self
                .settings
                .mcp
                .names()
                .iter()
                .map(|name| name.to_string())
                .collect(),
            later: crate::later::list(&self.cwd).len(),
            problems: self.notes.clone(),
        }
    }

    /// The overview on one line, for headless runs.
    pub fn describe(&self) -> String {
        let overview = self.overview();
        let mut parts = Vec::new();
        if overview.custom_prompt {
            parts.push("custom prompt from [prompt]".to_string());
        }
        if !overview.instructions.is_empty() {
            let names: Vec<String> = overview
                .instructions
                .iter()
                .map(|p| p.display().to_string())
                .collect();
            parts.push(format!(
                "instructions ~{} tokens from {}",
                overview.instruction_tokens,
                names.join(", ")
            ));
        }
        if overview.memory > 0 {
            parts.push(format!("{} remembered · /memory", overview.memory));
        }
        if overview.skills > 0 {
            parts.push(format!("{} skills", overview.skills));
        }
        if !overview.mcp.is_empty() {
            parts.push(format!("MCP: {}", overview.mcp.join(", ")));
        }
        if overview.later > 0 {
            parts.push(format!("{} noted for later · /later", overview.later));
        }
        parts.extend(overview.problems);
        parts.join(" · ")
    }

    pub fn instruction_tokens(&self) -> usize {
        self.prompt.instruction_tokens
    }

    pub fn instruction_files(&self) -> usize {
        self.prompt.instruction_files.len()
    }

    /// The facts saved in the user's memory, sent with every session's prompt.
    pub fn memory(&self) -> usize {
        self.memory
    }

    pub fn mcp(&self) -> &Mcp {
        &self.settings.mcp
    }

    pub fn skills(&self) -> &Skills {
        &self.skills
    }

    /// The prompt for `/name args` when `name` is a skill.
    pub fn skill_prompt(&self, name: &str, args: &str) -> Option<String> {
        self.skills.invocation(name, args)
    }
}
