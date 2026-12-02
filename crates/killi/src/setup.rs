//! Everything a session is built from, decided when killi starts: the model, the system prompt
//! and the tool list. `/reload` re-reads the prompt and skills; the tools stay as they started.
//! Both the one-shot mode and the TUI start agents from here.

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
pub(crate) use std::path::Path;
#[cfg(test)]
pub(crate) use std::rc::Rc;
#[cfg(test)]
pub(crate) use crate::agent::Controls;
#[cfg(test)]
pub(crate) use crate::prompt;
#[cfg(test)]
pub(crate) use trust::{load_trusted, save_trusted, trust_fingerprint};

pub struct Setup {
    config: Config,
    cwd: PathBuf,
    /// The model chosen with -m.
    model: Option<String>,
    /// The last /model pick, which a new session starts on without -m.
    last: Choice,
    prompt: SystemPrompt,
    tools: Vec<Value>,
    settings: Settings,
    skills: Skills,
    /// Entries the user's memory held when the prompt was built: what the banner counts and
    /// the headless summary reports, so neither reads the file again.
    memory: usize,
    /// Things worth telling the user at start, such as an MCP server that didn't start.
    notes: Vec<String>,
    /// The start opens without the model's key, for an interactive session whose `/provider`
    /// can add one; a headless run fails on the reason instead.
    defer_key: bool,
}

#[cfg(test)]
mod tests;
