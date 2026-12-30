mod agent;
mod models;
mod provider;
mod text;
mod ui;

#[cfg(test)]
mod tests;

#[cfg(test)]
use super::*;

pub use agent::{set_mode, set_swarm, set_swarm_parallel, set_verbosity};
pub use models::{remove_models, set_advisor_model, set_backup_model, set_model_effort};
pub use provider::remove_provider_key;
pub use ui::{set_image, set_search, set_skydive_input, set_ui_theme};

pub(super) use models::set_default_model;
pub(crate) use models::with_model_field;
pub(super) use provider::{KEY_FIELDS, with_provider_fields};
