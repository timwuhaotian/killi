//! The picker itself: the list of options, what choosing one does, and the keys it takes.

use super::super::*;

pub(in crate::tui) struct Picker {
    pub(in crate::tui) title: String,
    /// Each option's name, a note shown beside it, and what choosing it does.
    pub(in crate::tui) options: Vec<(String, String, PickerChoice)>,
    /// What has been typed to narrow the options, matched against their names.
    pub(in crate::tui) query: String,
    /// Indexes into `options` of those matching `query`, best first.
    pub(in crate::tui) shown: Vec<usize>,
    /// Position in `shown`.
    pub(in crate::tui) selected: usize,
    /// Space ticks several options instead of picking one (the custom models list).
    pub(in crate::tui) multi: bool,
    /// Indexes into `options` that are ticked.
    pub(in crate::tui) ticked: std::collections::BTreeSet<usize>,
}

impl Picker {
    pub(in crate::tui) fn new(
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
    pub(in crate::tui) fn filter(&mut self, query: String) {
        let all: Vec<usize> = (0..self.options.len()).collect();
        self.shown = menu::fuzzy_filter(&all, &query, |&i| &self.options[i].0);
        self.query = query;
        self.selected = 0;
    }

    pub(in crate::tui) fn choice(&self) -> Option<&PickerChoice> {
        self.shown.get(self.selected).map(|&i| &self.options[i].2)
    }

    /// Applies the highlighted theme at once, so the /theme picker previews each theme's
    /// colors as the selection moves over it. Nothing is saved: closing the picker without
    /// a pick restores `App::theme_before_preview`, and a pick saves the previewed theme.
    pub(in crate::tui) fn preview_theme(&self) {
        if let Some(PickerChoice::Theme(name)) = self.choice() {
            text::set_theme(name);
        }
    }
}

/// Which model `open_model_picker` picks: the session's, the backup or the advisor.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) enum ModelPick {
    Session,
    Backup,
    Advisor,
}

#[derive(Clone)]
pub(in crate::tui) enum PickerChoice {
    Session(PathBuf),
    Model(String),
    BackupModel(String),
    Advisor(String),
    Effort(String),
    Theme(String),
    Mcp(String),
    Prune(usize),
    Search(String),
    Image(String),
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

impl App {
    pub(in crate::tui) fn on_key_picker(&mut self, key: KeyEvent) -> Idle {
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
                self.image = None;
                if let Some(before) = self.theme_before_preview.take() {
                    text::set_theme(&before);
                    follow = true;
                }
            }
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.picker = None;
                self.update_dismissed();
                self.custom_cancelled();
                self.image = None;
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
                        PickerChoice::Image(preset) => {
                            self.image_pick(&preset);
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
}
