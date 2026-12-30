use crate::config::{
    DEFAULT_COMPACT_AT, DEFAULT_MAX_STEPS, DEFAULT_NOTIFY_AFTER_SECONDS, DEFAULT_RECAP,
    DEFAULT_SUBAGENT_TIMEOUT_MINUTES, DEFAULT_SWARM_PARALLEL, SkydiveInput,
};

#[test]
fn the_defaults_are_the_documented_numbers() {
    assert_eq!(DEFAULT_MAX_STEPS, 200);
    assert_eq!(DEFAULT_SWARM_PARALLEL, 8);
    assert_eq!(DEFAULT_SUBAGENT_TIMEOUT_MINUTES, 30);
    assert_eq!(DEFAULT_NOTIFY_AFTER_SECONDS, 10);
    assert_eq!(DEFAULT_COMPACT_AT, 256_000);
    const { assert!(DEFAULT_RECAP) };
}

#[test]
fn the_config_template_quotes_the_defaults() {
    let template = super::super::template();
    assert!(
        template.contains(&format!("swarm_parallel = {DEFAULT_SWARM_PARALLEL} ")),
        "{template}"
    );
    assert!(
        template.contains(&format!(
            "subagent_timeout = {DEFAULT_SUBAGENT_TIMEOUT_MINUTES} "
        )),
        "{template}"
    );
    assert!(
        template.contains(&format!("# max_steps = {DEFAULT_MAX_STEPS} ")),
        "{template}"
    );
}

#[test]
fn a_config_without_the_settings_takes_the_defaults() {
    let agent = crate::config::AgentConfig::default();
    assert_eq!(agent.max_steps(), Some(DEFAULT_MAX_STEPS));
    let template: crate::config::Config = toml::from_str(&super::super::template()).unwrap();
    assert_eq!(template.agent.swarm_parallel, Some(DEFAULT_SWARM_PARALLEL));
    assert_eq!(
        template.agent.subagent_timeout,
        Some(DEFAULT_SUBAGENT_TIMEOUT_MINUTES)
    );
}

#[test]
fn skydive_input_defaults_to_text_and_rejects_unknown_modes() {
    for (text, expected) in [
        ("", SkydiveInput::Text),
        ("[ui]\nfullscreen = true", SkydiveInput::Text),
        ("[ui]\nskydive_input = 'text'", SkydiveInput::Text),
        ("[ui]\nskydive_input = 'audio'", SkydiveInput::Audio),
    ] {
        let config: crate::config::Config = toml::from_str(text).unwrap();
        assert_eq!(config.ui.skydive_input, expected, "{text}");
    }
    assert!(toml::from_str::<crate::config::Config>("[ui]\nskydive_input = 'voice'").is_err());
}

#[test]
fn the_template_renders_the_old_text() {
    let expected = include_str!("old_template.txt").replace("\r\n", "\n");
    assert_eq!(super::super::template(), expected);
}
