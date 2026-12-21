mod models;
mod overview;
mod session;
mod settings;
mod trust;

use std::path::PathBuf;

use serde_json::Value;

use crate::agent::Settings;
use crate::config::Config;
use crate::prompt::SystemPrompt;
use crate::session::Choice;
use crate::skills::Skills;

pub use overview::Overview;

pub(crate) use models::{advisor_client, known, requested_model, subagent_timeout};
pub(crate) use trust::{dedupe_eager, trusted_project_eager};

#[cfg(test)]
pub(crate) use crate::agent::Controls;
#[cfg(test)]
pub(crate) use crate::prompt;
#[cfg(test)]
pub(crate) use std::path::Path;
#[cfg(test)]
pub(crate) use std::rc::Rc;
#[cfg(test)]
pub(crate) use trust::{load_trusted, save_trusted, trust_fingerprint};

pub struct Setup {
    config: Config,
    cwd: PathBuf,

    model: Option<String>,

    last: Choice,
    prompt: SystemPrompt,
    tools: Vec<Value>,
    settings: Settings,
    skills: Skills,

    memory: usize,

    notes: Vec<String>,

    defer_key: bool,
}

#[cfg(test)]
mod tests;
