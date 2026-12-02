//! The lists killi offers: sessions, models, themes, MCP servers and the rest.

use super::super::*;
use super::prune_choices;

impl App {
    pub(in crate::tui) fn open_session_picker(&mut self, cwd: &Path) {
        let sessions = crate::session::list(cwd);
        if sessions.is_empty() {
            self.notice("No earlier sessions in this folder.");
            return;
        }
        let running: std::collections::HashMap<PathBuf, u32> = crate::live::list()
            .into_iter()
            .map(|e| (e.log, e.pid))
            .collect();
        let options = sessions
            .into_iter()
            .take(20)
            .map(|s| {
                let age = s.modified.elapsed().map(ago).unwrap_or_default();
                let prompt = s
                    .first_prompt
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                let counts = format!(
                    "{} prompt{}",
                    s.prompts,
                    if s.prompts == 1 { "" } else { "s" }
                );
                if crate::session::is_locked(&s.path) {
                    let state = match running.get(&s.path) {
                        Some(pid) => format!("running (pid {pid})"),
                        None => "running".to_string(),
                    };
                    (
                        format!("{age:>8}  {}", crate::llm::truncate(&prompt, 70)),
                        format!("{state} · {counts}"),
                        PickerChoice::Session(s.path),
                    )
                } else {
                    (
                        format!("{age:>8}  {}", crate::llm::truncate(&prompt, 70)),
                        counts,
                        PickerChoice::Session(s.path),
                    )
                }
            })
            .collect();
        self.picker = Some(Picker::new("Resume a session".into(), options, 0));
    }

    /// Offers how many of the newest sessions to keep, each choice saying how many it removes.
    pub(in crate::tui) fn open_prune_picker(&mut self, current: &Path) {
        let others = crate::session::list_all()
            .iter()
            .filter(|(path, _)| path != current)
            .count();
        let options: Vec<_> = prune_choices(others)
            .into_iter()
            .map(|keep| {
                (
                    format!("keep the newest {keep}"),
                    format!("removes {} of {others}", others - keep),
                    PickerChoice::Prune(keep),
                )
            })
            .collect();
        if options.is_empty() {
            return self.notice(&format!(
                "Only {} on this machine; nothing worth pruning.",
                crate::tools::count(others, "other session")
            ));
        }
        self.picker = Some(Picker::new(
            "Prune sessions · this one stays".into(),
            options,
            0,
        ));
    }

    pub(in crate::tui) fn open_model_picker(&mut self, config: &Config, pick: ModelPick) {
        let chosen = match pick {
            ModelPick::Session => self.status.model_alias.clone(),
            ModelPick::Backup => self.status.backup_alias.clone().unwrap_or_default(),
            ModelPick::Advisor => config.advisor_model.clone().unwrap_or_default(),
        };
        let mut options: Vec<_> = config
            .models
            .iter()
            .filter(|(alias, _)| config.model_allowed(alias) && !config.missing_key(Some(alias)))
            .map(|(alias, model)| {
                let current = if *alias == chosen { " · current" } else { "" };
                let choice = match pick {
                    ModelPick::Session => PickerChoice::Model(alias.clone()),
                    ModelPick::Backup => PickerChoice::BackupModel(alias.clone()),
                    ModelPick::Advisor => PickerChoice::Advisor(alias.clone()),
                };
                (
                    config.display_name(alias).to_string(),
                    format!("{}{current}", model.provider),
                    choice,
                )
            })
            .collect();
        if options.is_empty() {
            let hint = if config
                .models
                .keys()
                .any(|alias| !config.missing_key(Some(alias)))
            {
                "Models with keys are hidden by [models_filter]: loosen it, then /model picks one."
            } else {
                "No model has an API key yet: /provider adds one, then /model picks it."
            };
            return self.notice(hint);
        }
        if pick == ModelPick::Advisor && !chosen.is_empty() {
            options.push((
                "Off".to_string(),
                "no advisor".to_string(),
                PickerChoice::Advisor("off".to_string()),
            ));
        }
        let selected = options.iter().position(|(_, _, c)| matches!(c, PickerChoice::Model(a) | PickerChoice::BackupModel(a) | PickerChoice::Advisor(a) if *a == chosen)).unwrap_or(0);
        let title = match pick {
            ModelPick::Session => "Switch model",
            ModelPick::Backup => "Backup model, for every session",
            ModelPick::Advisor => "Advisor model, for every session",
        }
        .to_string();
        self.picker = Some(Picker::new(title, options, selected));
    }

    pub(in crate::tui) fn open_mcp_picker(&mut self, mcp: &Mcp, selected: Option<&str>) {
        if mcp.is_empty() {
            return self.notice("No MCP servers are configured: add them to ~/.killi/mcp.json or the project's .mcp.json.");
        }
        let servers = mcp.list();
        let at = servers
            .iter()
            .position(|s| Some(s.name.as_str()) == selected)
            .unwrap_or(0);
        let options = servers
            .into_iter()
            .map(|s| {
                (
                    s.name.clone(),
                    format!("{} · {}", if s.on { "on" } else { "off" }, s.hint),
                    PickerChoice::Mcp(s.name),
                )
            })
            .collect();
        self.picker = Some(Picker::new(
            "MCP servers · Enter turns one on or off".into(),
            options,
            at,
        ));
    }

    /// The /theme list: every color theme, what it looks like, and a mark on the one in use.
    /// Moving the selection previews the highlighted theme until a pick saves it or the
    /// picker closes, which restores the theme this one opened on.
    pub(in crate::tui) fn open_theme_picker(&mut self) {
        let current = text::skin_name();
        self.theme_before_preview = Some(current.to_string());
        let options: Vec<_> = text::THEMES
            .iter()
            .map(|(name, about)| {
                let mark = if *name == current { " · current" } else { "" };
                (
                    name.to_string(),
                    format!("{about}{mark}"),
                    PickerChoice::Theme(name.to_string()),
                )
            })
            .collect();
        let selected = text::THEMES
            .iter()
            .position(|(name, _)| *name == current)
            .unwrap_or(0);
        self.picker = Some(Picker::new("Color theme".into(), options, selected));
    }

    /// The /mode list: every working mode, with a mark on the one in use.
    pub(in crate::tui) fn open_mode_picker(&mut self) {
        let current = self.controls.mode.get();
        let options = Mode::ALL
            .into_iter()
            .map(|mode| {
                let mark = if mode == current { " · current" } else { "" };
                (
                    mode.name().to_string(),
                    format!("{}{mark}", mode.about()),
                    PickerChoice::Mode(mode),
                )
            })
            .collect();
        let selected = Mode::ALL.iter().position(|m| *m == current).unwrap_or(0);
        self.picker = Some(Picker::new("Working mode".into(), options, selected));
    }

    /// The /verbosity list: every reply length, with a mark on the one in use.
    pub(in crate::tui) fn open_verbosity_picker(&mut self) {
        let current = self.controls.verbosity.get();
        let options = Verbosity::ALL
            .into_iter()
            .map(|verbosity| {
                let mark = if verbosity == current {
                    " · current"
                } else {
                    ""
                };
                (
                    verbosity.name().to_string(),
                    format!("{}{mark}", verbosity.about()),
                    PickerChoice::Verbosity(verbosity),
                )
            })
            .collect();
        let selected = Verbosity::ALL
            .iter()
            .position(|v| *v == current)
            .unwrap_or(0);
        self.picker = Some(Picker::new("Verbosity".into(), options, selected));
    }

    /// A /pair setup's model list for a role, preselected on the remembered pick.
    pub(in crate::tui) fn open_pair_model_picker(
        &mut self,
        config: &Config,
        role: Role,
        current: &str,
    ) {
        let options: Vec<_> = config
            .models
            .iter()
            .map(|(alias, model)| {
                let mark = if alias == current { " · current" } else { "" };
                (
                    alias.clone(),
                    format!("{}{mark}", model.provider),
                    PickerChoice::PairModel(role, alias.clone()),
                )
            })
            .collect();
        let selected = options
            .iter()
            .position(|(_, _, c)| matches!(c, PickerChoice::PairModel(_, a) if a == current))
            .unwrap_or(0);
        let title = match role {
            Role::Mentor => "Pair mentor model",
            Role::Executor => "Pair executor model",
        };
        self.picker = Some(Picker::new(title.into(), options, selected));
    }

    /// A /pair setup's effort list for a role's picked model.
    pub(in crate::tui) fn open_pair_effort_picker(
        &mut self,
        config: &Config,
        role: Role,
        alias: &str,
        current: &str,
    ) {
        let options: Vec<_> = config
            .efforts(alias)
            .into_iter()
            .map(|effort| {
                let mark = if effort == current { "current" } else { "" };
                (
                    effort.clone(),
                    mark.to_string(),
                    PickerChoice::PairEffort(role, effort),
                )
            })
            .collect();
        let selected = options
            .iter()
            .position(|(_, _, c)| matches!(c, PickerChoice::PairEffort(_, e) if e == current))
            .unwrap_or(options.len() / 2);
        let title = format!("{} effort for {alias}", role.label());
        self.picker = Some(Picker::new(title, options, selected));
    }

    pub(in crate::tui) fn open_effort_picker(&mut self, config: &Config) {
        let options: Vec<_> = config
            .efforts(&self.status.model_alias)
            .into_iter()
            .map(|effort| {
                let current = if effort == self.status.thinking {
                    "current"
                } else {
                    ""
                };
                (
                    effort.clone(),
                    current.to_string(),
                    PickerChoice::Effort(effort),
                )
            })
            .collect();
        let selected = options
            .iter()
            .position(
                |(_, _, c)| matches!(c, PickerChoice::Effort(e) if *e == self.status.thinking),
            )
            .unwrap_or(0);
        self.picker = Some(Picker::new(
            format!("Thinking effort for {}", self.status.model),
            options,
            selected,
        ));
    }
}
