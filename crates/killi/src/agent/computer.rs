use super::*;
use crate::tools::computer::{app, valid_app};

const USAGE: &str =
    "Usage: /computer-use <bundle-id> (session) | once <bundle-id> (next task) | off";

#[derive(Default)]
enum Grant {
    #[default]
    Off,
    Once(String),
    Session(String),
}

#[derive(Default)]
pub(super) struct ComputerUse {
    grant: Grant,
    pub(super) active: Weak<String>,
}

impl ComputerUse {
    pub(super) fn new(peer_task: bool) -> Self {
        let mut access = Self::default();
        if !peer_task && let Some(id) = app() {
            access.grant = Grant::Session(id);
        }
        access
    }

    pub(super) fn begin_turn(&mut self) -> Option<Rc<String>> {
        let id = match &self.grant {
            Grant::Off => return None,
            Grant::Once(id) => {
                let id = id.clone();
                self.grant = Grant::Off;
                id
            }
            Grant::Session(id) => id.clone(),
        };
        let app = Rc::new(id);
        self.active = Rc::downgrade(&app);
        Some(app)
    }
}

impl Agent {
    pub(crate) fn computer_use(&mut self, arg: &str) -> String {
        if self.depth > 0 || self.settings.peer_task {
            return "Only the main session can use computer.".into();
        }
        let mut args = arg.split_whitespace();
        match (args.next(), args.next(), args.next()) {
            (None, _, _) => {}
            (Some("off"), None, _) => self.computer.grant = Grant::Off,
            (Some("once"), Some(id), None) if valid_app(id) => {
                self.computer.grant = Grant::Once(id.into());
            }
            (Some(id), None, _) if id != "once" && valid_app(id) => {
                self.computer.grant = Grant::Session(id.into());
            }
            _ => return USAGE.into(),
        }
        let status = match &self.computer.grant {
            Grant::Off => "Computer use: off".into(),
            Grant::Once(id) => format!("Computer use: {id} (next task only)"),
            Grant::Session(id) => format!("Computer use: {id} (this session)"),
        };
        if arg.trim().is_empty() {
            format!("{status}\n{USAGE}")
        } else {
            status
        }
    }
}
