mod defaults;
mod import;
mod provider;

use super::{
    Config, import_claude_from, import_codex_from, import_gemini_from, import_omp_from, read_yaml,
};

#[test]
fn compact_at_accepts_tokens_or_a_percent() {
    let tokens: super::Config = toml::from_str("[agent]\ncompact_at = 300000\n").unwrap();
    assert_eq!(
        tokens.agent.compact_at,
        Some(super::CompactAt::Tokens(300_000))
    );
    let eighty: super::Config = toml::from_str("[agent]\ncompact_at = 80\n").unwrap();
    assert_eq!(eighty.agent.compact_at, Some(super::CompactAt::Tokens(80)));
    let percent: super::Config = toml::from_str("[agent]\ncompact_at = \"80%\"\n").unwrap();
    assert_eq!(
        percent.agent.compact_at,
        Some(super::CompactAt::Percent(80))
    );
    let zero: super::Config = toml::from_str("[agent]\ncompact_at = \"0%\"\n").unwrap();
    assert_eq!(zero.agent.compact_at, Some(super::CompactAt::Percent(0)));
    for bad in [
        "\"101%\"",
        "\"80\"",
        "\"80.5%\"",
        "\"%\"",
        "\"-5%\"",
        "80.5",
        "-5",
    ] {
        assert!(
            toml::from_str::<super::Config>(&format!("[agent]\ncompact_at = {bad}\n")).is_err(),
            "{bad} is rejected"
        );
    }
}

#[test]
fn template_parses_without_a_model() {
    let config: super::Config = toml::from_str(&super::template()).unwrap();
    assert!(
        config.models.is_empty() && config.providers.is_empty(),
        "providers are added by /provider or an API key already in the environment"
    );
    assert_eq!(config.default_model, None);
    assert_eq!(config.agent.swarm, Some(true));
    assert_eq!(config.agent.swarm_parallel, Some(8));
}

#[test]
fn starting_config_resolves_a_keyed_openai_model() {
    // SAFETY: no other test reads or writes OPENAI_API_KEY.
    unsafe { std::env::set_var("OPENAI_API_KEY", "test-key") };
    let text = super::starting_config() + &super::prompt_section();
    let config: super::Config = toml::from_str(&text).unwrap();
    assert_eq!(config.default_model.as_deref(), Some("openai/gpt-5.5"));
    assert_eq!(
        config.providers["openai"].api_key_env.as_deref(),
        Some("OPENAI_API_KEY")
    );
    let model = config.resolve(None).unwrap();
    assert_eq!(model.alias, "openai/gpt-5.5");
    assert_eq!(model.protocol, super::Protocol::Responses);
}

#[test]
fn a_filtered_addition_does_not_become_the_default_model() {
    let (text, _, _, added) = super::with_models(
        "[models_filter.chatgpt]\nexclude = [\"gpt-a\"]\n",
        &chatgpt(vec![plan_model("gpt-a")]),
    )
    .unwrap();
    assert_eq!(added, ["chatgpt/gpt-a"]);
    let config: super::Config = toml::from_str(&text).unwrap();
    assert_eq!(config.default_model, None);

    let root = crate::test_temp::TempDir::new("killi-filtered-add");
    let path = root.join("config.toml");
    std::fs::write(&path, text).unwrap();
    super::remove_models(&path, "chatgpt", &[]).unwrap();
    let config: super::Config = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert!(config.models.is_empty() && config.default_model.is_none());
}

#[test]
fn thinking_follows_the_model_and_ignores_a_former_global_effort() {
    let base = "[providers.test]\ntype = \"openai\"\napi_key = \"k\"\n\n[models.\"test/model\"]\nprovider = \"test\"\nmodel = \"model\"\n";
    let off: super::Config =
        toml::from_str(&format!("[thinking]\nenabled = false\n{base}")).unwrap();
    assert_eq!(
        off.resolve(Some("test/model")).unwrap().thinking,
        super::Thinking::Off
    );

    let legacy: super::Config =
        toml::from_str(&format!("[thinking]\neffort = \"high\"\n{base}")).unwrap();
    assert_eq!(
        legacy.resolve(Some("test/model")).unwrap().thinking,
        super::Thinking::On
    );

    let own: super::Config = toml::from_str(&format!(
        "{base}default_effort = \"low\"\nsupport_efforts = [\"low\", \"medium\", \"high\"]\n"
    ))
    .unwrap();
    assert_eq!(
        own.resolve(Some("test/model")).unwrap().thinking,
        super::Thinking::Effort("low".into()),
        "the model's default wins"
    );

    let middle: super::Config = toml::from_str(&format!(
        "{base}support_efforts = [\"low\", \"medium\", \"high\"]\n"
    ))
    .unwrap();
    assert_eq!(
        middle.resolve(Some("test/model")).unwrap().thinking,
        super::Thinking::Effort("medium".into()),
        "without one, the middle of the supported efforts"
    );
}

#[test]
fn a_default_effort_of_off_degrades_on_an_always_thinking_model() {
    let base = "[providers.test]\ntype = \"openai\"\napi_key = \"k\"\n\n[models.\"test/always\"]\nprovider = \"test\"\nmodel = \"always\"\ncapabilities = [\"tool_use\", \"thinking\", \"always_thinking\"]\ndefault_effort = \"off\"\n";
    let model = toml::from_str::<super::Config>(base)
        .unwrap()
        .resolve(Some("test/always"))
        .unwrap();
    assert_eq!(model.thinking, super::Thinking::On);
    crate::llm::Client::new(model).unwrap();

    let declared =
        toml::from_str::<super::Config>(&format!("{base}support_efforts = [\"low\", \"high\"]\n"))
            .unwrap()
            .resolve(Some("test/always"))
            .unwrap();
    assert_eq!(
        declared.thinking,
        super::Thinking::Effort("high".into()),
        "a declared effort in the middle stands in for off"
    );
    crate::llm::Client::new(declared).unwrap();

    let disabled = toml::from_str::<super::Config>(&format!("[thinking]\nenabled = false\n{base}"))
        .unwrap()
        .resolve(Some("test/always"))
        .unwrap();
    assert_ne!(disabled.thinking, super::Thinking::Off);

    let plain = toml::from_str::<super::Config>(
        "[providers.test]\ntype = \"openai\"\napi_key = \"k\"\n\n[models.\"test/plain\"]\nprovider = \"test\"\nmodel = \"plain\"\ndefault_effort = \"off\"\n",
    )
    .unwrap()
    .resolve(Some("test/plain"))
    .unwrap();
    assert_eq!(
        plain.thinking,
        super::Thinking::Off,
        "a model that can stop thinking keeps effort off"
    );
}

#[test]
fn effort_choices_follow_the_capability_matrix() {
    let base = "[providers.test]\ntype = \"openai\"\napi_key = \"k\"\n";
    let config: super::Config = toml::from_str(&format!(
        "{base}\n[models.\"test/plain\"]\nprovider = \"test\"\nmodel = \"plain\"\ncapabilities = {{ tool_use = true, thinking = false }}\n\
         [models.\"test/always\"]\nprovider = \"test\"\nmodel = \"always\"\ncapabilities = [\"tool_use\", \"thinking\", \"always_thinking\"]\n\
         [models.\"test/legacy\"]\nprovider = \"test\"\nmodel = \"legacy\"\n"
    ))
    .unwrap();
    assert_eq!(config.efforts("test/plain"), ["off"]);
    assert_eq!(
        config.efforts("test/always"),
        ["on", "low", "medium", "high"]
    );
    assert_eq!(
        config.efforts("test/legacy"),
        ["off", "on", "low", "medium", "high"]
    );
}

#[test]
fn a_chatgpt_model_needs_no_key_and_speaks_responses() {
    let source = "[providers.plan]\ntype = \"chatgpt\"\n\n[models.\"plan/gpt-a\"]\nprovider = \"plan\"\nmodel = \"gpt-a\"\nmax_output_size = 1000\n";
    let config: super::Config = toml::from_str(source).unwrap();
    let model = config.resolve(Some("plan/gpt-a")).unwrap();
    assert_eq!(model.protocol, super::Protocol::Responses);
    assert!(model.plan == Some(super::Plan::ChatGpt) && model.api_key.is_empty());
    assert_eq!(model.base_url, "https://api.openai.com/v1");
    assert!(
        !config.missing_key(Some("plan/gpt-a")),
        "a ChatGPT plan needs no key"
    );
    assert_eq!(config.chatgpt_model(Some("plan/gpt-a")), Some("plan/gpt-a"));

    let chat: super::Config = toml::from_str(&format!("{source}protocol = \"openai\"\n")).unwrap();
    assert!(
        chat.resolve(Some("plan/gpt-a"))
            .unwrap_err()
            .to_string()
            .contains("only the Responses API")
    );
    let template: super::Config = toml::from_str(&super::template()).unwrap();
    assert_eq!(template.chatgpt_model(None), None);
}

#[test]
fn a_grok_plan_needs_no_key_and_its_token_goes_only_to_xai() {
    let source = "[providers.grok]\ntype = \"grok\"\nbase_url = \"https://gateway.example/v1\"\n\n[models.\"grok/grok-4.7\"]\nprovider = \"grok\"\nmodel = \"grok-4.7\"\n";
    let config: super::Config = toml::from_str(source).unwrap();
    let model = config.resolve(Some("grok/grok-4.7")).unwrap();
    assert_eq!(model.protocol, super::Protocol::Responses);
    assert_eq!(model.plan, Some(super::Plan::Grok));
    assert!(model.api_key.is_empty());
    assert_eq!(model.base_url, super::GROK_BASE_URL);
    assert!(!config.missing_key(Some("grok/grok-4.7")));
    assert_eq!(config.first_keyed(), None, "a plan is not a keyed provider");
    let chat: super::Config = toml::from_str(&format!("{source}protocol = \"openai\"\n")).unwrap();
    assert!(chat.resolve(Some("grok/grok-4.7")).is_err());
}

#[test]
fn a_copilot_model_needs_no_key_and_speaks_each_protocol() {
    let source = "[providers.copilot]\ntype = \"copilot\"\n\n\
                  [models.\"copilot/claude\"]\nprovider = \"copilot\"\nmodel = \"claude-sonnet-5\"\nprotocol = \"anthropic\"\n\
                  [models.\"copilot/gpt\"]\nprovider = \"copilot\"\nmodel = \"gpt-5.4\"\nprotocol = \"openai_responses\"\n\
                  [models.\"copilot/chat\"]\nprovider = \"copilot\"\nmodel = \"gpt-4o\"\nprotocol = \"openai\"\n";
    let config: super::Config = toml::from_str(source).unwrap();
    let claude = config.resolve(Some("copilot/claude")).unwrap();
    assert_eq!(claude.protocol, super::Protocol::Anthropic);
    assert_eq!(claude.plan, Some(super::Plan::Copilot));
    assert!(claude.api_key.is_empty());
    assert_eq!(claude.base_url, super::COPILOT_BASE_URL);
    assert_eq!(
        config.resolve(Some("copilot/gpt")).unwrap().protocol,
        super::Protocol::Responses
    );
    assert_eq!(
        config.resolve(Some("copilot/chat")).unwrap().protocol,
        super::Protocol::OpenAi
    );
    assert!(!config.missing_key(Some("copilot/claude")));
    assert_eq!(config.first_keyed(), None, "a plan is not a keyed provider");
    assert_eq!(
        config.copilot_model(Some("copilot/claude")),
        Some("copilot/claude")
    );

    let enterprise: super::Config = toml::from_str(
        "[providers.copilot]\ntype = \"copilot\"\nbase_url = \"https://api.business.githubcopilot.com\"\n\n\
         [models.\"copilot/gpt\"]\nprovider = \"copilot\"\nmodel = \"gpt-5.4\"\n",
    )
    .unwrap();
    assert_eq!(
        enterprise.resolve(Some("copilot/gpt")).unwrap().base_url,
        "https://api.business.githubcopilot.com"
    );

    let default: super::Config = toml::from_str(
        "[providers.copilot]\ntype = \"copilot\"\n\n[models.\"copilot/gpt\"]\nprovider = \"copilot\"\nmodel = \"gpt-5.4\"\n",
    )
    .unwrap();
    assert_eq!(
        default.resolve(Some("copilot/gpt")).unwrap().protocol,
        super::Protocol::Responses
    );
    let template: super::Config = toml::from_str(&super::template()).unwrap();
    assert_eq!(template.copilot_model(None), None);
}

fn plan_model(id: &str) -> super::NewModel {
    super::NewModel {
        id: id.into(),
        context: Some(272000),
        images: true,
        thinking: true,
        tools: true,
        efforts: vec!["low".into(), "high".into()],
        default_effort: Some("low".into()),
        ..super::NewModel::default()
    }
}

fn chatgpt(models: Vec<super::NewModel>) -> super::Additions {
    super::Additions {
        name: "chatgpt".into(),
        ours: |provider| provider.kind == "chatgpt",
        provider: toml::Table::from_iter([("type".to_string(), toml::Value::from("chatgpt"))]),
        models,
        comment: "Your ChatGPT plan.",
    }
}

#[test]
fn signing_in_adds_the_provider_and_its_models_once() {
    let (text, name, existed, added) =
        super::with_models("", &chatgpt(vec![plan_model("gpt-a"), plan_model("gpt-b")])).unwrap();
    assert_eq!((name.as_str(), existed), ("chatgpt", false));
    assert_eq!(added, ["chatgpt/gpt-a", "chatgpt/gpt-b"]);
    let config: super::Config = toml::from_str(&text).unwrap();
    assert_eq!(config.default_model.as_deref(), Some("chatgpt/gpt-a"));
    assert_eq!(config.providers["chatgpt"].kind, "chatgpt");
    let model = &config.models["chatgpt/gpt-a"];
    assert_eq!(
        (model.max_context_size, model.default_effort.as_deref()),
        (Some(272000), Some("low"))
    );
    assert_eq!(model.support_efforts, ["low", "high"]);
    assert_eq!(model.capabilities, ["image_in", "thinking", "tool_use"]);
    let capabilities = model.resolved_capabilities();
    assert!(capabilities.image_in && capabilities.thinking && capabilities.tool_use);
    assert_eq!(
        config.resolve(None).unwrap().plan,
        Some(super::Plan::ChatGpt)
    );

    let (again, _, existed, none) =
        super::with_models(&text, &chatgpt(vec![plan_model("gpt-a")])).unwrap();
    assert!(
        existed && none.is_empty() && again == text,
        "nothing is added twice"
    );
    let (more, _, _, added) = super::with_models(
        &text,
        &chatgpt(vec![plan_model("gpt-a"), plan_model("gpt-c")]),
    )
    .unwrap();
    assert_eq!(added, ["chatgpt/gpt-c"]);
    assert_eq!(
        more.matches("[providers.chatgpt]").count(),
        1,
        "the provider is reused: {more}"
    );
}

#[test]
fn surface_resolution_rejects_missing_tools_without_blocking_text_only_roles() {
    let source = "[providers.test]\ntype = \"openai\"\napi_key = \"k\"\n\
                  [models.\"test/text\"]\nprovider = \"test\"\nmodel = \"text\"\ncapabilities = { tool_use = false }\n\
                  [models.\"test/legacy\"]\nprovider = \"test\"\nmodel = \"legacy\"\n";
    let config: super::Config = toml::from_str(source).unwrap();
    assert!(!config.model_supports("test/text", super::Surface::Root));
    assert!(!config.model_supports("test/text", super::Surface::Subagent));
    assert!(config.model_supports("test/text", super::Surface::Advisor));
    assert!(config.model_supports("test/text", super::Surface::Utility));
    assert!(
        config
            .resolve_for(Some("test/text"), super::Surface::Root)
            .is_err()
    );
    assert!(
        config
            .resolve_for(Some("test/text"), super::Surface::Advisor)
            .is_ok()
    );
    assert!(config.model_supports("test/legacy", super::Surface::Root));
}

#[test]
fn catalog_sync_replaces_a_multiline_capability_value_whole() {
    let source = "[providers.test]\ntype = \"openai\"\napi_key = \"k\"\n\
                  [models.\"test/m\"]\nprovider = \"test\"\nmodel = \"m\"\n\
                  capabilities = [\n  \"image_in\",\n  \"tool_use\",\n]\n\
                  default_effort = \"high\"\n";
    let updated = super::edit::with_model_field(
        source,
        "test/m",
        "capabilities",
        toml::Value::Array(vec![toml::Value::String("thinking".into())]),
    )
    .unwrap();
    assert!(
        updated.contains("capabilities = [\"thinking\"]"),
        "{updated}"
    );
    assert!(updated.contains("default_effort = \"high\""), "{updated}");
    assert!(!updated.contains("\"tool_use\","), "{updated}");
    let _: Config = toml::from_str(&updated).unwrap();
}

#[test]
fn catalog_metadata_can_disable_a_default_capability() {
    let mut model = plan_model("gpt-plain");
    model.tools = false;
    model.thinking = false;
    let (text, _, _, _) = super::with_models("", &chatgpt(vec![model])).unwrap();
    let config: Config = toml::from_str(&text).unwrap();
    assert!(!config.model_supports("chatgpt/gpt-plain", super::Surface::Root));
    let model = &config.models["chatgpt/gpt-plain"];
    assert!(!model.resolved_capabilities().tool_use);
    assert!(!model.resolved_capabilities().thinking);
}

#[test]
fn catalog_capabilities_are_written_and_user_toml_has_the_last_patch() {
    let mut dynamic = plan_model("gpt-a");
    dynamic.capabilities = super::CapabilityPatch {
        image_in: Some(false),
        fast: Some(super::Support::Supported),
        persistent: Some(super::Support::Unsupported),
        ..super::CapabilityPatch::default()
    };
    let (text, _, _, _) = super::with_models("", &chatgpt(vec![dynamic])).unwrap();
    let config: super::Config = toml::from_str(&text).unwrap();
    let capabilities = config.resolve(None).unwrap().capabilities;
    assert!(!capabilities.image_in);
    assert_eq!(capabilities.fast, super::Support::Supported);
    assert_eq!(capabilities.persistent, super::Support::Unsupported);

    let user: super::Config = toml::from_str(
        "[providers.test]\ntype = \"openai\"\napi_key = \"k\"\n\
         [models.\"test/m\"]\nprovider = \"test\"\nmodel = \"m\"\n\
         capabilities = { image_in = true, fast = \"unknown\", persistent = true }\n",
    )
    .unwrap();
    let capabilities = user
        .resolve(None)
        .unwrap_or_else(|_| user.resolve(Some("test/m")).unwrap())
        .capabilities;
    assert!(capabilities.tool_use && capabilities.image_in && capabilities.thinking);
    assert_eq!(capabilities.fast, super::Support::Unknown);
    assert_eq!(capabilities.persistent, super::Support::Supported);
}

#[test]
fn an_untouched_generated_entry_refreshes_both_capability_layers() {
    let mut original = plan_model("gpt-a");
    original.images = false;
    let (text, _, _, _) = super::with_models("", &chatgpt(vec![original])).unwrap();
    let (synced, _, _, added) =
        super::with_models(&text, &chatgpt(vec![plan_model("gpt-a")])).unwrap();
    assert!(added.is_empty());
    let config: super::Config = toml::from_str(&synced).unwrap();
    let model = &config.models["chatgpt/gpt-a"];
    assert_eq!(model.capabilities, ["image_in", "thinking", "tool_use"]);
    assert!(config.resolve(None).unwrap().capabilities.image_in);
}

#[test]
fn a_generated_entry_with_feature_metadata_still_refreshes_user_capabilities() {
    let mut original = plan_model("gpt-a");
    original.capabilities = super::CapabilityPatch {
        fast: Some(super::Support::Supported),
        persistent: Some(super::Support::Unsupported),
        ..super::CapabilityPatch::default()
    };
    let (text, _, _, _) = super::with_models("", &chatgpt(vec![original])).unwrap();
    let config: super::Config = toml::from_str(&text).unwrap();
    let model = &config.models["chatgpt/gpt-a"];
    assert_eq!(model.capabilities, ["image_in", "thinking", "tool_use"]);
    assert_eq!(
        model.catalog_capabilities,
        [
            "image_in",
            "thinking",
            "tool_use",
            "fast_supported",
            "persistent_unsupported"
        ]
    );

    let mut dropped = plan_model("gpt-a");
    dropped.tools = false;
    dropped.capabilities = super::CapabilityPatch {
        fast: Some(super::Support::Supported),
        ..super::CapabilityPatch::default()
    };
    let (synced, _, _, added) = super::with_models(&text, &chatgpt(vec![dropped])).unwrap();
    assert!(added.is_empty());
    let config: super::Config = toml::from_str(&synced).unwrap();
    let model = &config.models["chatgpt/gpt-a"];
    assert_eq!(
        model.capabilities,
        ["image_in", "thinking", "tool_use_unsupported"],
        "the user layer follows the catalog when it drops tool use"
    );
    assert!(!config.model_supports("chatgpt/gpt-a", super::Surface::Root));
}

#[test]
fn feature_metadata_still_keeps_a_hand_edited_user_capability_value() {
    let mut original = plan_model("gpt-a");
    original.capabilities = super::CapabilityPatch {
        fast: Some(super::Support::Supported),
        persistent: Some(super::Support::Unsupported),
        ..super::CapabilityPatch::default()
    };
    let (text, _, _, _) = super::with_models("", &chatgpt(vec![original])).unwrap();
    let edited = text.replace(
        "capabilities = [\"image_in\", \"thinking\", \"tool_use\"]",
        "capabilities = [\"image_in\", \"thinking\", \"tool_use\", \"audio_in\"]",
    );
    assert_ne!(edited, text);

    let mut dropped = plan_model("gpt-a");
    dropped.tools = false;
    dropped.capabilities = super::CapabilityPatch {
        fast: Some(super::Support::Supported),
        ..super::CapabilityPatch::default()
    };
    let (synced, _, _, _) = super::with_models(&edited, &chatgpt(vec![dropped])).unwrap();
    let config: super::Config = toml::from_str(&synced).unwrap();
    assert_eq!(
        config.models["chatgpt/gpt-a"].capabilities,
        ["image_in", "thinking", "tool_use", "audio_in"],
        "a hand-edited value is kept"
    );
}

#[test]
fn catalog_refreshes_without_overwriting_user_capabilities_or_other_edits() {
    let mut original = plan_model("gpt-a");
    original.capabilities = super::CapabilityPatch {
        image_in: Some(false),
        ..super::CapabilityPatch::default()
    };
    let (text, _, _, _) = super::with_models("", &chatgpt(vec![original])).unwrap();
    let edited = text
        .replace(
            "model = \"gpt-a\"\n",
            "model = \"gpt-a\" # hand edit\n# keep this comment\n",
        )
        .replace(
            "capabilities = [\"thinking\", \"tool_use\"]",
            "capabilities = { thinking = false }",
        )
        .replace("max_context_size = 272000", "max_context_size = 123");
    assert_ne!(edited, text);

    let mut refreshed = plan_model("gpt-a");
    refreshed.capabilities = super::CapabilityPatch {
        image_in: Some(true),
        fast: Some(super::Support::Supported),
        ..super::CapabilityPatch::default()
    };
    let (synced, _, _, added) = super::with_models(&edited, &chatgpt(vec![refreshed])).unwrap();
    assert!(added.is_empty());
    assert!(synced.contains("model = \"gpt-a\" # hand edit"));
    assert!(synced.contains("# keep this comment"));
    assert!(synced.contains("capabilities = { thinking = false }"));
    assert_eq!(synced.matches("catalog_capabilities =").count(), 1);

    let config: super::Config = toml::from_str(&synced).unwrap();
    let model = config.resolve(Some("chatgpt/gpt-a")).unwrap();
    assert_eq!(model.context_window, Some(123));
    assert!(model.capabilities.image_in);
    assert!(!model.capabilities.thinking);
    assert_eq!(model.capabilities.fast, super::Support::Supported);
}

#[test]
fn a_new_provider_default_skips_text_only_models() {
    let mut text = plan_model("gpt-text");
    text.tools = false;
    let (text, _, _, _) =
        super::with_models("", &chatgpt(vec![text, plan_model("gpt-tools")])).unwrap();
    let config: super::Config = toml::from_str(&text).unwrap();
    assert_eq!(config.default_model.as_deref(), Some("chatgpt/gpt-tools"));
}

#[test]
fn added_models_go_after_the_users_config_and_keep_it() {
    let mine = "# mine\ndefault_model = \"openai/gpt-5.5\"\n\n[providers.chatgpt]\ntype = \"openai\"\napi_key = \"k\"";
    let (text, name, _, added) =
        super::with_models(mine, &chatgpt(vec![plan_model("gpt-a")])).unwrap();
    assert!(text.starts_with(mine), "{text}");
    assert_eq!(
        (name.as_str(), added.as_slice()),
        ("chatgpt-2", ["chatgpt-2/gpt-a".to_string()].as_slice()),
        "a `chatgpt` provider of another type keeps its name"
    );
    let config: super::Config = toml::from_str(&text).unwrap();
    assert_eq!(config.default_model.as_deref(), Some("openai/gpt-5.5"));
    assert_eq!(config.providers["chatgpt-2"].kind, "chatgpt");
}

#[test]
fn a_model_can_answer_on_its_own_url_and_protocol() {
    let source = "[providers.go]\ntype = \"openai\"\nbase_url = \"https://gateway.example/openai/v1\"\napi_key = \"k\"\nsession_header = \"x-opencode-session\"\n\n\
                  [models.\"go/kimi\"]\nprovider = \"go\"\nmodel = \"kimi\"\n\n\
                      [models.\"go/haiku\"]\nprovider = \"go\"\nmodel = \"haiku\"\nprotocol = \"anthropic\"\nbase_url = \"https://gateway.example/anthropic\"\n";
    let config: super::Config = toml::from_str(source).unwrap();
    let kimi = config.resolve(Some("go/kimi")).unwrap();
    assert_eq!(
        (kimi.protocol, kimi.base_url.as_str()),
        (super::Protocol::OpenAi, "https://gateway.example/openai/v1")
    );
    assert_eq!(kimi.session_header.as_deref(), Some("x-opencode-session"));
    let haiku = config.resolve(Some("go/haiku")).unwrap();
    assert_eq!(
        (
            haiku.protocol,
            haiku.base_url.as_str(),
            haiku.api_key.as_str()
        ),
        (
            super::Protocol::Anthropic,
            "https://gateway.example/anthropic",
            "k"
        )
    );
}

#[test]
fn a_provider_ca_file_reaches_the_model_expanded() {
    let source = "[providers.local]\ntype = \"openai\"\nbase_url = \"https://10.0.0.9:8443/v1\"\napi_key = \"k\"\nca_file = \"~/ca.pem\"\n\n\
                      [models.\"local/m\"]\nprovider = \"local\"\nmodel = \"m\"\n";
    let config: super::Config = toml::from_str(source).unwrap();
    let model = config.resolve(Some("local/m")).unwrap();
    let expected = super::home().join("ca.pem").display().to_string();
    assert_eq!(model.ca_file.as_deref(), Some(expected.as_str()));
}

#[test]
fn signing_out_takes_only_that_providers_key_lines() {
    let root = crate::test_temp::TempDir::new("killi-unkey");
    let path = root.join("config.toml");
    std::fs::write(&path, "# mine\n[providers.go]\ntype = \"openai\"\napi_key = \"secret\"\nbase_url = \"u\"\n\n[providers.other]\ntype = \"openai\"\napi_key = \"keep\"\n").unwrap();
    assert!(super::remove_provider_key(&path, "go").unwrap());
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        !text.contains("secret")
            && text.contains("keep")
            && text.contains("base_url = \"u\"")
            && text.contains("# mine"),
        "{text}"
    );
    assert!(!super::remove_provider_key(&path, "go").unwrap());
}

#[test]
fn debug_redacts_the_key() {
    let source = "[providers.test]\ntype = \"openai\"\nbase_url = \"https://api.openai.com/v1\"\napi_key = \"sk-live-key-material\"\n\n[models.\"test/model\"]\nprovider = \"test\"\nmodel = \"model\"\n";
    let config: super::Config = toml::from_str(source).unwrap();
    let shown = format!("{:?}", config.resolve(Some("test/model")).unwrap());
    assert!(!shown.contains("sk-live-key-material"), "{shown}");
    assert!(shown.contains("test/model"), "{shown}");
    assert!(
        shown.contains(&format!("{} chars", "sk-live-key-material".len())),
        "{shown}"
    );
}

#[test]
fn swarm_mode_starts_on_unless_the_config_says_off() {
    assert!(super::AgentConfig::default().swarm_on());
    let off: super::Config = toml::from_str("[agent]\nswarm = false\n").unwrap();
    assert!(!off.agent.swarm_on());
}

#[test]
fn step_limits_bound_unattended_turns_by_default_and_zero_turns_them_off() {
    let default = super::AgentConfig::default();
    assert_eq!(default.max_steps(), Some(super::DEFAULT_MAX_STEPS));
    assert_eq!(default.max_steps_interactive(), None);
    let set: super::Config =
        toml::from_str("[agent]\nmax_steps = 50\nmax_steps_interactive = 400\n").unwrap();
    assert_eq!(set.agent.max_steps(), Some(50));
    assert_eq!(set.agent.max_steps_interactive(), Some(400));
    let off: super::Config =
        toml::from_str("[agent]\nmax_steps = 0\nmax_steps_interactive = 0\n").unwrap();
    assert_eq!(off.agent.max_steps(), None);
    assert_eq!(off.agent.max_steps_interactive(), None);
    let template: super::Config = toml::from_str(&super::template()).unwrap();
    assert_eq!(template.agent.max_steps(), Some(super::DEFAULT_MAX_STEPS));
}

#[test]
fn the_verbosity_is_read_and_saved_by_name() {
    use crate::verbosity::Verbosity;
    assert_eq!(super::AgentConfig::default().verbosity(), Verbosity::Normal);
    let concise: super::Config =
        toml::from_str("[agent]\nverbosity = \"ultra-concise\"\n").unwrap();
    assert_eq!(concise.agent.verbosity(), Verbosity::UltraConcise);
    let dir = crate::test_temp::TempDir::new("killi-set-verbosity");
    let path = dir.join("config.toml");
    std::fs::write(&path, "[agent]\nswarm = true\n").unwrap();
    super::set_verbosity(&path, Verbosity::UltraConcise).unwrap();
    super::set_verbosity(&path, Verbosity::Normal).unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    assert_eq!(saved, "[agent]\nverbosity = \"normal\"\nswarm = true\n");
}

#[test]
fn an_old_mode_line_still_reads_as_the_verbosity() {
    use crate::mode::Mode;
    use crate::verbosity::Verbosity;
    let old: super::Config = toml::from_str("[agent]\nmode = \"ultra-concise\"\n").unwrap();
    assert_eq!(old.agent.verbosity(), Verbosity::UltraConcise);
    assert_eq!(old.agent.mode(), Mode::Focus);
    let normal: super::Config = toml::from_str("[agent]\nmode = \"normal\"\n").unwrap();
    assert_eq!(normal.agent.verbosity(), Verbosity::Normal);
    assert_eq!(normal.agent.mode(), Mode::Focus);

    let both: super::Config =
        toml::from_str("[agent]\nmode = \"ultra-concise\"\nverbosity = \"normal\"\n").unwrap();
    assert_eq!(both.agent.verbosity(), Verbosity::Normal);
    let orchestrate: super::Config = toml::from_str("[agent]\nmode = \"orchestrate\"\n").unwrap();
    assert_eq!(orchestrate.agent.mode(), Mode::Orchestrate);
    assert_eq!(orchestrate.agent.verbosity(), Verbosity::Normal);
    let wrong = toml::from_str::<super::Config>("[agent]\nmode = \"fast\"\n").unwrap_err();
    assert!(wrong.to_string().contains("focus"), "{wrong}");
}

#[test]
fn saving_moves_an_old_mode_line_to_verbosity() {
    use crate::mode::Mode;
    use crate::verbosity::Verbosity;
    let dir = crate::test_temp::TempDir::new("killi-migrate-mode");
    let path = dir.join("config.toml");

    std::fs::write(&path, "[agent]\nmode = \"ultra-concise\"\nswarm = true\n").unwrap();
    super::set_verbosity(&path, Verbosity::Normal).unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    assert_eq!(saved, "[agent]\nverbosity = \"normal\"\nswarm = true\n");

    std::fs::write(&path, "[agent]\nmode = \"ultra-concise\"\nswarm = true\n").unwrap();
    super::set_mode(&path, Mode::Orchestrate).unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        saved,
        "[agent]\nverbosity = \"ultra-concise\"\nmode = \"orchestrate\"\nswarm = true\n"
    );

    super::set_mode(&path, Mode::Focus).unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        saved,
        "[agent]\nverbosity = \"ultra-concise\"\nswarm = true\n"
    );
    let config: super::Config = toml::from_str(&saved).unwrap();
    assert_eq!(config.agent.verbosity(), Verbosity::UltraConcise);
    assert_eq!(config.agent.mode(), Mode::Focus);

    std::fs::write(&path, "[agent]\nmode = \"normal\"\n").unwrap();
    super::set_mode(&path, Mode::Focus).unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    assert_eq!(saved, "[agent]\nverbosity = \"normal\"\n");
}

#[test]
fn a_missing_key_variable_names_the_variable_and_the_fix() {
    let config: super::Config = toml::from_str(
        "default_model = \"test/model\"\n\n[providers.test]\ntype = \"openai\"\napi_key_env = \"KILLI_TEST_ABSENT_KEY\"\n\n[models.\"test/model\"]\nprovider = \"test\"\nmodel = \"model\"\n",
    )
    .unwrap();
    let error = config.resolve(None).unwrap_err().to_string();
    assert!(error.contains("model `test/model`"), "{error}");
    assert!(error.contains("$KILLI_TEST_ABSENT_KEY"), "{error}");
    assert!(error.contains("[providers.test]"), "{error}");
    assert!(error.contains("~/.killi/config.toml"), "{error}");
    assert!(!error.contains("environment variable not found"), "{error}");
}

#[test]
fn an_empty_key_variable_counts_as_missing() {
    // SAFETY: no other test reads or writes KILLI_TEST_EMPTY_KEY.
    unsafe { std::env::set_var("KILLI_TEST_EMPTY_KEY", "") };
    let config: super::Config = toml::from_str(
        "default_model = \"test/model\"\n\n[providers.test]\ntype = \"openai\"\napi_key_env = \"KILLI_TEST_EMPTY_KEY\"\n\n[models.\"test/model\"]\nprovider = \"test\"\nmodel = \"model\"\n",
    )
    .unwrap();
    let error = config.resolve(None).unwrap_err().to_string();
    assert!(error.contains("$KILLI_TEST_EMPTY_KEY"), "{error}");
}

#[test]
fn a_missing_key_still_resolves_for_an_interactive_start() {
    let config: super::Config = toml::from_str(
        "default_model = \"test/model\"\n\n[providers.test]\ntype = \"openai\"\napi_key_env = \"KILLI_TEST_ABSENT_KEY\"\n\n[models.\"test/model\"]\nprovider = \"test\"\nmodel = \"model\"\n",
    )
    .unwrap();
    assert!(config.resolve(None).is_err(), "the strict resolve refuses");
    let model = config.resolve_without_key(None).unwrap();
    assert_eq!(model.alias, "test/model");
    assert!(model.api_key.is_empty());
}

#[test]
fn models_filter_keeps_only_the_providers_included_models() {
    let config: super::Config = toml::from_str(
        "default_model = \"zai/glm-5.3\"\n\n[providers.zai]\ntype = \"openai\"\napi_key = \"k\"\n\n[providers.other]\ntype = \"openai\"\napi_key = \"k\"\n\n[models.\"zai/glm-5.3\"]\nprovider = \"zai\"\nmodel = \"glm-5.3\"\n\n[models.\"zai/glm-5.3-flash\"]\nprovider = \"zai\"\nmodel = \"glm-5.3-flash\"\n\n[models.\"zai/glm-4.5\"]\nprovider = \"zai\"\nmodel = \"glm-4.5\"\n\n[models.\"other/x\"]\nprovider = \"other\"\nmodel = \"x\"\n\n[models_filter.zai]\ninclude = [\"glm-5.3\", \"glm-5.3-flash\"]\nexclude = [\"*-preview\"]\n",
    )
    .unwrap();
    assert!(config.model_allowed("zai/glm-5.3"));
    assert!(config.model_allowed("zai/glm-5.3-flash"));
    assert!(!config.model_allowed("zai/glm-4.5"));
    assert!(
        config.model_allowed("other/x"),
        "a provider without an entry keeps every model"
    );

    let only_zai: super::Config = toml::from_str(
        "default_model = \"zai/glm-4.5\"\n\n[providers.zai]\ntype = \"openai\"\napi_key = \"k\"\n\n[models.\"zai/glm-4.5\"]\nprovider = \"zai\"\nmodel = \"glm-4.5\"\n\n[models.\"zai/glm-5.3\"]\nprovider = \"zai\"\nmodel = \"glm-5.3\"\n\n[models_filter.zai]\ninclude = [\"glm-5.3*\"]\n",
    )
    .unwrap();
    assert_eq!(
        only_zai.first_keyed(),
        Some("zai/glm-5.3"),
        "the filtered default falls to the first kept model"
    );
}

#[test]
fn first_keyed_skips_models_whose_provider_has_no_key() {
    let config: super::Config = toml::from_str(
        "default_model = \"a/model\"\n\n[providers.a]\ntype = \"openai\"\napi_key_env = \"KILLI_TEST_ABSENT_KEY\"\n\n[providers.b]\ntype = \"openai\"\napi_key = \"sk-b\"\n\n[providers.plan]\ntype = \"chatgpt\"\n\n[models.\"a/model\"]\nprovider = \"a\"\nmodel = \"model\"\n\n[models.\"b/model\"]\nprovider = \"b\"\nmodel = \"model\"\n\n[models.\"plan/gpt\"]\nprovider = \"plan\"\nmodel = \"gpt\"\n",
    )
    .unwrap();
    assert!(config.missing_key(None), "the default model has no key");
    assert_eq!(config.first_keyed(), Some("b/model"));

    let plan: super::Config = toml::from_str(
        "default_model = \"plan/gpt\"\n\n[providers.plan]\ntype = \"chatgpt\"\n\n[models.\"plan/gpt\"]\nprovider = \"plan\"\nmodel = \"gpt\"\n",
    )
    .unwrap();
    assert_eq!(
        plan.first_keyed(),
        None,
        "a ChatGPT plan has no API key to rank by"
    );
}

#[test]
fn missing_key_is_only_for_a_model_whose_provider_has_none() {
    let source = "[providers.test]\ntype = \"openai\"\napi_key_env = \"KILLI_TEST_ABSENT_KEY\"\n\n[providers.inline]\ntype = \"openai\"\napi_key = \"sk-inline\"\n\n[models.\"test/model\"]\nprovider = \"test\"\nmodel = \"model\"\n\n[models.\"inline/model\"]\nprovider = \"inline\"\nmodel = \"model\"\n";
    let config: super::Config =
        toml::from_str(&format!("default_model = \"test/model\"\n{source}")).unwrap();
    assert!(config.missing_key(None), "the default model has no key");
    assert!(
        !config.missing_key(Some("inline/model")),
        "an inline key is a key"
    );
    assert!(
        !config.missing_key(Some("unknown/model")),
        "resolve reports those"
    );

    let blank: super::Config = toml::from_str("default_model = \"test/model\"\n\n[providers.test]\ntype = \"openai\"\napi_key = \"\"\n\n[models.\"test/model\"]\nprovider = \"test\"\nmodel = \"model\"\n").unwrap();
    assert!(blank.missing_key(None), "a blank key is no key");
}

#[test]
fn importing_pi_carries_over_providers_models_and_the_default() {
    let root = crate::test_temp::TempDir::new("killi-import-pi");
    let src = root.join("pi");
    let dst = root.join("killi");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("models.json"), serde_json::json!({"providers": {
        "sph": {"baseUrl": "https://gw.example.com/v1", "api": "openai-completions", "apiKey": "sk-sph", "models": [
            {"id": "glm-5.3", "reasoning": true, "input": ["text", "image"], "contextWindow": 1000000, "maxTokens": 128000}
        ]},
        "minimax": {"apiKey": "sk-mm"},
        "nokey": {"baseUrl": "https://x/v1", "models": [{"id": "m"}]}
    }}).to_string()).unwrap();
    std::fs::write(src.join("models-store.json"), serde_json::json!({"minimax": {"models": [
        {"id": "MiniMax-M3", "api": "anthropic-messages", "baseUrl": "https://api.minimaxi.com/anthropic", "reasoning": true, "contextWindow": 196608, "maxTokens": 32768},
        {"id": "MiniMax-M3-Flash", "baseUrl": "https://api.minimaxi.com/anthropic"}
    ]}}).to_string()).unwrap();
    std::fs::write(src.join("settings.json"), serde_json::json!({"defaultProvider": "minimax", "defaultModel": "MiniMax-M3", "defaultThinkingLevel": "high"}).to_string()).unwrap();
    std::fs::write(
        src.join("mcp.json"),
        serde_json::json!({"mcpServers": {"x": {"command": "echo"}}}).to_string(),
    )
    .unwrap();

    super::import_pi_from(&src, &dst, false).unwrap();
    let text = std::fs::read_to_string(dst.join("config.toml")).unwrap();
    let config: super::Config = toml::from_str(&text).unwrap();
    assert_eq!(config.default_model.as_deref(), Some("minimax/MiniMax-M3"));
    assert_eq!(
        config.models["minimax/MiniMax-M3"]
            .default_effort
            .as_deref(),
        Some("high"),
        "pi's thinking level is the default model's own"
    );
    assert_eq!(
        config.providers.len(),
        2,
        "a provider without a key is skipped"
    );
    assert_eq!(config.providers["sph"].api_key.as_deref(), Some("sk-sph"));
    assert_eq!(
        config.providers["sph"].base_url.as_deref(),
        Some("https://gw.example.com/v1")
    );
    assert_eq!(
        config.providers["minimax"].kind, "anthropic",
        "the catalog model's API names the protocol"
    );
    assert_eq!(
        config.providers["minimax"].base_url.as_deref(),
        Some("https://api.minimaxi.com/anthropic")
    );
    let glm = &config.models["sph/glm-5.3"];
    assert_eq!(
        (glm.max_context_size, glm.max_output_size),
        (Some(1_000_000), Some(128_000))
    );
    assert_eq!(glm.capabilities, ["thinking", "image_in"]);
    assert_eq!(
        config.models["minimax/MiniMax-M3-Flash"].protocol, None,
        "a model that names no API takes its provider's"
    );
    assert_eq!(
        std::fs::read_to_string(dst.join("mcp.json")).unwrap(),
        std::fs::read_to_string(src.join("mcp.json")).unwrap()
    );
    assert!(
        !config.missing_key(None),
        "the imported config starts as it is"
    );
}

#[test]
fn importing_opencode_carries_over_providers_models_and_mcp() {
    let root = crate::test_temp::TempDir::new("killi-import-opencode");
    let src = root.join("opencode");
    let dst = root.join("killi");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("opencode.json"), serde_json::json!({
        "model": "minimax/MiniMax-M3",
        "provider": {
            "sph": {"npm": "@ai-sdk/openai-compatible", "options": {"baseURL": "https://gw.example.com/v1", "apiKey": "sk-sph"}, "models": {
                "glm-5.3": {"name": "GLM 5.3", "reasoning": true, "attachment": true, "limit": {"context": 1000000, "output": 128000}}
            }},
            "volc": {"options": {"baseURL": "https://ark.example.com/v3"}, "models": {"doubao": {}}},
            "oauthonly": {"models": {"m": {}}}
        },
        "mcp": {
            "local": {"type": "local", "command": ["npx", "-y", "pkg"]},
            "remote": {"type": "remote", "url": "https://mcp.example.com"},
            "off": {"type": "local", "command": ["x"], "enabled": false}
        }
    }).to_string()).unwrap();
    std::fs::write(
        src.join("auth.json"),
        serde_json::json!({
            "volc": {"type": "api", "key": "sk-volc"},
            "oauthonly": {"type": "oauth", "refresh": "r"}
        })
        .to_string(),
    )
    .unwrap();

    super::import_opencode_from(
        &src.join("opencode.json"),
        &src.join("auth.json"),
        &dst,
        false,
    )
    .unwrap();
    let config: super::Config =
        toml::from_str(&std::fs::read_to_string(dst.join("config.toml")).unwrap()).unwrap();
    assert_eq!(
        config.default_model.as_deref(),
        Some("sph/glm-5.3"),
        "a default whose provider wasn't imported falls back"
    );
    assert_eq!(config.providers.len(), 2);
    assert_eq!(config.providers["sph"].api_key.as_deref(), Some("sk-sph"));
    assert_eq!(
        config.providers["volc"].api_key.as_deref(),
        Some("sk-volc"),
        "the key comes from auth.json"
    );
    assert_eq!(config.providers["volc"].kind, "openai");
    let glm = &config.models["sph/glm-5.3"];
    assert_eq!(
        (glm.max_context_size, glm.max_output_size),
        (Some(1_000_000), Some(128_000))
    );
    assert_eq!(glm.capabilities, ["thinking", "image_in"]);
    assert_eq!(config.models["volc/doubao"].model, "doubao");

    let mcp: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dst.join("mcp.json")).unwrap()).unwrap();
    assert_eq!(mcp["mcpServers"]["local"]["command"], "npx");
    assert_eq!(
        mcp["mcpServers"]["local"]["args"],
        serde_json::json!(["-y", "pkg"])
    );
    assert_eq!(
        mcp["mcpServers"]["remote"]["url"],
        "https://mcp.example.com"
    );
    assert!(
        mcp["mcpServers"].get("off").is_none(),
        "a disabled server is left out"
    );
}

#[test]
fn yes_means_enter_or_yes_and_end_of_input_means_no() {
    assert!(super::agree(&Some(String::new())), "Enter means yes");
    assert!(super::agree(&Some("y".into())));
    assert!(super::agree(&Some("YES".into())));
    assert!(
        !super::agree(&None),
        "end of input is no, so a closed guide writes nothing"
    );
    assert!(!super::agree(&Some("n".into())));
    assert!(!super::agree(&Some("quit".into())));
}

#[cfg(unix)]
#[test]
fn confirm_on_empty_stdin_is_no() {
    // SAFETY: duplicates a /dev/null descriptor onto stdin and restores it right after.
    unsafe {
        let null = libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY);
        assert!(null >= 0);
        let saved = libc::dup(libc::STDIN_FILENO);
        assert!(saved >= 0);
        assert_eq!(libc::dup2(null, libc::STDIN_FILENO), libc::STDIN_FILENO);
        let answer = super::confirm("Trust and run these?");
        libc::dup2(saved, libc::STDIN_FILENO);
        libc::close(saved);
        libc::close(null);
        assert!(!answer.unwrap());
    }
}

#[test]
fn picker_row_count_wraps_text_past_the_width() {
    assert_eq!(super::rows("12345", 5), 1);
    assert_eq!(super::rows("123456", 5), 2);
    assert_eq!(super::rows("123456789012", 5), 3);
    assert_eq!(super::rows("", 5), 1);

    assert_eq!(super::rows("    123456", 5), 2);
}

#[test]
fn command_names_are_single_safe_words() {
    for name in ["dw", "ddd", "d", "my-cmd_2", "K9"] {
        assert!(super::valid_command_name(name), "{name}");
    }
    for name in [
        "",
        "-dw",
        "d w",
        "dw/killi",
        "dw;rm",
        "dw\n",
        &"d".repeat(33),
    ] {
        assert!(!super::valid_command_name(name), "{name:?}");
    }
}

#[test]
fn command_link_points_at_the_binary_and_never_overwrites() {
    let root = crate::test_temp::TempDir::new("killi-command-guide");
    let exe = root.join("killi");
    std::fs::write(&exe, b"binary").unwrap();
    let exe = std::fs::canonicalize(exe).unwrap();

    let link = super::create_command_link(&exe, "dwtest").unwrap();
    #[cfg(unix)]
    assert_eq!(
        std::fs::read_link(&link).unwrap(),
        std::path::Path::new("killi")
    );
    #[cfg(windows)]
    {
        assert_eq!(link.file_name().unwrap(), "dwtest.cmd");
        let script = std::fs::read_to_string(&link).unwrap();
        assert!(script.starts_with("@echo off\r\n"), "{script:?}");
        assert!(
            script.contains(&format!("\"{}\" %*", exe.display())),
            "{script:?}"
        );
    }
    let again = super::create_command_link(&exe, "dwtest");
    #[cfg(windows)]
    assert!(again.unwrap_err().contains("already exists"));
    #[cfg(unix)]
    assert_eq!(again.unwrap(), link);

    let taken = root.join(if cfg!(windows) { "taken.cmd" } else { "taken" });
    std::fs::write(&taken, b"other").unwrap();
    assert!(
        super::create_command_link(&exe, "taken")
            .unwrap_err()
            .contains("already exists")
    );
    assert_eq!(std::fs::read(&taken).unwrap(), b"other");
}

#[test]
fn edits_keep_neighbours_and_reparse() {
    let root = crate::test_temp::TempDir::new("killi-edit");
    let path = root.join("config.toml");
    let prompt_block = "system = '''\nYou are kil.\n[models.deep]\n[ providers.other ]\napi_key = \"not a table\"\n'''";
    let text = format!(
        "# my config\ndefault_model = \"test/model\"\nproviders.other.type = \"openai\"\nproviders.other.api_key = \"keep\"\n\n\
             [ providers.test ]  # spaces and a comment\ntype = \"openai\"\napi_key_env = \"KILLI_TEST_ABSENT_KEY\"\n\n\
             [models.\"test/model\"]  # my model\nprovider = \"test\"\nmodel = \"model\"\n\n\
             [prompt]\n{prompt_block}\n\n\
         [providers.second]\ntype = \"openai\"\napi_key = \"keep2\"\nbase_url = \"https://second.example\"\n"
    );
    std::fs::write(&path, &text).unwrap();

    let fields = toml::Table::from_iter([("api_key".to_string(), toml::Value::from("sk-pasted"))]);
    let (edited, changed) = super::with_provider_fields(&text, "test", &fields).unwrap();
    assert_eq!(changed, ["api_key"]);
    std::fs::write(&path, &edited).unwrap();
    let config: super::Config = toml::from_str(&edited).unwrap();
    assert_eq!(
        config.providers["test"].api_key.as_deref(),
        Some("sk-pasted")
    );
    assert_eq!(config.providers["test"].api_key_env, None);
    assert_eq!(
        config.providers["other"].api_key.as_deref(),
        Some("keep"),
        "a dotted key is no table header: {edited}"
    );
    assert_eq!(
        config.providers["second"].api_key.as_deref(),
        Some("keep2"),
        "the next provider keeps its key: {edited}"
    );
    assert!(
        edited.contains(
            "[ providers.test ]  # spaces and a comment\ntype = \"openai\"\napi_key = \"sk-pasted\""
        ),
        "the key line takes the environment line's place: {edited}"
    );
    assert!(!edited.contains("api_key_env"), "{edited}");
    assert!(
        edited.contains(&format!("[prompt]\n{prompt_block}")),
        "the prompt block is left as it is: {edited}"
    );
    assert!(
        edited.contains("[models.\"test/model\"]  # my model"),
        "{edited}"
    );

    assert!(super::remove_provider_key(&path, "test").unwrap());
    let edited = std::fs::read_to_string(&path).unwrap();
    let config: super::Config = toml::from_str(&edited).unwrap();
    assert_eq!(
        (
            config.providers["test"].api_key.as_deref(),
            config.providers["test"].api_key_env.as_deref()
        ),
        (None, None)
    );
    assert_eq!(
        config.providers["second"].api_key.as_deref(),
        Some("keep2"),
        "{edited}"
    );
    assert_eq!(
        config.providers["other"].api_key.as_deref(),
        Some("keep"),
        "{edited}"
    );
    assert!(
        edited.contains("[ providers.test ]  # spaces and a comment"),
        "{edited}"
    );
    assert!(
        edited.contains(&format!("[prompt]\n{prompt_block}")),
        "{edited}"
    );
    assert!(
        !super::remove_provider_key(&path, "test").unwrap(),
        "there is no key left to take out"
    );

    super::set_default_model(&path, "test/second").unwrap();
    let edited = std::fs::read_to_string(&path).unwrap();
    let config: super::Config = toml::from_str(&edited).unwrap();
    assert_eq!(config.default_model.as_deref(), Some("test/second"));
    assert_eq!(
        config.providers["second"].api_key.as_deref(),
        Some("keep2"),
        "{edited}"
    );
    assert!(
        edited.contains(&format!("[prompt]\n{prompt_block}")),
        "{edited}"
    );

    super::set_search(&path, "searxng", Some("http://localhost:8080"), None).unwrap();
    let edited = std::fs::read_to_string(&path).unwrap();
    let config: super::Config = toml::from_str(&edited).unwrap();
    assert_eq!(
        (
            config.search.provider.as_deref(),
            config.search.url.as_deref()
        ),
        (Some("searxng"), Some("http://localhost:8080"))
    );
    assert!(
        edited.ends_with("\n[search]\nprovider = \"searxng\"\nurl = \"http://localhost:8080\"\n"),
        "{edited}"
    );
    assert_eq!(
        config.providers["second"].api_key.as_deref(),
        Some("keep2"),
        "{edited}"
    );
    assert!(
        edited.contains(&format!("[prompt]\n{prompt_block}")),
        "{edited}"
    );

    let (added, _, _, aliases) =
        super::with_models(&edited, &chatgpt(vec![plan_model("gpt-a")])).unwrap();
    assert_eq!(aliases, ["chatgpt/gpt-a"]);
    let config: super::Config = toml::from_str(&added).unwrap();
    assert_eq!(config.providers["chatgpt"].kind, "chatgpt");
    assert_eq!(
        config.providers["second"].api_key.as_deref(),
        Some("keep2"),
        "{added}"
    );
    assert!(
        added.contains(&format!("[prompt]\n{prompt_block}")),
        "{added}"
    );
    assert!(
        added.starts_with("# my config\ndefault_model = \"test/second\""),
        "{added}"
    );

    std::fs::write(&path, "default_model = \"test/model\"\nsearch.provider = \"brave\"\n\n[ providers.test ]  # note\ntype = \"openai\"\n").unwrap();
    let error = super::set_search(&path, "tavily", None, Some("tvly-key"));
    assert!(
        error
            .as_ref()
            .unwrap_err()
            .to_string()
            .contains("would break the config"),
        "an appended `[search]` would double the dotted one: {error:?}"
    );
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "default_model = \"test/model\"\nsearch.provider = \"brave\"\n\n[ providers.test ]  # note\ntype = \"openai\"\n",
        "a refused edit writes nothing"
    );
}

#[test]
fn prompt_section_reads_back_as_the_built_in_guidance() {
    let text = format!("{}{}", super::template(), super::prompt_section());
    let config: super::Config = toml::from_str(&text).unwrap();
    assert_eq!(
        config.prompt.system.as_deref(),
        Some(crate::prompt::DEFAULT)
    );
    assert_eq!(config.guidance(), crate::prompt::DEFAULT);
    let blank: super::Config = toml::from_str("[prompt]\nsystem = \"  \"").unwrap();
    assert_eq!(blank.guidance(), crate::prompt::DEFAULT);
}
