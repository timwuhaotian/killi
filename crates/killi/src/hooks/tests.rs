use super::*;

fn config(toml_text: &str) -> HooksConfig {
    #[derive(Deserialize)]
    struct Wrapper {
        hooks: HooksConfig,
    }
    toml::from_str::<Wrapper>(toml_text).unwrap().hooks
}

#[tokio::test(flavor = "current_thread")]
async fn exit_code_two_blocks_with_stderr() {
    let command = if cfg!(windows) {
        r#"findstr /C:"rm -rf" >nul && (echo no rm -rf 1>&2 & exit /b 2) & exit /b 0"#
    } else {
        "grep -q 'rm -rf' && echo 'no rm -rf' >&2 && exit 2; exit 0"
    };
    let hooks = config(&format!(
        "[[hooks.PreToolUse]]\nmatcher = \"bash\"\ncommand = {command:?}\n"
    ));
    let cwd = std::env::temp_dir();
    let blocked = hooks
        .run(
            "PreToolUse",
            Some("bash"),
            &cwd,
            "s",
            tool_payload("bash", &json!({"command": "rm -rf /"}), None),
        )
        .await;
    assert_eq!(blocked.block.as_deref(), Some("no rm -rf"));
    let allowed = hooks
        .run(
            "PreToolUse",
            Some("bash"),
            &cwd,
            "s",
            tool_payload("bash", &json!({"command": "ls"}), None),
        )
        .await;
    assert!(allowed.block.is_none());
    let other = hooks
        .run(
            "PreToolUse",
            Some("read"),
            &cwd,
            "s",
            tool_payload("read", &json!({}), None),
        )
        .await;
    assert!(other.block.is_none());
}

#[tokio::test(flavor = "current_thread")]
async fn a_hook_that_ignores_a_large_input_still_times_out_and_leaves_nothing_running() {
    let marker = std::env::temp_dir().join(format!("killi-hook-orphan-{}", std::process::id()));
    let _ = std::fs::remove_file(&marker);
    let command = if cfg!(windows) {
        let marker = marker.file_name().unwrap().to_string_lossy();
        format!(
            "start \"\" /b cmd /d /c \"ping -n 3 127.0.0.1 >nul & echo touched>{marker}\" >nul 2>&1 & ping -n 31 127.0.0.1 >nul"
        )
    } else {
        format!("(sleep 2; touch {}) & sleep 30", marker.display())
    };
    let hooks = config(&format!(
        "[[hooks.PostToolUse]]\ncommand = {command:?}\ntimeout = 1\n"
    ));
    let big = "x".repeat(300_000);
    let cwd = std::env::temp_dir();
    let started = std::time::Instant::now();
    hooks
        .run(
            "PostToolUse",
            Some("bash"),
            &cwd,
            "s",
            tool_payload("bash", &json!({}), Some(&big)),
        )
        .await;
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the timeout did not apply: {:?}",
        started.elapsed()
    );
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert!(
        !marker.exists(),
        "a process the hook started outlived its timeout"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_hook_that_backgrounds_a_child_returns_when_it_exits() {
    let commands: [&str; 3] = if cfg!(windows) {
        [
            r#"echo {"decision": "block", "reason": "no"} & start "" /b ping -n 4 127.0.0.1 >nul 2>&1"#,
            r#"echo nope 1>&2 & start "" /b ping -n 4 127.0.0.1 >nul 2>&1 & exit /b 2"#,
            r#"start "" /b ping -n 4 127.0.0.1 >nul 2>&1"#,
        ]
    } else {
        [
            r#"echo '{"decision": "block", "reason": "no"}'; sleep 3 &"#,
            "echo nope >&2; sleep 3 & exit 2",
            "sleep 3 &",
        ]
    };
    let hooks = config(&format!(
        "[[hooks.PreToolUse]]\nmatcher = \"bash\"\ncommand = {:?}\n[[hooks.PreToolUse]]\nmatcher = \"edit\"\ncommand = {:?}\n[[hooks.Stop]]\ncommand = {:?}\n",
        commands[0], commands[1], commands[2]
    ));
    let cwd = std::env::temp_dir();
    for (event, tool, block) in [
        ("PreToolUse", Some("bash"), Some("no")),
        ("PreToolUse", Some("edit"), Some("nope")),
        ("Stop", None, None),
    ] {
        let started = std::time::Instant::now();
        let outcome = hooks
            .run(
                event,
                tool,
                &cwd,
                "s",
                tool_payload(tool.unwrap_or(""), &json!({}), None),
            )
            .await;
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{event} {tool:?} waited for its background child: {:?}",
            started.elapsed()
        );
        assert!(outcome.failures.is_empty(), "{event} {tool:?}");
        assert_eq!(outcome.block.as_deref(), block, "{event} {tool:?}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn hook_output_is_capped_and_cut_for_the_model() {
    let tmp = crate::test_temp::TempDir::new("killi-hook-cap");
    let flood = if cfg!(windows) {
        "(for /L %i in (1,1,40000) do @echo x)"
    } else {
        "yes x | head -c 1000000"
    };
    let command = if cfg!(windows) {
        format!("{flood} & {flood} 1>&2")
    } else {
        format!("{flood}; {flood} >&2")
    };
    let (code, out, err) = execute(&command, tmp.path(), "", Duration::from_secs(20))
        .await
        .expect("a chatty hook still finishes");
    assert_eq!(code, 0);
    assert_eq!((out.len(), err.len()), (OUTPUT_CAP, OUTPUT_CAP));
    let hooks = config(&format!(
        "[[hooks.UserPromptSubmit]]\ncommand = \"{flood}\"\n"
    ));
    let prompt = hooks
        .run("UserPromptSubmit", None, tmp.path(), "s", json!({}))
        .await;
    let context = &prompt.context[0];
    assert!(
        context.len() < MODEL_TEXT_BYTES + 100
            && context.contains(&format!("\n[hook output cut at {MODEL_TEXT_BYTES} of ")),
        "{}",
        &context[MODEL_TEXT_BYTES - 10..]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn continue_false_halts_a_stop_and_blocks_anything_else() {
    let stop_command = if cfg!(windows) {
        r#"echo {"continue": false, "stopReason": "all done"}"#
    } else {
        r#"echo '{"continue": false, "stopReason": "all done"}'"#
    };
    let tool_command = if cfg!(windows) {
        r#"echo {"continue": false, "stopReason": "not now"}"#
    } else {
        r#"echo '{"continue": false, "stopReason": "not now"}'"#
    };
    let hooks = config(&format!(
        "[[hooks.Stop]]\ncommand = {stop_command:?}\n[[hooks.PreToolUse]]\ncommand = {tool_command:?}\n"
    ));
    let cwd = std::env::temp_dir();
    let stop = hooks.run("Stop", None, &cwd, "s", json!({})).await;
    assert_eq!(stop.halt.as_deref(), Some("all done"));
    assert_eq!(stop.block, None, "a halt is not a request to keep going");
    let tool = hooks
        .run(
            "PreToolUse",
            Some("bash"),
            &cwd,
            "s",
            tool_payload("bash", &json!({}), None),
        )
        .await;
    assert_eq!(tool.block.as_deref(), Some("not now"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_running_hook_is_tracked_so_kill_all_covers_it() {
    use crate::tools::registered;

    let tmp = crate::test_temp::TempDir::new("killi-hook-track");
    let command = if cfg!(windows) {
        "ping -n 31 127.0.0.1 >nul"
    } else {
        "sleep 30"
    };
    let mut child = spawn_hook(command, tmp.path()).unwrap();
    let pgid = child.id().unwrap();
    {
        let _group = Group::new(child.id());
        assert!(
            registered(pgid),
            "the hook's group is tracked while the hook runs"
        );
    }
    assert!(!registered(pgid), "a finished hook unregisters its group");
    let _ = child.kill().await;
    let _ = child.wait().await;
}

#[test]
fn tool_hooks_are_detected() {
    assert!(!config("[hooks]\n").has_tool_hooks());
    assert!(!config("[[hooks.SessionStart]]\ncommand = ':'\n").has_tool_hooks());
    assert!(config("[[hooks.PreToolUse]]\ncommand = ':'\n").has_tool_hooks());
    assert!(config("[[hooks.PostToolUse]]\ncommand = ':'\n").has_tool_hooks());
}

#[tokio::test(flavor = "current_thread")]
async fn no_hooks_env_runs_nothing() {
    let hooks = config("[[hooks.PreToolUse]]\ncommand = \"echo blocked >&2; exit 2\"\n");
    NO_HOOKS.with(|v| v.set(true));
    assert!(disabled());
    assert!(hooks.is_empty());
    assert!(!hooks.has_tool_hooks());
    let outcome = hooks
        .run(
            "PreToolUse",
            Some("bash"),
            &std::env::temp_dir(),
            "s",
            json!({}),
        )
        .await;
    NO_HOOKS.with(|v| v.set(false));
    assert!(outcome.block.is_none());
    assert!(outcome.context.is_empty());
    assert!(outcome.failures.is_empty());
    assert!(!disabled());
}

#[tokio::test(flavor = "current_thread")]
async fn json_answers_block_or_add_context() {
    let prompt_command = if cfg!(windows) {
        "echo Today is release day."
    } else {
        "echo 'Today is release day.'"
    };
    let stop_command = if cfg!(windows) {
        r#"echo {"decision": "block", "reason": "run the tests first"}"#
    } else {
        r#"echo '{"decision": "block", "reason": "run the tests first"}'"#
    };
    let hooks = config(&format!(
        "[[hooks.UserPromptSubmit]]\ncommand = {prompt_command:?}\n[[hooks.Stop]]\ncommand = {stop_command:?}\n"
    ));
    let cwd = std::env::temp_dir();
    let prompt = hooks
        .run(
            "UserPromptSubmit",
            None,
            &cwd,
            "s",
            json!({"prompt": "ship it"}),
        )
        .await;
    assert_eq!(prompt.context, vec!["Today is release day.".to_string()]);
    let stop = hooks
        .run("Stop", None, &cwd, "s", json!({"stop_hook_active": false}))
        .await;
    assert_eq!(stop.block.as_deref(), Some("run the tests first"));
}

#[tokio::test(flavor = "current_thread")]
async fn claude_shaped_settings_add_their_command_hooks_after_the_toml_ones() {
    let dir = crate::test_temp::TempDir::new("killi-hook-settings");
    let out = dir.join("order");
    let toml_command = if cfg!(windows) {
        format!("echo toml>> \"{}\"", out.display())
    } else {
        format!("echo toml >> {}", out.display())
    };
    let settings_command = if cfg!(windows) {
        format!(
            "findstr /C:\"session_id\" >nul && echo settings>> \"{}\"",
            out.display()
        )
    } else {
        format!(
            "grep -q '\"session_id\":\"s1\"' && echo settings >> {}",
            out.display()
        )
    };
    let mut hooks = config(&format!("[[hooks.Stop]]\ncommand = {toml_command:?}\n"));
    hooks.add_settings(
        &json!({"hooks": {
            "Stop": [{"matcher": "", "hooks": [
                {"type": "command", "command": settings_command, "timeout": 5},
                {"type": "prompt", "prompt": "ignored"},
            ]}],
            "PreToolUse": [{"matcher": "Edit", "hooks": [{"type": "command", "command": "exit 2"}]}],
        }})
        .to_string(),
    );
    let cwd = std::env::temp_dir();
    hooks.run("Stop", None, &cwd, "s1", json!({})).await;
    assert_eq!(
        std::fs::read_to_string(&out).unwrap().replace("\r\n", "\n"),
        "toml\nsettings\n"
    );

    let edit = hooks
        .run(
            "PreToolUse",
            Some("edit"),
            &cwd,
            "s1",
            tool_payload("edit", &json!({}), None),
        )
        .await;
    assert!(edit.block.is_some());
    let bash = hooks
        .run(
            "PreToolUse",
            Some("bash"),
            &cwd,
            "s1",
            tool_payload("bash", &json!({}), None),
        )
        .await;
    assert!(bash.block.is_none());
}

#[test]
fn settings_that_do_not_parse_add_nothing() {
    let mut hooks = HooksConfig::default();
    hooks.add_settings("{not json");
    hooks.add_settings(r#"{"hooks": []}"#);
    hooks
        .add_settings(r#"{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": " "}]}]}}"#);
    assert!(hooks.is_empty());
}
