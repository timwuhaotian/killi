use crate::config::{Config, DEFAULT_SUBAGENT_TIMEOUT_MINUTES};
use crate::llm::Client;
use crate::session::Choice;

/// The advisor client the config's `advisor_model` names, if it resolves; an unknown or
/// filtered advisor, or one without a key, is none.
pub(crate) fn advisor_client(config: &Config) -> Option<Client> {
    config
        .advisor_model
        .as_deref()
        .filter(|alias| config.model_allowed(alias))
        .and_then(|alias| config.resolve(Some(alias)).and_then(Client::new).ok())
}

/// `[agent] subagent_timeout` as a duration; zero is no limit.
pub(crate) fn subagent_timeout(config: &Config) -> std::time::Duration {
    let minutes = config
        .agent
        .subagent_timeout
        .unwrap_or(DEFAULT_SUBAGENT_TIMEOUT_MINUTES);
    std::time::Duration::from_secs(minutes.saturating_mul(60))
}

/// The model `choice` names, when the config still has it.
pub(crate) fn known<'a>(config: &Config, choice: &'a Choice) -> Option<&'a str> {
    choice
        .model
        .as_deref()
        .filter(|alias| config.models.contains_key(*alias))
}

/// The model a new session starts on: `-m`, else the last `/model` pick, else the config's
/// default. When `[models_filter]` hides that model, or an interactive start may fix its
/// missing key, the first keyed model the filter keeps is used instead. A keyed default is
/// kept over the first keyed model. `None` when no model is configured at all.
pub(crate) fn requested_model(
    config: &Config,
    model: Option<&str>,
    last: &Choice,
    defer_key: bool,
) -> Option<String> {
    let requested = model
        .or(known(config, last))
        .or(config.default_model.as_deref());
    let blocked = requested.is_none_or(|alias| {
        !config.model_allowed(alias) || (defer_key && config.missing_key(Some(alias)))
    });
    if model.is_none() && blocked {
        config
            .first_keyed()
            .map(String::from)
            .or_else(|| requested.map(String::from))
    } else {
        requested.map(String::from)
    }
}
