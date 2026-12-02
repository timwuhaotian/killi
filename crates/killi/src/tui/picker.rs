use super::*;

/// The /web-search-config list: each service behind `web_search`, what it needs, and a mark
/// on the one in use.
pub(super) fn search_options(
    current: &crate::config::SearchConfig,
) -> Vec<(String, String, PickerChoice)> {
    let in_use = current.provider.as_deref().unwrap_or("brave");
    let option = |name: &str, what: &str| {
        let mark = if name == in_use { " · in use" } else { "" };
        (
            name.to_string(),
            format!("{what}{mark}"),
            PickerChoice::Search(name.to_string()),
        )
    };
    vec![
        option("brave", "an API key, or the public results page"),
        option("tavily", "an API key"),
        option("keenable", "an API key, or its public endpoint"),
        option("searxng", "your own instance: a URL with the json format"),
    ]
}

pub(super) struct Picker {
    pub(super) title: String,
    /// Each option's name, a note shown beside it, and what choosing it does.
    pub(super) options: Vec<(String, String, PickerChoice)>,
    /// What has been typed to narrow the options, matched against their names.
    pub(super) query: String,
    /// Indexes into `options` of those matching `query`, best first.
    pub(super) shown: Vec<usize>,
    /// Position in `shown`.
    pub(super) selected: usize,
    /// Space ticks several options instead of picking one (the custom models list).
    pub(super) multi: bool,
    /// Indexes into `options` that are ticked.
    pub(super) ticked: std::collections::BTreeSet<usize>,
}

/// A session's row in the resume list: how it began and, once it has moved on, where it
/// was left, so sessions of one folder that began alike (five tabs, one task shape) still
/// read differently.
pub(super) fn session_prompts(first: &str, last: &str) -> String {
    let (first, last) = (one_line(first), one_line(last));
    if first == last {
        return crate::llm::truncate(&first, 70).to_string();
    }
    format!(
        "{} → {}",
        crate::llm::truncate(&first, 32),
        crate::llm::truncate(&last, 36)
    )
}

fn one_line(prompt: &str) -> String {
    prompt.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What `/swarm ` offers: its two modes and a few subagent counts, each chosen into the prompt.
fn swarm_choices() -> Vec<Item> {
    [
        ("on", "turn swarm mode on"),
        ("off", "turn swarm mode off"),
        ("parallel 4", "4 subagents at once"),
        ("parallel 8", "8 subagents at once (default)"),
        ("parallel 16", "16 subagents at once"),
        ("parallel 32", "32 subagents at once"),
    ]
    .into_iter()
    .map(|(value, description)| Item {
        value: value.into(),
        description: description.into(),
    })
    .collect()
}

/// What `/mode ` offers: every reply mode.
fn mode_choices() -> Vec<Item> {
    Mode::ALL
        .into_iter()
        .map(|mode| Item {
            value: mode.name().into(),
            description: mode.about().into(),
        })
        .collect()
}

fn verbosity_choices() -> Vec<Item> {
    Verbosity::ALL
        .into_iter()
        .map(|verbosity| Item {
            value: verbosity.name().into(),
            description: verbosity.about().into(),
        })
        .collect()
}

/// The /web-search-config flow under way: the service picked (none while its list is open),
/// whether killi starts a local SearXNG with Docker or the user points at their own, the
/// instance URL once answered, and the `[search]` the flow started from, for prefilling.
pub(super) struct SearchFlow {
    pub(super) provider: Option<String>,
    /// `None` while the Docker offer waits; `Some(true)` while its start runs.
    pub(super) docker: Option<bool>,
    pub(super) url: Option<String>,
    pub(super) current: crate::config::SearchConfig,
}

/// A /provider flow between its questions: the preset being added. A preset needs only its
/// key; `custom` also collects its protocol, endpoint and name before the key.
pub(super) struct ProviderFlow {
    pub(super) preset: String,
    /// /provider custom's answers so far: the protocol, then the endpoint, then its name.
    pub(super) protocol: Option<String>,
    pub(super) endpoint: Option<String>,
    pub(super) name: Option<String>,
}

/// A /provider custom flow's answers: the provider's name, protocol, endpoint and key.
pub(super) struct CustomFlow {
    pub(super) name: String,
    pub(super) protocol: String,
    pub(super) endpoint: String,
    pub(super) key: String,
}
impl Picker {
    pub(super) fn new(
        title: String,
        options: Vec<(String, String, PickerChoice)>,
        selected: usize,
    ) -> Picker {
        let shown = (0..options.len()).collect();
        Picker {
            title,
            options,
            query: String::new(),
            shown,
            selected,
            multi: false,
            ticked: std::collections::BTreeSet::new(),
        }
    }

    /// Narrows the options to those fuzzy-matching `query` and selects the best.
    pub(super) fn filter(&mut self, query: String) {
        let all: Vec<usize> = (0..self.options.len()).collect();
        self.shown = menu::fuzzy_filter(&all, &query, |&i| &self.options[i].0);
        self.query = query;
        self.selected = 0;
    }

    pub(super) fn choice(&self) -> Option<&PickerChoice> {
        self.shown.get(self.selected).map(|&i| &self.options[i].2)
    }

    /// Applies the highlighted theme at once, so the /theme picker previews each theme's
    /// colors as the selection moves over it. Nothing is saved: closing the picker without
    /// a pick restores `App::theme_before_preview`, and a pick saves the previewed theme.
    pub(super) fn preview_theme(&self) {
        if let Some(PickerChoice::Theme(name)) = self.choice() {
            text::set_theme(name);
        }
    }
}

/// Which model `open_model_picker` picks: the session's, the backup or the advisor.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ModelPick {
    Session,
    Backup,
    Advisor,
}

#[derive(Clone)]
pub(super) enum PickerChoice {
    Session(PathBuf),
    Model(String),
    BackupModel(String),
    Advisor(String),
    Effort(String),
    Theme(String),
    Mcp(String),
    Prune(usize),
    Search(String),
    Provider(String),
    PairModel(Role, String),
    PairEffort(Role, String),
    /// Whether to install the newer killi on offer.
    Update(bool),
    Mode(Mode),
    Verbosity(Verbosity),
    /// Leave with background subagents working: true pauses them, false stops them.
    Quit(bool),
    /// Close the list and carry on.
    Stay,
}

/// The counts `/prune` offers to keep, from fewest to most, each removing something.
pub(super) fn prune_choices(others: usize) -> Vec<usize> {
    [5, 10, 20, 50, 100, 200]
        .into_iter()
        .filter(|&keep| keep < others)
        .collect()
}

/// A /provider preset's question for its key; empty when killi knows no such preset.
fn provider_question(preset: &str) -> &'static str {
    match preset {
        "muse-code" => "Muse Code API key:",
        "opencode-go" => "OpenCode Go API key:",
        "command-code" => "Command Code API key:",
        "anthropic" => "Anthropic API key:",
        "gemini" => "Gemini API key:",
        "grok" => "xAI API key:",
        "kimi" => "Kimi API key:",
        "mimo" => "MiMo API key:",
        "minimax" => "MiniMax API key:",
        "qwen" => "Qwen API key:",
        "stepfun" => "StepFun API key:",
        "unisound" => "Unisound API key:",
        "zai" => "Z.AI API key:",
        "custom" => "API protocol:",
        _ => "",
    }
}

/// A /provider preset's explanation, and the question its key answers.
fn provider_setup(preset: &str) -> (&'static str, &'static str) {
    let note = match preset {
        "opencode-go" => {
            "Writes an `opencode-go` provider with the key, and the models Go serves. Usage: https://opencode.ai/console"
        }
        "command-code" => {
            "Writes a `commandcode` provider with the key, and the models the subscription serves. `killi login command-code` signs in with the browser instead."
        }
        "anthropic" => crate::config::ANTHROPIC_ABOUT,
        "gemini" => crate::config::GEMINI_ABOUT,
        "grok" => crate::config::GROK_ABOUT,
        "kimi" => crate::config::KIMI_ABOUT,
        "mimo" => crate::config::MIMO_ABOUT,
        "minimax" => crate::config::MINIMAX_ABOUT,
        "qwen" => crate::config::QWEN_ABOUT,
        "stepfun" => crate::config::STEPFUN_ABOUT,
        "unisound" => crate::config::UNISOUND_ABOUT,
        "zai" => crate::config::ZAI_ABOUT,
        "custom" => crate::config::CUSTOM_ABOUT,
        _ => crate::config::MUSE_ABOUT,
    };
    (note, provider_question(preset))
}

impl App {
    pub(super) fn on_key_picker(&mut self, key: KeyEvent) -> Idle {
        // The colors changed under the picker (a preview, or closing one): the banner still
        // on screen is repainted in them after the match, once `picker` is let go.
        let mut follow = false;
        let picker = self.picker.as_mut().expect("picker is open");
        match key.code {
            KeyCode::Up => {
                picker.selected = picker.selected.saturating_sub(1);
                if self.theme_before_preview.is_some() {
                    picker.preview_theme();
                    follow = true;
                }
            }
            KeyCode::Down => {
                picker.selected = (picker.selected + 1).min(picker.shown.len().saturating_sub(1));
                if self.theme_before_preview.is_some() {
                    picker.preview_theme();
                    follow = true;
                }
            }
            KeyCode::Esc => {
                self.picker = None;
                self.update_dismissed();
                self.custom_cancelled();
                if let Some(before) = self.theme_before_preview.take() {
                    text::set_theme(&before);
                    follow = true;
                }
            }
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.picker = None;
                self.update_dismissed();
                self.custom_cancelled();
                if let Some(before) = self.theme_before_preview.take() {
                    text::set_theme(&before);
                    follow = true;
                }
            }
            KeyCode::Backspace => {
                let mut query = picker.query.clone();
                query.pop();
                picker.filter(query);
                if self.theme_before_preview.is_some() {
                    picker.preview_theme();
                    follow = true;
                }
            }
            KeyCode::Char(' ') if picker.multi => {
                if let Some(&i) = picker.shown.get(picker.selected)
                    && !picker.ticked.insert(i)
                {
                    picker.ticked.remove(&i);
                }
            }
            KeyCode::Enter | KeyCode::Tab if picker.multi => {
                let ticked: Vec<String> = (0..picker.options.len())
                    .filter(|i| picker.ticked.contains(i))
                    .map(|i| picker.options[i].0.clone())
                    .collect();
                if ticked.is_empty() {
                    self.notice("Tick the models to add with Space; Enter saves them.");
                    return Idle::Continue;
                }
                self.picker = None;
                let Some(flow) = self.custom.take() else {
                    return Idle::Continue;
                };
                return Idle::Input(Input::CustomProvider(flow, ticked));
            }
            KeyCode::Char(c)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                let query = format!("{}{c}", picker.query);
                picker.filter(query);
                if self.theme_before_preview.is_some() {
                    picker.preview_theme();
                    follow = true;
                }
            }
            KeyCode::Enter | KeyCode::Tab => {
                if let Some(choice) = picker.choice().cloned() {
                    if let PickerChoice::Session(path) = &choice
                        && crate::session::is_locked(path)
                    {
                        self.notice(
                            "that session is still running; continue it there, or start /new",
                        );
                        return Idle::Continue;
                    }
                    self.picker = None;
                    return match choice {
                        PickerChoice::Session(path) => Idle::Input(Input::Resume(path)),
                        PickerChoice::Model(alias) => Idle::Input(Input::Model(alias)),
                        PickerChoice::BackupModel(alias) => Idle::Input(Input::BackupModel(alias)),
                        PickerChoice::Advisor(alias) => Idle::Input(Input::Advisor(alias)),
                        PickerChoice::Effort(effort) => Idle::Input(Input::Effort(effort)),
                        PickerChoice::Theme(name) => Idle::Input(Input::Theme(name)),
                        PickerChoice::Mcp(name) => Idle::Input(Input::Mcp(name, true)),
                        PickerChoice::Prune(keep) => Idle::Input(Input::Prune(keep)),
                        PickerChoice::Search(provider) => {
                            self.search_pick(&provider);
                            Idle::Continue
                        }
                        PickerChoice::Provider(preset) => {
                            self.provider_pick(&preset);
                            Idle::Continue
                        }
                        PickerChoice::Update(install) => {
                            self.on_update_choice(install);
                            Idle::Continue
                        }
                        PickerChoice::Mode(mode) => {
                            self.set_mode(mode.name());
                            Idle::Continue
                        }
                        PickerChoice::Verbosity(verbosity) => {
                            self.set_verbosity(verbosity.name());
                            Idle::Continue
                        }
                        PickerChoice::Quit(pause) => Idle::Input(Input::Quit(pause)),
                        PickerChoice::Stay => Idle::Continue,
                        PickerChoice::PairModel(role, alias) => {
                            Idle::Input(Input::PairModel(role, alias))
                        }
                        PickerChoice::PairEffort(role, effort) => {
                            Idle::Input(Input::PairEffort(role, effort))
                        }
                    };
                }
            }
            _ => {}
        }
        if follow {
            self.follow_theme_preview();
        }
        Idle::Continue
    }

    /// Keys for the slash and `@` menus: ↑↓ choose; Tab or Enter runs a command at the start of
    /// the prompt, completes a skill, a later command or a path and fills in an argument; Esc
    /// closes it (the `/` or `@` is then plain text). None lets the key through.
    pub(super) fn on_key_menu(&mut self, key: KeyEvent, menu: &Suggestions) -> Option<Idle> {
        let count = menu.items.len();
        let selected = self.menu_selected.min(count - 1);
        match key.code {
            KeyCode::Up => self.menu_selected = (selected + count - 1) % count,
            KeyCode::Down => self.menu_selected = (selected + 1) % count,
            KeyCode::Esc => self.menu_closed = Some(self.editor.text().to_string()),
            KeyCode::Tab | KeyCode::Enter if !newline_key(&key) => {
                self.choose(menu, selected);
                if runs_at_once(menu, selected) {
                    return Some(self.submit());
                }
            }
            _ => return None,
        }
        Some(Idle::Continue)
    }

    fn choose(&mut self, menu: &Suggestions, index: usize) {
        let value = &menu.items[index].value;
        let with = match menu.fill {
            Fill::Command => format!("/{value} "),
            Fill::Argument => value.clone(),
            Fill::File if value.ends_with('/') => format!("@{}", mention::escape(value)),
            Fill::File => format!("@{} ", mention::escape(value)),
        };
        self.editor.replace_before(menu.start, &with);
    }

    /// The slash or `@` menu for the prompt as typed. While the agent works the slash menu
    /// offers only the commands that run then plus every skill (its prompt queues for the
    /// agent's next step), typed at the start of the prompt, and /effort's choices; files are
    /// offered as ever.
    pub(super) fn suggestions(&mut self) -> Option<Suggestions> {
        if self.picker.is_some() || self.asking.is_some() || self.editor.browsing() {
            return None;
        }
        if self.menu_closed.as_deref() == Some(self.editor.text()) {
            return None;
        }
        if self.files.is_some() {
            let before = self.editor.before_cursor().to_string();
            if let Some((cached, listed, menu)) = &self.file_menu_cache
                && *cached == before
                && *listed == self.files_gen
            {
                return menu.clone();
            }
            let menu = self
                .files
                .as_ref()
                .and_then(|files| menu::files(&before, files));
            self.file_menu_cache = Some((before, self.files_gen, menu.clone()));
            if let Some(menu) = menu {
                return Some(menu);
            }
        }
        if self.busy.is_some() {
            let entries: Vec<Entry> = self
                .entries
                .iter()
                .filter(|e| BUSY_COMMANDS.contains(&e.name.as_str()) || !is_command(&e.name))
                .cloned()
                .collect();
            return menu::suggest(
                self.editor.before_cursor(),
                &entries,
                |command| match command {
                    "effort" | "thinking" => self.effort_choices.clone(),
                    "swarm" => swarm_choices(),
                    "mode" => mode_choices(),
                    "verbosity" => verbosity_choices(),
                    _ => Vec::new(),
                },
            )
            .filter(|menu| menu.fill != Fill::Command || menu.start == 0);
        }
        menu::suggest(
            self.editor.before_cursor(),
            &self.entries,
            |command| match command {
                "model" => self.model_choices.clone(),
                "effort" | "thinking" => self.effort_choices.clone(),
                "theme" => self.theme_choices.clone(),
                "swarm" => swarm_choices(),
                "mode" => mode_choices(),
                "verbosity" => verbosity_choices(),
                _ => Vec::new(),
            },
        )
    }

    /// Starts the menu's selection over when the text changes: on the first item, or on the
    /// current model or effort when it offers those.
    pub(super) fn sync_menu(&mut self) {
        if self.editor.text() == self.menu_text {
            return;
        }
        self.menu_text = self.editor.text().to_string();
        let (model, thinking, skin) = (
            self.status.model_alias.clone(),
            self.status.thinking.clone(),
            text::skin_name(),
        );
        let current =
            |item: &Item| item.value == model || item.value == thinking || item.value == skin;
        self.menu_selected = self
            .suggestions()
            .filter(|m| m.fill == Fill::Argument)
            .and_then(|m| m.items.iter().position(current))
            .unwrap_or(0);
    }

    /// Reads the workspace's paths when the cursor is in an `@` word and forgets them when it
    /// isn't, so the list is as fresh as the `@` and costs nothing between them.
    pub(super) fn sync_files(&mut self) {
        let before = self.editor.before_cursor();
        let word = before.rsplit(char::is_whitespace).next().unwrap_or(before);
        match (word.starts_with('@'), self.files.is_some()) {
            (true, false) => {
                self.files = Some(mention::list(&self.cwd));
                self.files_gen += 1;
            }
            (false, true) => {
                self.files = None;
                self.files_gen += 1;
            }
            _ => {}
        }
    }

    pub(super) fn open_session_picker(&mut self, cwd: &Path) {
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
                let prompt = session_prompts(&s.first_prompt, &s.last_prompt);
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
                        format!("{age:>8}  {prompt}"),
                        format!("{state} · {counts}"),
                        PickerChoice::Session(s.path),
                    )
                } else {
                    (
                        format!("{age:>8}  {prompt}"),
                        counts,
                        PickerChoice::Session(s.path),
                    )
                }
            })
            .collect();
        self.picker = Some(Picker::new("Resume a session".into(), options, 0));
    }

    /// Offers how many of the newest sessions to keep, each choice saying how many it removes.
    pub(super) fn open_prune_picker(&mut self, current: &Path) {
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

    pub(super) fn open_model_picker(&mut self, config: &Config, pick: ModelPick) {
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

    pub(super) fn open_mcp_picker(&mut self, mcp: &Mcp, selected: Option<&str>) {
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

    /// /web-search-config: pick what `web_search` asks, then answer for what that service
    /// needs; the pick is written to the config and applies at once.
    pub(super) fn open_search_picker(&mut self, config: &Config) {
        let in_use = config.search.provider.as_deref().unwrap_or("brave");
        let selected = ["brave", "tavily", "keenable", "searxng"]
            .iter()
            .position(|name| *name == in_use)
            .unwrap_or(0);
        self.search = Some(SearchFlow {
            provider: None,
            docker: None,
            url: None,
            current: config.search.clone(),
        });
        self.picker = Some(Picker::new(
            "Web search service".into(),
            search_options(&config.search),
            selected,
        ));
    }

    /// A service picked from that list or named by `/web-search-config <service>`: ask for
    /// what it needs, prefilled with what the config already has for it.
    pub(super) fn search_pick(&mut self, provider: &str) {
        let Some(mut flow) = self.search.take() else {
            return;
        };
        flow.provider = Some(provider.to_string());
        let current = flow.current.clone();
        let same = current.provider.as_deref().unwrap_or("brave") == provider;
        let key = same.then(|| current.api_key.clone()).flatten();
        let fresh = provider == "searxng" && !same;
        if provider == "searxng" && !fresh {
            // An instance is already configured: edit its URL and key, not the offer.
            flow.docker = Some(false);
        }
        self.search = Some(flow);
        match provider {
            "searxng" => {
                self.search_note();
                if fresh {
                    self.search_question(
                        "SearXNG is self-hosted. Start a local one with Docker, or use an instance you run?",
                        vec!["start one with Docker".into(), "use my own instance".into()],
                    );
                } else {
                    let url = current
                        .url
                        .clone()
                        .unwrap_or_else(|| "http://localhost:8888".into());
                    self.search_ask("SearXNG instance URL:", Some(&url), false);
                }
            }
            "tavily" => self.search_ask("Tavily API key:", key.as_deref(), true),
            "keenable" => self.search_ask(
                "Keenable API key (Enter for none: killi then uses Keenable's public endpoint):",
                key.as_deref(),
                true,
            ),
            _ => self.search_ask(
                "Brave API key (Enter for none: killi then reads Brave's public page):",
                key.as_deref(),
                true,
            ),
        }
    }

    /// What picking SearXNG asks of the user: it is self-hosted, so say what killi calls,
    /// where its settings live, and that Docker is one answer.
    fn search_note(&mut self) {
        self.begin(Kind::Note);
        self.emit(Line::Words(
            format!("{DIM}killi asks {{url}}/search?q=…&format=json. With Docker it starts an instance on localhost:8888 with the json format on; without it, run one yourself and add json to search.formats in its settings.yml.{RESET}"),
            2,
        ));
    }

    /// The /provider list: the presets killi knows how to add, marked when already in.
    pub(super) fn open_provider_picker(&mut self, config: &crate::config::Config) {
        let mark = |on: bool| if on { " · signed in" } else { "" };
        let has = |ours: fn(&crate::config::Provider) -> bool| {
            config.find_provider(ours).is_some_and(|(_, key)| key)
        };
        let options: Vec<(String, String, PickerChoice)> = [
            ("muse-code", "Meta's Muse Code subscription, with the key from the muse CLI", has(crate::config::muse_ours)),
            ("opencode-go", "OpenCode Go, with the API key from its console", crate::login::opencode_go_signed_in()),
            ("command-code", "Command Code, with the API key from its account", crate::login::commandcode_signed_in()),
            ("anthropic", "Anthropic's API, with your API key", has(crate::config::anthropic_ours)),
            ("gemini", "Google's Gemini API, with your AI Studio key", has(crate::config::gemini_ours)),
            ("grok", "xAI's Grok API, with your API key", has(crate::config::grok_ours)),
            ("kimi", "Kimi's coding plan, with your API key", has(crate::config::kimi_ours)),
            ("mimo", "Xiaomi's MiMo, with your API key", has(crate::config::mimo_ours)),
            ("minimax", "MiniMax, with your API key", has(crate::config::minimax_ours)),
            ("qwen", "Qwen, with your API key", has(crate::config::qwen_ours)),
            ("stepfun", "StepFun, with your API key", has(crate::config::stepfun_ours)),
            ("unisound", "Unisound, with your API key", has(crate::config::unisound_ours)),
            ("zai", "Zhipu's Z.AI, with your API key", has(crate::config::zai_ours)),
            (
                "custom",
                "any OpenAI- or Anthropic-compatible endpoint; its models are picked from the list it serves",
                false,
            ),
        ]
        .into_iter()
        .map(|(name, blurb, on)| {
            (
                name.to_string(),
                format!("{blurb}{}", mark(on)),
                PickerChoice::Provider(name.into()),
            )
        })
        .collect();
        self.picker = Some(Picker::new("Provider to add".into(), options, 0));
    }

    /// `/provider <name>`: the preset's one question — its API key, pasted unseen. What the
    /// preset writes is said first, so the key's owner knows where it goes. `custom` asks
    /// its protocol, endpoint and key, then reads the models the endpoint lists.
    pub(super) fn provider_pick(&mut self, preset: &str) {
        if provider_question(preset).is_empty() {
            return self.error(
                "Pick one of: /provider anthropic, gemini, grok, kimi, mimo, minimax, qwen, stepfun, unisound, zai, muse-code, opencode-go, command-code or custom.",
            );
        }
        let (note, question) = provider_setup(preset);
        self.provider = Some(ProviderFlow {
            preset: preset.to_string(),
            protocol: None,
            endpoint: None,
            name: None,
        });
        self.begin(Kind::Note);
        self.emit(Line::Words(format!("{DIM}{note}{RESET}"), 2));
        if preset == "custom" {
            self.custom_protocol_question();
        } else {
            self.search_ask(question, None, true);
        }
    }

    /// The custom flow's first question: which protocol the endpoint speaks.
    fn custom_protocol_question(&mut self) {
        self.search_question("API protocol:", vec!["openai".into(), "anthropic".into()]);
    }

    /// The preset's key: it goes to the config as the next input applies it.
    pub(super) fn provider_answer(&mut self, flow: ProviderFlow, answer: &str) {
        if flow.preset == "custom" {
            return self.custom_answer(flow, answer);
        }
        let answer = answer.trim();
        if answer.is_empty() {
            let preset = flow.preset.clone();
            self.provider = Some(flow);
            self.error("Paste the key; nothing was changed.");
            return self.search_ask(provider_question(&preset), None, true);
        }
        self.commit(format!("  {FIN}↳{RESET} (set)"));
        self.next_input = Some(Input::Provider(flow.preset, answer.to_string()));
    }

    /// `/provider custom` between its questions: the protocol, the endpoint's URL, a name
    /// for the provider (prefilled from the URL), then the key, pasted unseen. Each answer
    /// is echoed; the key's list call runs as the next input applies it.
    pub(super) fn custom_answer(&mut self, mut flow: ProviderFlow, answer: &str) {
        let answer = answer.trim();
        if flow.protocol.is_none() {
            if answer != "openai" && answer != "anthropic" {
                self.error("Pick openai or anthropic.");
                self.provider = Some(flow);
                return self.custom_protocol_question();
            }
            self.commit(format!("  {FIN}↳{RESET} {answer}"));
            flow.protocol = Some(answer.to_string());
            self.provider = Some(flow);
            let question = if answer == "anthropic" {
                "Base URL, such as https://api.anthropic.com:"
            } else {
                "Base URL, such as https://api.openai.com/v1:"
            };
            return self.search_ask(question, None, false);
        }
        if flow.endpoint.is_none() {
            let protocol = flow.protocol.clone().expect("the protocol was answered");
            let question = if protocol == "anthropic" {
                "Base URL, such as https://api.anthropic.com:"
            } else {
                "Base URL, such as https://api.openai.com/v1:"
            };
            if !(answer.starts_with("http://") || answer.starts_with("https://")) {
                self.error("The endpoint is its URL, starting http:// or https://.");
                self.provider = Some(flow);
                return self.search_ask(question, Some(answer), false);
            }
            // Anthropic's paths start at /v1, which killi adds itself; a base ending in it
            // would double up.
            let url = answer.trim_end_matches('/');
            let url = if protocol == "anthropic" {
                url.strip_suffix("/v1").unwrap_or(url)
            } else {
                url
            };
            self.commit(format!("  {FIN}↳{RESET} {}", text::sanitize(url)));
            flow.endpoint = Some(url.to_string());
            self.provider = Some(flow);
            let suggested = crate::config::custom_suggested_name(url);
            return self.search_ask(
                "Provider name, as /model lists its models:",
                Some(&suggested),
                false,
            );
        }
        if flow.name.is_none() {
            let suggested = crate::config::custom_suggested_name(
                flow.endpoint.as_deref().expect("the endpoint was answered"),
            );
            let name = if answer.is_empty() {
                suggested
            } else {
                crate::config::custom_name(answer)
            };
            self.commit(format!("  {FIN}↳{RESET} {}", text::sanitize(&name)));
            flow.name = Some(name);
            self.provider = Some(flow);
            return self.search_ask("API key:", None, true);
        }
        if answer.is_empty() {
            self.error("Paste the key; nothing was changed.");
            self.provider = Some(flow);
            return self.search_ask("API key:", None, true);
        }
        self.commit(format!("  {FIN}↳{RESET} (set)"));
        self.next_input = Some(Input::CustomFetch(CustomFlow {
            name: flow.name.clone().expect("the name was answered"),
            protocol: flow.protocol.clone().expect("the protocol was answered"),
            endpoint: flow.endpoint.clone().expect("the endpoint was answered"),
            key: answer.to_string(),
        }));
    }

    /// Closes the custom models list without writing: Esc or Ctrl+C on its picker.
    fn custom_cancelled(&mut self) {
        if self.custom.take().is_some() {
            self.notice("/provider custom cancelled; nothing was changed.");
        }
    }

    /// One question of the flow, shown as the ask tool's questions are, with the answer typed
    /// into the prompt. Nobody waits on the reply: `answer` routes it back into the flow.
    pub(super) fn search_ask(&mut self, text: &str, prefill: Option<&str>, secret: bool) {
        self.search_question(text, Vec::new());
        if secret {
            self.asking.as_mut().expect("a question is open").secret = true;
        }
        if let Some(fill) = prefill.filter(|fill| !fill.is_empty()) {
            self.editor.insert(fill);
        }
    }

    /// One choice of the flow: a question whose options are picked, not typed.
    fn search_question(&mut self, text: &str, options: Vec<String>) {
        self.begin(Kind::Note);
        self.emit(Line::Words(
            format!("{BOLD}{FIN}?{RESET} {BOLD}{text}{RESET}"),
            2,
        ));
        let (reply, _) = tokio::sync::oneshot::channel::<String>();
        self.asking = Some(Asking {
            question: Question {
                text: text.to_string(),
                options,
                plan: false,
                reply,
            },
            selected: 0,
            internal: true,
            secret: false,
        });
    }

    /// One answer of the flow: the Docker offer, the instance URL (validated), or the key;
    /// once all are in, the pick goes to the config file and this session as `Input::Search`.
    pub(super) fn search_answer(&mut self, answer: &str, secret: bool) {
        let Some(mut flow) = self.search.take() else {
            return;
        };
        let answer = answer.trim();
        let provider = flow.provider.clone().unwrap_or_default();
        if provider == "searxng" && flow.url.is_none() && flow.docker.is_none() {
            let echo = format!("  {FIN}↳{RESET} {answer}");
            if answer.contains("Docker") {
                flow.docker = Some(true);
                self.search = Some(flow);
                self.commit(echo);
                self.begin(Kind::Note);
                self.commit(format!("{DIM}Starting SearXNG with Docker; the first run pulls the image, which can take a few minutes.{RESET}"));
                self.searxng = Some(Box::pin(crate::tools::start_searxng()));
                return;
            }
            flow.docker = Some(false);
            self.commit(echo);
            self.search = Some(flow);
            return self.search_ask(
                "SearXNG instance URL:",
                Some("http://localhost:8888"),
                false,
            );
        }
        if provider == "searxng" && flow.url.is_none() {
            if !(answer.starts_with("http://") || answer.starts_with("https://")) {
                self.error("The instance is its URL, such as http://localhost:8888.");
                self.search = Some(flow);
                return self.search_ask("SearXNG instance URL:", Some(answer), false);
            }
            self.commit(format!("  {FIN}↳{RESET} {answer}"));
            flow.url = Some(answer.to_string());
            let key = (flow.current.provider.as_deref().unwrap_or("brave") == "searxng")
                .then(|| flow.current.api_key.clone())
                .flatten();
            self.search = Some(flow);
            return self.search_ask(
                "SearXNG API key, if the instance asks for one (Enter for none):",
                key.as_deref(),
                true,
            );
        }
        let echo = if answer.is_empty() {
            "(none)"
        } else if secret {
            "(set)"
        } else {
            answer
        };
        self.commit(format!("  {FIN}↳{RESET} {}", text::sanitize(echo)));
        if answer.is_empty() && provider == "tavily" {
            return self.error("web_search with Tavily needs an API key; nothing was changed.");
        }
        self.next_input = Some(Input::Search(
            provider,
            flow.url,
            (!answer.is_empty()).then(|| answer.to_string()),
        ));
    }

    /// The /theme list: every color theme, what it looks like, and a mark on the one in use.
    /// Moving the selection previews the highlighted theme until a pick saves it or the
    /// picker closes, which restores the theme this one opened on.
    pub(super) fn open_theme_picker(&mut self) {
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
    pub(super) fn open_mode_picker(&mut self) {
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
    pub(super) fn open_verbosity_picker(&mut self) {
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
    pub(super) fn open_pair_model_picker(&mut self, config: &Config, role: Role, current: &str) {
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
    pub(super) fn open_pair_effort_picker(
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

    pub(super) fn open_effort_picker(&mut self, config: &Config) {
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
