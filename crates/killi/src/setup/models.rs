use crate::config::{Config, DEFAULT_SUBAGENT_TIMEOUT_MINUTES};
use crate::llm::Client;
use crate::session::Choice;

pub(crate) fn advisor_client(config: &Config) -> Option<Client> {
    config
        .advisor_model
        .as_deref()
        .filter(|alias| config.model_allowed(alias))
        .and_then(|alias| {
            config
                .resolve_for(Some(alias), crate::config::Surface::Advisor)
                .and_then(|model| Client::for_surface(model, crate::config::Surface::Advisor))
                .ok()
        })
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
        !config.model_allowed(alias)
            || !config.model_supports(alias, crate::config::Surface::Root)
            || (defer_key && config.missing_key(Some(alias)))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_advisor_can_be_text_only_but_a_root_agent_cannot() {
        let config: Config = toml::from_str(
            "advisor_model = \"test/text\"\n\
             [providers.test]\ntype = \"openai\"\napi_key = \"k\"\n\
             [models.\"test/text\"]\nprovider = \"test\"\nmodel = \"text\"\ncapabilities = { tool_use = false }\n",
        )
        .unwrap();
        assert!(advisor_client(&config).is_some());
        assert!(
            config
                .resolve_for(Some("test/text"), crate::config::Surface::Root)
                .is_err()
        );
    }

    #[test]
    fn implicit_model_selection_falls_back_from_a_text_only_default_or_last_choice() {
        let config: Config = toml::from_str(
            "default_model = \"test/text\"\n\
             [providers.test]\ntype = \"openai\"\napi_key = \"k\"\n\
             [models.\"test/text\"]\nprovider = \"test\"\nmodel = \"text\"\ncapabilities = { tool_use = false }\n\
             [models.\"test/root\"]\nprovider = \"test\"\nmodel = \"root\"\n",
        )
        .unwrap();
        let last = Choice {
            model: Some("test/text".into()),
            effort: None,
        };
        assert_eq!(
            requested_model(&config, None, &Choice::default(), false).as_deref(),
            Some("test/root")
        );
        assert_eq!(
            requested_model(&config, None, &last, false).as_deref(),
            Some("test/root")
        );
        assert_eq!(
            requested_model(&config, Some("test/text"), &Choice::default(), false).as_deref(),
            Some("test/text"),
            "an explicit choice still gets the useful surface error"
        );
    }
}
