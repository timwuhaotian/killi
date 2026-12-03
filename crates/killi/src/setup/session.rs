use std::path::Path;
use std::rc::Rc;

use anyhow::Result;

use crate::agent::{Agent, Controls, Settings, Sink};
use crate::config::{Config, DEFAULT_SWARM_PARALLEL, ResolvedModel, Thinking};
use crate::llm::Client;
use crate::mcp::Mcp;
use crate::prompt;
use crate::session::{self, Choice};
use crate::skills::Skills;
use crate::tools;

use super::{
    Setup, advisor_client, dedupe_eager, known, requested_model, subagent_timeout,
    trusted_project_eager,
};

impl Setup {
    pub async fn new(
        config: Config,
        cwd: &Path,
        model: Option<&str>,
        defer_key: bool,
    ) -> Result<Self> {
        let mut last = if model.is_none() {
            session::last_choice()
        } else {
            Choice::default()
        };
        let requested = requested_model(&config, model, &last, defer_key);
        if model.is_none()
            && let Some(alias) = &requested
        {
            last.model = Some(alias.clone());
        }
        match requested.as_deref() {
            Some(alias) => {
                if let Err(error) = config.resolve(Some(alias))
                    && (!defer_key || config.resolve_without_key(Some(alias)).is_err())
                {
                    return Err(error);
                }
            }
            None if !defer_key => {
                config.resolve(None)?;
            }
            None => {}
        }
        let skills = Skills::discover(cwd, &config.skills.dirs);
        let memory = crate::memory::for_prompt();
        let prompt = prompt::build(cwd, &skills, config.guidance(), &memory.items);
        let mut tools = tools::definitions();
        if !skills.is_empty() {
            tools.push(crate::skills::definition());
        }
        let mut mcp = Mcp::load(cwd);
        let mut notes = mcp.take_problems();
        if memory.total > memory.items.len() {
            notes.push(format!(
                "memory.md holds {} entries; only the first {} fit in the prompt. /memory lists them all; remove some to make the rest apply.",
                memory.total,
                memory.items.len()
            ));
        }
        if let Some(gateway) = mcp.definition() {
            tools.push(gateway);
            // A global eager name whose definition the project's `.mcp.json` replaced is a
            // project server, not a user one: it needs the trust check below, not a free start.
            let mut eager: Vec<String> = config
                .mcp
                .eager
                .iter()
                .filter(|name| !mcp.is_project(name))
                .cloned()
                .collect();
            let global_project: Vec<String> = config
                .mcp
                .eager
                .iter()
                .filter(|name| mcp.is_project(name))
                .cloned()
                .collect();
            eager.extend(trusted_project_eager(
                cwd,
                &mcp,
                &mut notes,
                &global_project,
            ));
            eager.retain(|name| mcp.names().contains(&name.as_str()));
            dedupe_eager(&mut eager);
            let (native, problems) = mcp.start_eager(&eager).await;
            tools.extend(native);
            notes.extend(problems);
        }
        if let Some(alias) = &config.advisor_model {
            match advisor_client(&config) {
                Some(_) => tools.push(tools::advisor_definition()),
                None => notes.push(format!(
                    "advisor_model `{alias}` can't run (unknown, filtered or without a key), so sessions start without the advisor; /advisor picks another."
                )),
            }
        }
        let settings = Settings {
            compact_at: config.agent.compact_at,
            plan_allow: config.agent.plan_allow.clone(),
            swarm_parallel: config
                .agent
                .swarm_parallel
                .unwrap_or(DEFAULT_SWARM_PARALLEL)
                .max(1),
            subagent_timeout: subagent_timeout(&config),
            search: config.search.settings(),
            skills: skills.clone(),
            hooks: Rc::new(config.hooks.clone()),
            mcp: Rc::new(mcp),
            instruction_files: prompt.instruction_files.clone(),
            max_steps: config.agent.max_steps(),
            max_steps_interactive: config.agent.max_steps_interactive(),
            peer_task: false,
        };
        Ok(Self {
            config,
            cwd: cwd.to_path_buf(),
            model: model.map(String::from),
            last,
            prompt,
            tools,
            settings,
            skills,
            memory: memory.total,
            notes,
            defer_key,
        })
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    /// A new session: on the -m model, else the last /model pick, else the default; its
    /// effort is the model's own `default_effort`, where `/effort` keeps the last pick.
    pub fn start(&self, controls: Controls, sink: Sink) -> Result<Agent> {
        self.start_on(self.client(&self.last)?, controls, sink)
    }

    /// A new session on `client`, as /new keeps the model and effort in use.
    pub fn start_on(&self, client: Client, controls: Controls, sink: Sink) -> Result<Agent> {
        let mut agent = Agent::new(
            client,
            &self.cwd,
            &self.prompt.text,
            self.tools.clone(),
            self.settings.clone(),
            controls,
            sink,
        )?;
        if let Some(backup) = self.backup_client() {
            agent.set_backup(backup);
        }
        self.arm_advisor(&mut agent);
        Ok(agent)
    }

    /// Continues a logged session, on the model and effort it last used unless -m chose one.
    /// The log parses once: the choice comes from the same load the agent replays.
    pub fn resume(&self, log: &Path, controls: Controls, sink: Sink) -> Result<Agent> {
        let (session, report) = session::Session::resume(log)?;
        self.resume_loaded(session, report, controls, sink)
    }

    /// `resume` from the log's load, so callers that already show it don't parse it again:
    /// replay the conversation from `report.loaded` first, then move the report here.
    pub fn resume_loaded(
        &self,
        session: session::Session,
        report: session::LoadReport,
        controls: Controls,
        sink: Sink,
    ) -> Result<Agent> {
        let client = self.client(&report.loaded.choice)?;
        let mut agent = Agent::resume_reported(
            client,
            self.backup_client(),
            &self.cwd,
            session,
            report,
            self.tools.clone(),
            self.settings.clone(),
            controls,
            sink,
        )?;
        self.arm_advisor(&mut agent);
        Ok(agent)
    }

    /// Gives `agent` the advisor the config names, when its tools have the `advisor` tool.
    fn arm_advisor(&self, agent: &mut Agent) {
        if agent.has_advisor_tool()
            && let Some(advisor) = advisor_client(&self.config)
        {
            agent.set_advisor(advisor);
        }
    }

    /// The backup client the config's `backup_model` names, if it resolves: every session —
    /// new or resumed — starts on it. An unknown or filtered backup is dropped.
    fn backup_client(&self) -> Option<Client> {
        self.config
            .backup_model
            .as_deref()
            .filter(|alias| self.config.model_allowed(alias))
            .and_then(|alias| self.config.resolve(Some(alias)).and_then(Client::new).ok())
    }

    /// The -m model at its default effort, else `choice` when the config still has that model,
    /// at the effort the session log last recorded for it when the model offers it, else the
    /// default model.
    fn client(&self, choice: &Choice) -> Result<Client> {
        let chosen = known(&self.config, choice).filter(|_| self.model.is_none());
        let requested = self.model.as_deref().or(chosen);
        let mut model = match requested {
            Some(alias) => match self.config.resolve(Some(alias)) {
                Ok(model) => model,
                Err(error) if self.defer_key => self
                    .config
                    .resolve_without_key(Some(alias))
                    .map_err(|_| error)?,
                Err(error) => return Err(error),
            },
            None => match self.config.resolve(None) {
                Ok(model) => model,
                Err(_) if self.defer_key => {
                    // Only a missing key may open unconfigured: a `default_model` that
                    // doesn't resolve at all is a config error, and the user needs its
                    // reason, not an empty session.
                    if self.config.default_model.is_some()
                        && let Err(broken) = self.config.resolve_without_key(None)
                    {
                        return Err(broken);
                    }
                    return Client::new(ResolvedModel::unconfigured());
                }
                Err(error) => return Err(error),
            },
        };
        if let Some(effort) = choice
            .effort
            .as_ref()
            .filter(|e| chosen.is_some() && self.config.efforts(&model.alias).contains(e))
        {
            model.thinking = Thinking::parse(effort);
        }
        Client::new(model)
    }
}
