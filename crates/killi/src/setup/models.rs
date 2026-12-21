use crate::config::{Config, DEFAULT_SUBAGENT_TIMEOUT_MINUTES};
use crate::llm::Client;
use crate::session::Choice;

pub(crate) fn advisor_client(config: &Config) -> Option<Client> {
    config
        .advisor_model
        .as_deref()
        .filter(|alias| config.model_allowed(alias))
        .and_then(|alias| config.resolve(Some(alias)).and_then(Client::new).ok())
}

pub(crate) fn subagent_timeout(config: &Config) -> std::time::Duration {
    let minutes = config
        .agent
        .subagent_timeout
        .unwrap_or(DEFAULT_SUBAGENT_TIMEOUT_MINUTES);
    std::time::Duration::from_secs(minutes.saturating_mul(60))
}

pub(crate) fn known<'a>(config: &Config, choice: &'a Choice) -> Option<&'a str> {
    choice
        .model
        .as_deref()
        .filter(|alias| config.models.contains_key(*alias))
}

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
