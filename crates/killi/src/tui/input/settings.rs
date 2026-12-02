//! The session's settings: plan mode, the working mode, the reply length and the swarm.

use super::super::*;

impl App {
    pub(in crate::tui) fn toggle_plan(&mut self) {
        let on = !self.controls.plan.get();
        self.controls.plan.set(on);
        self.notice(if on {
            "Plan mode on: the agent researches and plans; writes are blocked until you approve its plan."
        } else {
            "Plan mode off."
        });
    }

    /// Switches the working mode named `name` in this session and saves it as `[agent] mode`,
    /// so later sessions start in it too. The agent hears of it at its next step.
    pub(in crate::tui) fn set_mode(&mut self, name: &str) {
        let Some(mode) = Mode::parse(&name.to_lowercase()) else {
            let names: Vec<_> = Mode::ALL.iter().map(|m| m.name()).collect();
            let hint = match Verbosity::parse(&name.to_lowercase()) {
                Some(_) => format!(" Reply length moved to /verbosity {name}."),
                None => String::new(),
            };
            self.error(&format!(
                "No mode “{name}”; choose {}.{hint}",
                names.join(" or ")
            ));
            return;
        };
        self.controls.mode.set(mode);
        self.notice(&format!("Mode {}: {}.", mode.name(), mode.about()));
        let path = crate::config::killi_home().join("config.toml");
        match crate::config::set_mode(&path, mode) {
            Ok(()) => self.notice(&format!("Saved to {}.", path.display())),
            Err(e) => self.error_report(&e),
        }
    }

    /// Switches the reply verbosity named `name` in this session and saves it as
    /// `[agent] verbosity`, so later sessions start with it too.
    pub(in crate::tui) fn set_verbosity(&mut self, name: &str) {
        let Some(verbosity) = Verbosity::parse(&name.to_lowercase()) else {
            let names: Vec<_> = Verbosity::ALL.iter().map(|v| v.name()).collect();
            self.error(&format!(
                "No verbosity “{name}”; choose {}.",
                names.join(" or ")
            ));
            return;
        };
        self.controls.verbosity.set(verbosity);
        self.notice(&format!(
            "Verbosity {}: {}.",
            verbosity.name(),
            verbosity.about()
        ));
        let path = crate::config::killi_home().join("config.toml");
        match crate::config::set_verbosity(&path, verbosity) {
            Ok(()) => self.notice(&format!("Saved to {}.", path.display())),
            Err(e) => self.error_report(&e),
        }
    }

    /// Toggles swarm mode in this session; `persist` also writes `[agent] swarm`, which only
    /// the explicit `on`/`off` forms do.
    pub(in crate::tui) fn set_swarm(&mut self, on: bool, persist: bool) {
        self.controls.swarm.set(on);
        self.notice(if on {
            "Swarm mode on: the agent splits the work across many subagents with agent_swarm."
        } else {
            "Swarm mode off."
        });
        if persist {
            let path = crate::config::killi_home().join("config.toml");
            match crate::config::set_swarm(&path, on) {
                Ok(()) => self.notice(&format!("Saved to {}.", path.display())),
                Err(e) => self.error_report(&e),
            }
        }
    }
}
