use super::*;
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

#[test]
fn a_goal_command_interrupts_busy_work_and_runs_after_recovery() {
    let mut app = test_app();
    app.busy = Some(Instant::now());
    app.controls
        .goal
        .borrow_mut()
        .replace(crate::goal::Goal::new("ship"));
    app.editor.insert("/goal pause waiting for review");
    let enter = TermEvent::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(run::interrupt_for_goal(&mut app, &enter));
    assert!(app.editor.text().is_empty());
    match app.next_input.take() {
        Some(Input::Command(name, arg, images)) => {
            assert_eq!(name, "goal");
            assert_eq!(arg, "pause waiting for review");
            assert!(images.is_empty());
        }
        _ => panic!("the goal command runs next"),
    }
    app.editor.insert("/model other");
    assert!(!run::interrupt_for_goal(&mut app, &enter));
    app.editor.clear();
    app.editor.insert("/goal");
    assert!(!run::interrupt_for_goal(&mut app, &enter));
    assert!(app.run_local("goal", ""));
    app.editor.clear();
    app.editor.insert("/goal resume now");
    assert!(!run::interrupt_for_goal(&mut app, &enter));
    app.controls
        .goal
        .borrow_mut()
        .replace(crate::goal::Goal::new("ship"));
    app.editor.clear();
    app.editor.insert("/goal resume");
    assert!(!run::interrupt_for_goal(&mut app, &enter));
}

#[test]
fn a_goal_command_that_changes_nothing_does_not_interrupt_busy_work() {
    fn interrupts(goal: Option<crate::goal::Goal>, arg: &str) -> bool {
        let mut app = test_app();
        app.busy = Some(Instant::now());
        *app.controls.goal.borrow_mut() = goal;
        app.editor.insert(&format!("/goal {arg}"));
        let enter = TermEvent::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        let fired = run::interrupt_for_goal(&mut app, &enter);
        assert_eq!(fired, app.next_input.is_some(), "/goal {arg}");
        fired
    }
    let no_goal = [
        "done",
        "done wrapped up",
        "clear",
        "off",
        "pause",
        "pause later",
        "resume",
        "deadline 1h",
        "deadline off",
    ];
    for arg in no_goal {
        assert!(!interrupts(None, arg), "/goal {arg} with no goal");
    }
    assert!(interrupts(None, "ship v2"));
    assert!(interrupts(None, "edit ship v2"));
    let state = |status, deadline_ms| {
        Some(crate::goal::Goal {
            status,
            deadline_ms,
            ..crate::goal::Goal::new("ship")
        })
    };
    use crate::goal::GoalStatus::{Done, Resting, Working};
    let future = Some(crate::goal::now_ms() + 3_600_000);
    assert!(!interrupts(state(Done, future), "done"));
    assert!(!interrupts(state(Done, future), "pause"));
    assert!(!interrupts(state(Done, future), "deadline 1h"));
    assert!(interrupts(state(Done, future), "clear"));
    assert!(!interrupts(state(Resting, None), "pause"));
    assert!(interrupts(state(Resting, None), "resume"));
    assert!(!interrupts(state(Resting, Some(1)), "resume"));
    assert!(!interrupts(state(Working, None), "resume"));
    assert!(!interrupts(state(Working, None), "deadline off"));
    assert!(interrupts(state(Working, future), "deadline off"));
    assert!(interrupts(state(Working, None), "done"));
}

#[test]
fn a_goal_deadline_error_is_reported_locally() {
    let mut app = test_app();
    goal::goal_expired(&mut app, Ok(true));
    goal::goal_expired(&mut app, Ok(false));
    goal::goal_expired(
        &mut app,
        Err(anyhow::anyhow!("could not write the session log")),
    );
    let rows: Vec<String> = app.pending.iter().map(|row| unstyled(row)).collect();
    assert!(
        rows.iter().any(|row| row.contains("passed its deadline")),
        "{rows:?}"
    );
    assert!(
        rows.iter()
            .any(|row| row.contains("could not write the session log")),
        "{rows:?}"
    );
}

#[test]
fn a_resting_goal_suppresses_background_wakes() {
    let mut app = test_app();
    app.controls
        .background
        .borrow_mut()
        .insert_ended(1, "check", "done");
    app.controls.goal.borrow_mut().replace(crate::goal::Goal {
        status: crate::goal::GoalStatus::Resting,
        ..crate::goal::Goal::new("ship v2")
    });
    assert!(app.take_wake().is_none());
    app.controls.goal.borrow_mut().as_mut().unwrap().status = crate::goal::GoalStatus::Working;
    assert!(matches!(app.take_wake(), Some(Input::Wake)));
}

#[test]
fn the_status_line_names_the_goal_state() {
    let app = test_app();
    app.controls.goal.borrow_mut().replace(crate::goal::Goal {
        status: crate::goal::GoalStatus::Blocked,
        ..crate::goal::Goal::new("ship v2")
    });
    assert!(unstyled(&app.status_line(120)).contains("goal:blocked"));
}

#[test]
fn shell_prompt_shows_when_input_will_run_locally() {
    for width in [80, 60] {
        let mut app = test_app();
        app.width = width;
        app.editor.insert("  !");
        let (rows, _, _) = app.live();
        let shown = rows
            .iter()
            .map(|row| unstyled(row))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(shown.contains("shell · Enter opens a shell"), "{shown}");
        assert!(shown.contains("$   !"), "{shown}");
        app.editor.insert("git status");
        let (rows, _, _) = app.live();
        let shown = rows
            .iter()
            .map(|row| unstyled(row))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(shown.contains("shell · Enter runs locally"), "{shown}");
        assert!(rows.iter().all(|row| text::width(row) <= width));
        app.editor.clear();
        app.editor.insert("!");
        app.busy = Some(Instant::now());
        let (rows, _, _) = app.live();
        let shown = rows
            .iter()
            .map(|row| unstyled(row))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(shown.contains("shell · !cmd runs locally"), "{shown}");
        app.busy = None;
        app.editor.clear();
        app.editor.insert("hello !world");
        let (rows, _, _) = app.live();
        let shown = rows
            .iter()
            .map(|row| unstyled(row))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(!shown.contains("shell ·"), "{shown}");
        assert!(shown.contains("❯ hello !world"), "{shown}");
    }
}

#[test]
fn replayed_items_print_as_they_ran() {
    let mut app = test_app();
    app.replay_items(vec![
        Replayed::Note("earlier prompts are folded".into()),
        Replayed::Prompt("do the thing".into()),
        Replayed::Text("done\n".into()),
    ]);
    let rows: Vec<String> = app.pending.iter().map(|row| unstyled(row)).collect();
    assert!(
        rows.iter().any(|row| row == "earlier prompts are folded"),
        "{rows:?}"
    );
    assert!(
        rows.iter().any(|row| row.contains("do the thing")),
        "{rows:?}"
    );
    assert!(rows.iter().any(|row| row == "done"), "{rows:?}");
}

#[test]
fn ctrl_s_sends_the_typed_text_once_with_its_images() {
    let image = |n: u32| Image {
        label: format!("[Image #{n}]"),
        url: format!("data:image/png;base64,{n}"),
    };
    let mut app = test_app();
    assert!(app.send_now_prompt().is_none());
    app.controls.steer.borrow_mut().push_back((
        "first [Image #1]\n\n<system-reminder>expanded</system-reminder>".into(),
        vec![image(1), image(2)],
    ));
    app.queued.push("first [Image #1]".into());
    app.queued.push("second".into());
    let (text, images) = app.send_now_prompt().unwrap();
    assert_eq!(
        text, "first [Image #1]\n\nsecond",
        "the typed text, not the expansion"
    );
    assert_eq!(
        images,
        vec![image(1)],
        "only the images the text still names"
    );
    assert!(app.send_now_prompt().is_none(), "the queue is drained");
}

#[tokio::test(flavor = "current_thread")]
async fn ctrl_s_during_a_swarm_queues_first_and_interrupts_on_the_second_press() {
    let mut app = test_app();
    app.busy = Some(Instant::now());
    app.swarm = Some(swarm::Swarm::new(
        "call_1".into(),
        "Review".into(),
        vec!["a".into(), "b".into()],
    ));
    app.editor.insert("hello");
    let send = || TermEvent::Key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
    assert!(!app.on_key_busy(send()).await, "the swarm keeps running");
    assert!(!app.send_now && app.swarm_send_armed);
    assert_eq!(app.queued, ["hello".to_string()]);
    assert_eq!(app.controls.steer.borrow().len(), 1);
    assert!(
        app.pending
            .iter()
            .any(|row| unstyled(row).contains("Swarm running")),
        "{:?}",
        app.pending
    );
    assert!(app.on_key_busy(send()).await, "the second press sends now");
    assert!(app.send_now);

    let mut idle = test_app();
    idle.busy = Some(Instant::now());
    idle.editor.insert("hello");
    assert!(
        idle.on_key_busy(send()).await,
        "no swarm: still interrupts at once"
    );
    assert!(idle.send_now);
}

#[test]
fn a_rate_limited_swarm_member_shows_what_it_waits_on() {
    let mut app = test_app();
    app.busy = Some(Instant::now());
    app.width = 80;
    app.swarm = Some(swarm::Swarm::new(
        "call_1".into(),
        "Review".into(),
        vec!["a".into(), "b".into()],
    ));
    app.running.push(Running {
        id: "call_1".into(),
        icon: tool_icon("agent_swarm"),
        summary: "agent_swarm Review".into(),
        label: None,
        started: Instant::now(),
    });
    let slot = Slot {
        swarm: "call_1".into(),
        index: 0,
    };
    app.on_agent(Event::Sub {
        label: "Review #1".into(),
        slot: Some(slot.clone()),
        event: Box::new(Event::Started),
    });
    app.on_agent(Event::Sub {
        label: "Review #1".into(),
        slot: Some(slot),
        event: Box::new(Event::Retry {
            attempt: 2,
            wait: Duration::from_secs(32),
            reason: "HTTP 429 Too Many Requests: slow down".into(),
        }),
    });
    let (rows, _, _) = app.live();
    let shown: Vec<String> = rows.iter().map(|row| unstyled(row)).collect();
    assert!(
        shown
            .iter()
            .any(|row| row.contains("⚠ retry 2 in 32s") && row.contains('a')),
        "{shown:?}"
    );
    assert!(rows.iter().all(|row| text::width(row) <= 80), "{shown:?}");
}

#[test]
fn a_new_or_resumed_session_starts_with_a_clean_slate() {
    let mut app = test_app();
    app.controls
        .steer
        .borrow_mut()
        .push_back(("queued".into(), Vec::new()));
    app.queued.push("queued".into());
    app.send_now = true;
    app.swarm_send_armed = true;
    app.todos.push(Todo {
        content: "old".into(),
        status: "pending".into(),
    });
    app.status.prompt = 10;
    app.status.context = 10;
    app.details.push(("title".into(), "body".into()));
    app.controls
        .peer_notes
        .borrow_mut()
        .push_back("note".into());
    app.peer_tells = 2;
    app.recap_unsaved = Some("old recap".into());
    app.schedules
        .add(
            Duration::from_secs(60),
            "old task".into(),
            tokio::time::Instant::now(),
        )
        .unwrap();
    let root = crate::test_temp::TempDir::new("killi-reset");
    let mut snapshots = Snapshots::new(&root);
    app.reset_conversation(&mut snapshots, &root);
    assert!(app.controls.steer.borrow().is_empty());
    assert!(app.queued.is_empty() && !app.send_now && !app.swarm_send_armed);
    assert!(app.todos.is_empty());
    assert_eq!((app.status.prompt, app.status.context), (0, 0));
    assert!(app.details.is_empty() && app.detail_back == 0);
    assert!(app.controls.peer_notes.borrow().is_empty() && app.peer_tells == 0);
    assert!(app.recap.is_none() && app.recap_unsaved.is_none());
    assert!(app.schedules.next_due().is_none());
    assert!(snapshots.last_taken().is_none());
}

#[test]
fn a_shown_recap_waits_for_the_log_while_a_saved_one_does_not() {
    let mut app = test_app();
    let usage = Usage {
        prompt: 100,
        cached: 90,
        cache_reported: true,
        completion: 5,
        reasoning: 0,
    };
    app.show_recap("fixed it", &usage);
    assert_eq!(app.recap_unsaved.as_deref(), Some("fixed it"));
    app.recap_unsaved = None;
    app.show_saved_recap("kept");
    assert!(
        app.recap_unsaved.is_none(),
        "a resume's recap is already in the log"
    );
    let rows: Vec<String> = app.pending.iter().map(|row| unstyled(row)).collect();
    assert!(rows.iter().any(|row| row.contains("fixed it")), "{rows:?}");
    assert!(rows.iter().any(|row| row.contains("kept")), "{rows:?}");
    assert!(
        rows.iter()
            .any(|row| row.contains("recap") && row.contains("before resume")),
        "{rows:?}"
    );
}

#[test]
fn no_notification_for_a_turn_the_user_ended() {
    let mut app = test_app();
    app.last_end = Some(LastEnd::Interrupted);
    assert!(
        !app.wants_notify(Duration::from_secs(30)),
        "an Esc-ended turn stays quiet"
    );
    app.last_end = Some(LastEnd::Done);
    assert!(app.wants_notify(Duration::from_secs(30)));
    assert!(
        !app.wants_notify(Duration::from_secs(1)),
        "a quick turn stays quiet"
    );
    app.send_now = true;
    assert!(
        !app.wants_notify(Duration::from_secs(30)),
        "a Ctrl+S turn stays quiet"
    );
    app.send_now = false;
    app.last_end = Some(LastEnd::Failed);
    assert!(
        app.wants_notify(Duration::from_secs(1)),
        "a failed turn notifies even when quick"
    );
}

#[test]
fn queued_messages_come_back_with_their_images() {
    let mut app = test_app();
    let image = Image {
        label: "[Image #1]".into(),
        url: "data:image/png;base64,AA".into(),
    };
    restore_steered(
        &mut app.editor,
        vec![
            ("see this [Image #1] please".into(), vec![image]),
            ("second".into(), Vec::new()),
        ],
    );
    let (text, images) = app.editor.take_with_images();
    assert!(
        text.contains("see this") && text.contains("please") && text.contains("second"),
        "{text}"
    );
    assert!(text.contains("\n\n"), "{text}");
    assert_eq!(images.len(), 1);
    assert!(
        text.contains(&images[0].label),
        "the placeholder matches the kept image: {text}"
    );
}

#[test]
fn a_failed_command_shows_its_gist_and_the_hint_its_kind_earns() {
    let mut app = test_app();
    let busy = anyhow::Error::new(ProviderError {
        status: Some(503),
        kind: ErrorKind::Other,
        message: "busy".into(),
        attempts: 1,
        advice: String::new(),
    });
    app.error_from("Compaction failed", &busy);
    let shown = app
        .pending
        .iter()
        .map(|row| unstyled(row))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(shown.contains("Compaction failed: busy"), "{shown}");
    app.pending.clear();
    let overflow = anyhow::Error::new(ProviderError {
        status: None,
        kind: ErrorKind::Overflow,
        message: "too long".into(),
        attempts: 1,
        advice: String::new(),
    });
    app.error_from("Compaction failed", &overflow);
    let shown = app
        .pending
        .iter()
        .map(|row| unstyled(row))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(shown.contains("/compact summarizes it"), "{shown}");
}

#[test]
fn the_model_picker_lists_only_models_whose_provider_has_a_key() {
    let mut app = test_app();
    let config: Config = toml::from_str(
        "default_model = \"a/model\"\n\n[providers.a]\ntype = \"openai\"\napi_key_env = \"KILLI_TEST_ABSENT_KEY\"\n\n[providers.b]\ntype = \"openai\"\napi_key = \"sk-b\"\n\n[models.\"a/model\"]\nprovider = \"a\"\nmodel = \"model\"\n\n[models.\"b/model\"]\nprovider = \"b\"\nmodel = \"model\"\n",
    )
    .unwrap();
    app.refresh_choices(&config);
    let values: Vec<&str> = app
        .model_choices
        .iter()
        .map(|item| item.value.as_str())
        .collect();
    assert_eq!(values, ["b/model"]);
}

#[test]
fn the_model_picker_hides_models_the_filter_excludes() {
    let mut app = test_app();
    let config: Config = toml::from_str(
        "default_model = \"b/keep\"\n\n[providers.b]\ntype = \"openai\"\napi_key = \"k\"\n\n[models.\"b/keep\"]\nprovider = \"b\"\nmodel = \"keep\"\n\n[models.\"b/hide\"]\nprovider = \"b\"\nmodel = \"hide\"\n\n[models_filter.b]\nexclude = [\"b/hide\"]\n",
    )
    .unwrap();
    app.open_model_picker(&config, ModelPick::Session);
    let picker = app.picker.as_ref().expect("a picker");
    let values: Vec<&str> = picker
        .options
        .iter()
        .map(|(name, _, _)| name.as_str())
        .collect();
    assert_eq!(values, ["b/keep"]);
}

#[test]
fn the_effort_list_of_a_model_with_a_display_name_comes_from_its_alias() {
    let mut app = test_app();
    let config: Config = toml::from_str(
        "default_model = \"kimi/k3.1-pro\"\n\n[providers.kimi]\ntype = \"openai\"\napi_key = \"k\"\n\n[models.\"kimi/k3.1-pro\"]\nprovider = \"kimi\"\nmodel = \"k3.1-pro\"\ndisplay_name = \"k3.1-pro\"\nsupport_efforts = [\"low\", \"high\", \"max\"]\n",
    )
    .unwrap();
    app.status.model = "k3.1-pro".into();
    app.status.model_alias = "kimi/k3.1-pro".into();
    app.refresh_choices(&config);
    let values: Vec<&str> = app
        .effort_choices
        .iter()
        .map(|item| item.value.as_str())
        .collect();
    assert_eq!(values, ["off", "low", "high", "max"]);
    app.open_effort_picker(&config);
    let picker = app.picker.as_ref().expect("a picker");
    let values: Vec<&str> = picker
        .options
        .iter()
        .map(|(name, _, _)| name.as_str())
        .collect();
    assert_eq!(values, ["off", "low", "high", "max"]);
}

#[test]
fn the_model_picker_explains_when_the_filter_hides_every_keyed_model() {
    let mut app = test_app();
    let config: Config = toml::from_str(
        "default_model = \"b/hide\"\n\n[providers.b]\ntype = \"openai\"\napi_key = \"k\"\n\n[models.\"b/hide\"]\nprovider = \"b\"\nmodel = \"hide\"\n\n[models_filter.b]\nexclude = [\"b/hide\"]\n",
    )
    .unwrap();
    app.open_model_picker(&config, ModelPick::Session);
    assert!(app.picker.is_none());
    let shown = app
        .pending
        .iter()
        .map(|row| unstyled(row))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(shown.contains("hidden by [models_filter]"), "{shown}");
}

#[test]
fn the_swarm_argument_menu_offers_modes_and_parallel_counts() {
    let mut app = test_app();
    app.entries.push(Entry {
        name: "swarm".into(),
        aliases: Vec::new(),
        description: String::new(),
    });
    app.editor.insert("/swarm ");
    let menu = app.suggestions().expect("swarm arguments");
    let values: Vec<&str> = menu.items.iter().map(|item| item.value.as_str()).collect();
    assert!(values.contains(&"on") && values.contains(&"off"));
    assert!(values.contains(&"resume"), "{values:?}");
    assert!(values.contains(&"parallel 8"), "{values:?}");
}

#[test]
fn the_swarm_menu_marks_the_configured_default() {
    let choices = super::super::picker::swarm_choices();
    let default = crate::config::DEFAULT_SWARM_PARALLEL;
    let marked: Vec<&str> = choices
        .iter()
        .filter(|item| item.description.contains("(default)"))
        .map(|item| item.value.as_str())
        .collect();
    assert_eq!(
        marked,
        [format!("parallel {default}").as_str()],
        "{choices:?}"
    );
}

#[test]
fn the_model_picker_skips_models_whose_provider_has_no_key() {
    let mut app = test_app();
    let config: Config = toml::from_str(
        "default_model = \"a/model\"\n\n[providers.a]\ntype = \"openai\"\napi_key_env = \"KILLI_TEST_ABSENT_KEY\"\n\n[providers.b]\ntype = \"openai\"\napi_key = \"sk-b\"\n\n[models.\"a/model\"]\nprovider = \"a\"\nmodel = \"model\"\n\n[models.\"b/model\"]\nprovider = \"b\"\nmodel = \"model\"\n",
    )
    .unwrap();
    app.open_model_picker(&config, ModelPick::Session);
    let picker = app.picker.as_ref().expect("a picker");
    let values: Vec<&str> = picker
        .options
        .iter()
        .map(|(name, _, _)| name.as_str())
        .collect();
    assert_eq!(values, ["b/model"]);
}

#[test]
fn the_advisor_picker_lists_off_first() {
    let mut app = test_app();
    let config: Config = toml::from_str(
        "default_model = \"b/model\"\n\n[providers.b]\ntype = \"openai\"\napi_key = \"sk-b\"\n\n[models.\"b/model\"]\nprovider = \"b\"\nmodel = \"model\"\n",
    )
    .unwrap();
    app.open_model_picker(&config, ModelPick::Advisor);
    let picker = app.picker.as_ref().expect("a picker");
    assert_eq!(picker.options[0].0, "Off");
    assert_eq!(picker.options[0].1, "no advisor · current");
    assert_eq!(picker.selected, 0);
    assert_eq!(picker.options[1].0, "b/model");

    let config: Config = toml::from_str(
        "default_model = \"b/model\"\nadvisor_model = \"b/model\"\n\n[providers.b]\ntype = \"openai\"\napi_key = \"sk-b\"\n\n[models.\"b/model\"]\nprovider = \"b\"\nmodel = \"model\"\n",
    )
    .unwrap();
    app.open_model_picker(&config, ModelPick::Advisor);
    let picker = app.picker.as_ref().expect("a picker");
    assert_eq!(picker.options[0].0, "Off");
    assert_eq!(picker.options[0].1, "no advisor");
    assert_eq!(picker.selected, 1);
    assert_eq!(picker.options[1].0, "b/model");
}

#[test]
fn the_status_line_keeps_the_context_figure_before_swarm() {
    let mut app = test_app();
    app.controls.swarm.set(true);
    app.status = Status {
        model: "qwen3.7-plus".into(),
        thinking: "high".into(),
        window: Some(200_000),
        context: 38_000,
        prompt: 38_000,
        cached: 30_000,
        completion: 2_000,
        ..Status::default()
    };
    let line = unstyled(&app.status_line(30));
    assert!(line.contains("ctx") && !line.contains("swarm"), "{line}");
}

#[test]
fn the_status_line_shows_the_effort_without_a_word_and_thinking_off_with_one() {
    let mut app = test_app();
    app.status = Status {
        model: "qwen3.7-plus".into(),
        thinking: "high".into(),
        ..Status::default()
    };
    assert!(!unstyled(&app.status_line(80)).contains("effort"));
    app.status.thinking = "off".into();
    let line = unstyled(&app.status_line(80));
    assert!(line.contains("thinking off"), "{line}");
}

#[test]
fn ctrl_l_starts_the_screen_over() {
    let mut app = test_app();
    app.content_rows = 24;
    app.edit_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL));
    assert_eq!(app.content_rows, 0);
}

#[test]
fn page_keys_scroll_only_in_fullscreen() {
    let mut app = test_app();
    let page = KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE);
    assert!(
        !app.page_key(&page),
        "inline mode leaves PageUp to the terminal"
    );
    app.fullscreen = true;
    assert!(app.page_key(&page), "fullscreen scrolls the conversation");
}

#[tokio::test(flavor = "current_thread")]
async fn ctrl_c_arms_an_exit_hint_instead_of_printing_one() {
    let mut app = test_app();
    app.on_key_idle(TermEvent::Key(KeyEvent::new(
        KeyCode::Char('c'),
        KeyModifiers::CONTROL,
    )))
    .await;
    assert!(app.exit_armed.is_some());
    assert!(
        app.pending.is_empty(),
        "the transcript keeps only what was done"
    );
    let (rows, _, _) = app.live();
    assert!(
        rows.iter()
            .any(|row| unstyled(row).contains("Press Ctrl+C again to exit"))
    );
    app.exit_armed = Some(Instant::now() - Duration::from_secs(3));
    let (rows, _, _) = app.live();
    assert!(
        !rows
            .iter()
            .any(|row| unstyled(row).contains("Press Ctrl+C"))
    );
}

#[test]
fn provider_switch_notice_distinguishes_first_configuration() {
    assert_eq!(
        run::provider_switch_notice("", "zai/glm-5.3"),
        "Now on `zai/glm-5.3`; /model picks another."
    );
    assert_eq!(
        run::provider_switch_notice("zai/old", "zai/glm-5.3"),
        "`zai/old` is no longer served; switched to `zai/glm-5.3`."
    );
}

#[test]
fn every_provider_preset_asks_its_key() {
    let mut app = test_app();
    app.open_provider_picker(&crate::config::Config::default());
    let presets: Vec<String> = app
        .picker
        .as_ref()
        .expect("the list is open")
        .options
        .iter()
        .map(|(name, _, _)| name.clone())
        .collect();
    assert_eq!(presets.len(), 14, "{presets:?}");
    for preset in &presets {
        app.provider_pick(preset);
        assert!(
            app.provider
                .as_ref()
                .is_some_and(|flow| &flow.preset == preset),
            "{preset} asks no key"
        );
        app.provider = None;
        app.asking = None;
    }
}

#[test]
fn moving_in_the_theme_picker_previews_it_and_esc_restores_it() {
    let mut app = test_app();
    let before = text::skin_name();
    let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
    app.open_theme_picker();
    assert_eq!(app.theme_before_preview.as_deref(), Some(before));

    let at = app.picker.as_ref().expect("the list is open").selected;
    let next = text::THEMES[(at + 1) % text::THEMES.len()].0;
    app.on_key_picker(key(KeyCode::Down));
    if at + 1 < text::THEMES.len() {
        assert_eq!(text::skin_name(), next, "moving previews, without a pick");
    }
    assert!(app.picker.is_some(), "previewing keeps the list open");
    app.on_key_picker(key(KeyCode::Esc));
    assert!(app.picker.is_none());
    assert_eq!(app.theme_before_preview, None);
    assert_eq!(text::skin_name(), before, "closing without a pick restores");

    app.open_theme_picker();
    app.on_key_picker(key(KeyCode::Down));
    let picked = text::skin_name();
    assert!(
        matches!(app.on_key_picker(key(KeyCode::Enter)), Idle::Input(Input::Theme(name)) if name == picked)
    );
    assert_eq!(
        text::skin_name(),
        picked,
        "the pick keeps the previewed theme"
    );
    assert_eq!(
        app.theme_before_preview.as_deref(),
        Some(before),
        "the pick still knows the theme it previewed from"
    );
    text::set_theme(before);
    app.theme_before_preview = None;
}

#[test]
fn the_theme_picker_shows_a_specimen_of_the_previewed_theme() {
    for (width, height) in [(118, 40), (80, 24), (60, 24)] {
        let mut app = test_app();
        (app.width, app.height) = (width, height);
        let rows = app.theme_specimen_rows(width);
        assert!(
            rows.iter().all(|row| text::width(row) <= width),
            "specimen fits {width}x{height}"
        );
        if width == 118 {
            let success = rows
                .iter()
                .find(|row| unstyled(row) == "▤ read src/main.rs · 12ms")
                .expect("the specimen's success sample uses the read icon");
            assert!(
                success.contains(&format!("{LAGOON}▤{RESET}")),
                "{success:?}"
            );
        }
        let shown = rows
            .iter()
            .map(|row| unstyled(row))
            .collect::<Vec<_>>()
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        for sample in [
            "Theme preview ·",
            "warning",
            "your band",
            "make the failing test pass",
            "read",
            "cargo",
            "previewed",
            "let count = 42",
            "keep this theme?",
            "main",
        ] {
            assert!(
                shown.contains(sample),
                "{width}x{height} lacks {sample:?}: {shown}"
            );
        }
    }
    let mut app = test_app();
    app.height = 40;
    app.open_theme_picker();
    let shown = |app: &mut App| {
        app.live()
            .0
            .iter()
            .map(|row| unstyled(row))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let open = shown(&mut app);
    assert!(open.contains("Theme preview ·"), "{open}");
    assert!(open.contains("Color theme"), "{open}");
    app.on_key_picker(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(
        !shown(&mut app).contains("Theme preview ·"),
        "closing the list closes the specimen"
    );
}

#[test]
fn a_theme_preview_repaints_the_banner_still_on_screen() {
    use std::cell::Cell;

    let mut app = test_app();
    app.fullscreen = true;
    let seen = Rc::new(Cell::new("before"));
    let cell = seen.clone();
    app.history.banner_starts();
    app.history
        .push(Line::block(move |_| vec![cell.get().to_string()]));
    app.history.banner_ends();
    seen.set("previewed");
    assert_eq!(app.history.rows(), ["before"], "laid out blocks are cached");
    app.repaint_banner();
    assert_eq!(app.history.rows(), ["previewed"]);
}

#[test]
fn the_banner_highlight_runs_once_and_an_expired_one_does_not_restart() {
    let mut app = test_app();
    app.banner_highlight = Some(Instant::now());
    app.tick_banner();
    assert!(app.banner_highlight.is_some());
    app.banner_highlight = Some(Instant::now() - Duration::from_secs(3));
    app.tick_banner();
    assert!(app.banner_highlight.is_none());
    app.tick_banner();
    assert!(app.banner_highlight.is_none());
}

#[tokio::test(flavor = "current_thread")]
async fn a_provider_key_applies_as_it_is_answered() {
    let mut app = test_app();
    app.provider_pick("muse-code");
    let key = |code| TermEvent::Key(KeyEvent::new(code, KeyModifiers::NONE));
    for c in "LLM|1|k".chars() {
        assert!(matches!(
            app.on_key_idle(key(KeyCode::Char(c))).await,
            Idle::Continue
        ));
    }
    assert!(
        matches!(
            app.on_key_idle(key(KeyCode::Enter)).await,
            Idle::Input(Input::Provider(preset, answer)) if preset == "muse-code" && answer == "LLM|1|k"
        ),
        "the key is written now, not with the next message"
    );
    assert!(app.next_input.is_none() && app.asking.is_none());
}

#[test]
fn bare_effort_while_busy_offers_the_levels() {
    let mut app = test_app();
    let item = |value: &str| Item {
        value: value.into(),
        description: String::new(),
    };
    app.effort_choices = vec![item("off"), item("high")];
    assert!(!app.command_while_busy("effort", ""));
    assert_eq!(app.editor.text(), "/effort ");
    assert!(app.command_while_busy("effort", "high"));
    assert_eq!(app.effort_later.as_deref(), Some("high"));
}

#[test]
fn a_plan_waiting_for_approval_reads_as_waiting_on_you() {
    let mut app = test_app();
    app.busy = Some(Instant::now());
    app.running.push(Running {
        id: "1".into(),
        icon: tool_icon("exit_plan_mode"),
        summary: "exit_plan_mode the plan".into(),
        label: None,
        started: Instant::now(),
    });
    let (rows, _, _) = app.live();
    assert!(
        rows.iter()
            .any(|row| unstyled(row).contains("exit_plan_mode")),
        "the call ticks while it runs"
    );
    let (reply, _) = oneshot::channel::<String>();
    app.asking = Some(Asking {
        question: Question {
            text: "Plan?".into(),
            options: vec!["Approve and start".into()],
            plan: true,
            reply,
        },
        selected: 0,
        internal: false,
        secret: false,
    });
    let (rows, _, _) = app.live();
    let shown = rows
        .iter()
        .map(|row| unstyled(row))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        !shown.contains("exit_plan_mode"),
        "approval waits on you, not on a ticking call: {shown}"
    );
    assert!(shown.contains("Approve and start"), "{shown}");
}

#[test]
fn a_long_ask_option_wraps_instead_of_truncating() {
    let mut app = test_app();
    app.width = 60;
    app.height = 24;
    let (reply, _) = oneshot::channel::<String>();
    app.asking = Some(Asking {
            question: Question {
                text: "Which resolution do you want?".into(),
                options: vec![
                    "Move both `subagent_call` and `subworkflow_call` from Logic to AI (smallest diff, 1 file)".into(),
                    "Something else - tell me what you meant.".into(),
                ],
                plan: false,
                reply,
            },
            selected: 0,
            internal: false,
            secret: false,
        });
    let (rows, _, _) = app.live();
    let shown = rows
        .iter()
        .map(|row| unstyled(row))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(rows.iter().all(|row| text::width(row) <= 60), "{shown}");
    assert!(shown.contains("subworkflow_call"), "{shown}");
    assert!(
        !shown.contains('…'),
        "nothing is cut with an ellipsis: {shown}"
    );
}

#[test]
fn left_and_right_walk_answered_questions_and_a_change_rides_the_next_answer() {
    let mut app = test_app();
    app.width = 80;
    let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
    let ask = |text: &str, options: &[&str]| {
        let (reply, answer) = oneshot::channel::<String>();
        (
            Asking {
                question: Question {
                    text: text.into(),
                    options: options.iter().map(|o| o.to_string()).collect(),
                    plan: false,
                    reply,
                },
                selected: 0,
                internal: false,
                secret: false,
            },
            answer,
        )
    };
    let (asking, mut first) = ask("Delete all?", &["all", "biggest", "none"]);
    app.asking = Some(asking);
    app.on_key_asking(key(KeyCode::Down));
    app.on_key_asking(key(KeyCode::Tab));
    assert_eq!(first.try_recv().unwrap(), "biggest");
    let (asking, mut second) = ask("Keep logs?", &["yes", "no"]);
    app.asking = Some(asking);
    let (rows, _, _) = app.live();
    let shown: Vec<String> = rows.iter().map(|row| unstyled(row)).collect();
    assert!(
        shown.iter().any(|row| row.contains("← previous question")),
        "{shown:?}"
    );
    app.on_key_asking(key(KeyCode::Left));
    assert_eq!(app.ask_view, Some(0));
    let (rows, _, _) = app.live();
    let shown: Vec<String> = rows.iter().map(|row| unstyled(row)).collect();
    assert!(
        shown
            .iter()
            .any(|row| row.contains("question 1/2") && row.contains("Delete all?")),
        "{shown:?}"
    );
    assert!(
        shown.iter().any(|row| row.contains("answered: biggest")),
        "{shown:?}"
    );
    app.on_key_asking(key(KeyCode::Up));
    app.on_key_asking(key(KeyCode::Tab));
    assert_eq!(
        app.ask_view, None,
        "confirming a change returns to the waiting question"
    );
    assert_eq!(app.ask_corrections.len(), 1);
    app.on_key_asking(key(KeyCode::Left));
    app.on_key_asking(key(KeyCode::Right));
    assert_eq!(
        app.ask_view, None,
        "→ past the last answered question returns to the waiting one"
    );
    app.on_key_asking(key(KeyCode::Tab));
    let payload = second.try_recv().unwrap();
    assert!(
        payload.contains("Corrected an earlier answer to “Delete all?”: now “all” (was “biggest”)"),
        "{payload}"
    );
    assert!(
        payload.ends_with("\nAnswer to this question: yes"),
        "{payload}"
    );
    assert_eq!(app.ask_past.len(), 2);
    assert!(app.ask_corrections.is_empty());
}

#[test]
fn esc_on_a_plan_with_a_correction_pending_dismisses_it_and_keeps_the_correction() {
    let mut app = test_app();
    app.width = 80;
    let question = |plan| {
        let (reply, answer) = oneshot::channel::<String>();
        let question = Question {
            text: "the plan".into(),
            options: vec!["Approve and start".into(), "Keep planning".into()],
            plan,
            reply,
        };
        (question, answer)
    };
    let correction = "Corrected an earlier answer to “Which db?”: now “sqlite” (was “pg”)";
    let (asked, mut sent) = question(true);
    app.asking = Some(Asking {
        question: asked,
        selected: 0,
        internal: false,
        secret: false,
    });
    app.ask_corrections.push(correction.into());
    app.on_key_asking(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));

    let (reference, mut dismissed) = question(true);
    reference.dismiss(&[correction.to_string()]);
    assert_eq!(sent.try_recv().unwrap(), dismissed.try_recv().unwrap());
    assert!(app.asking.is_none() && app.ask_corrections.is_empty());
    let shown: Vec<String> = app.pending.iter().map(|row| unstyled(row)).collect();
    assert!(
        shown.iter().any(|row| row.contains("now “sqlite”")),
        "{shown:?}"
    );
    assert!(
        shown.iter().any(|row| row.contains("(dismissed)")),
        "{shown:?}"
    );
}

#[test]
fn a_pending_btw_reads_as_the_question_it_is() {
    let mut app = test_app();
    app.busy = Some(Instant::now());
    app.width = 80;
    app.aside = Some(("what now?".into(), Instant::now()));
    let (rows, _, _) = app.live();
    let row = rows
        .iter()
        .find(|row| unstyled(row).contains("btw"))
        .expect("the pending question has a row");
    assert!(
        unstyled(row).starts_with("❯ btw what now?"),
        "{}",
        unstyled(row)
    );
    assert!(
        row.contains("\u{1b}[1mwhat now?"),
        "the question is bold: {row:?}"
    );
}

#[test]
fn the_live_area_merges_the_thought_into_the_action_row() {
    let mut app = test_app();
    app.busy = Some(Instant::now());
    app.thinking = Some((
        Instant::now(),
        "The internal § references are relative.".into(),
    ));
    app.spinner = 30;
    app.width = 80;
    let (rows, _, _) = app.live();
    let shown: Vec<String> = rows.iter().map(|row| unstyled(row)).collect();
    assert!(
        shown
            .iter()
            .any(|row| { row.contains("thinking") && row.contains("The internal § references") }),
        "{shown:?}"
    );
    assert!(
        shown
            .iter()
            .any(|row| row.ends_with("0s · Esc to interrupt")),
        "{shown:?}"
    );
    assert!(
        !shown.iter().any(|row| row.contains('∴')),
        "the old thinking row is gone: {shown:?}"
    );
}

#[test]
fn the_working_island_counts_output_as_it_streams_and_settles_on_usage() {
    let mut app = test_app();
    app.status.completion = 100;
    app.begin_busy();
    assert_eq!(app.turn_out(), "0 out");
    app.on_agent(Event::Text("x".repeat(40)));
    assert_eq!(app.turn_out(), "~10 out", "text streams count as they land");
    app.on_agent(Event::Reasoning("y".repeat(40)));
    assert_eq!(app.turn_out(), "~20 out", "reasoning counts too");
    app.on_agent(Event::ToolDelta(40));
    assert_eq!(app.turn_out(), "~30 out", "tool arguments count too");
    app.on_agent(Event::Usage(Usage {
        prompt: 10,
        cached: 0,
        cache_reported: true,
        completion: 25,
        reasoning: 0,
    }));
    assert_eq!(
        app.turn_out(),
        "25 out",
        "the request's real usage replaces the estimate"
    );
    let (rows, _, _) = app.live();
    let shown: Vec<String> = rows.iter().map(|row| unstyled(row)).collect();
    assert!(
        shown.iter().any(|row| row.contains("· 25 out ·")),
        "{shown:?}"
    );
    app.on_agent(Event::Text("z".repeat(40)));
    app.on_agent(Event::Retry {
        attempt: 1,
        wait: Duration::from_secs(1),
        reason: "boom".into(),
    });
    assert_eq!(
        app.turn_out(),
        "25 out",
        "a discarded partial is not counted twice"
    );
}

#[test]
fn session_tps_averages_settled_and_streaming_output_over_stream_time() {
    let mut app = test_app();
    assert_eq!(app.session_tps(), None, "nothing streamed yet");
    app.session_out = 100;
    app.session_stream = Duration::from_secs(2);
    assert_eq!(app.session_tps(), Some(50));
    app.begin_busy();
    app.on_agent(Event::Text("x".repeat(40)));
    app.stream_started = Some(Instant::now() - Duration::from_secs(2));
    assert_eq!(app.session_tps(), Some(27), "(100 + ~10) / 4s");
    app.on_agent(Event::Usage(Usage {
        prompt: 10,
        cached: 0,
        cache_reported: true,
        completion: 25,
        reasoning: 0,
    }));
    assert_eq!(
        app.session_tps(),
        Some(31),
        "125 out over ~4s, stream settled"
    );
}

#[test]
fn a_successful_tool_line_uses_its_icon_in_lagoon() {
    let mut app = test_app();
    app.tool_line(
        None,
        tool_icon("read"),
        "read src/main.rs",
        false,
        "12 lines",
        Some(Duration::from_millis(1_200)),
    );
    let row = app
        .pending
        .iter()
        .find(|row| !unstyled(row).is_empty())
        .expect("the tool row");
    assert_eq!(unstyled(row), "▤ read src/main.rs · 12 lines · 1.2s");
    assert!(row.contains(&format!("{LAGOON}▤{RESET}")), "{row:?}");
    assert!(row.contains(&format!("{DIM}· 12 lines{RESET}")), "{row:?}");
    assert!(row.contains(&format!("{DIM}· 1.2s{RESET}")), "{row:?}");
}

#[test]
fn a_failed_tool_line_keeps_the_bold_danger_cross_instead_of_its_icon() {
    let mut app = test_app();
    app.tool_line(
        None,
        tool_icon("bash"),
        "bash cargo test",
        true,
        "1 failed",
        Some(Duration::from_secs(2)),
    );
    let row = app
        .pending
        .iter()
        .find(|row| !unstyled(row).is_empty())
        .expect("the tool row");
    assert_eq!(unstyled(row), "✗ $ cargo test 1 failed · 2.0s");
    assert!(
        row.starts_with(&format!("{BOLD}{DANGER}✗{RESET}")),
        "{row:?}"
    );
    assert!(row.contains(&format!("{DANGER}1 failed{RESET}")), "{row:?}");
    assert!(!row.contains(tool_icon("bash")), "{row:?}");
}

#[test]
fn labelled_tool_lines_keep_their_marks_and_fit_at_every_width() {
    for width in [118, 80, 60] {
        for is_error in [false, true] {
            let mut app = test_app();
            app.width = width;
            app.tool_line(
                Some("agent"),
                tool_icon("read"),
                "read src/a/very/long/path/that/needs/clipping/main.rs",
                is_error,
                "12 lines",
                Some(Duration::from_millis(1_200)),
            );
            let row = app
                .pending
                .iter()
                .find(|row| !unstyled(row).is_empty())
                .expect("the tool row");
            let shown = unstyled(row);
            assert!(text::width(row) <= width, "{width}: {shown}");
            assert!(shown.starts_with("  ↳ agent:"), "{width}: {shown}");
            assert!(
                shown.contains(if is_error { "✗" } else { "▤" }),
                "{width}: {shown}"
            );
            if width == 118 {
                assert!(
                    shown.ends_with(if is_error {
                        "12 lines · 1.2s"
                    } else {
                        "· 12 lines · 1.2s"
                    }),
                    "{width}: {shown}"
                );
                assert!(
                    shown.contains("read src/a/very/long/path/that/needs/clipping/main.rs"),
                    "{shown}"
                );
            }
        }
    }
}

#[test]
fn tool_events_use_the_started_tools_icon_for_main_and_subagent_rows() {
    let mut app = test_app();
    app.on_agent(Event::ToolStart {
        id: "r".into(),
        name: "read".into(),
        summary: "read a.rs".into(),
    });
    app.on_agent(Event::ToolEnd {
        id: "r".into(),
        is_error: false,
        brief: "1 line".into(),
        display: None,
        output: "1\tfn main() {}".into(),
    });
    for (id, name, summary) in [("w", "write", "write b.rs"), ("e", "edit", "edit c.rs")] {
        app.on_agent(Event::Sub {
            label: "child".into(),
            slot: None,
            event: Box::new(Event::ToolStart {
                id: id.into(),
                name: name.into(),
                summary: summary.into(),
            }),
        });
        app.on_agent(Event::Sub {
            label: "child".into(),
            slot: None,
            event: Box::new(Event::ToolEnd {
                id: id.into(),
                is_error: false,
                brief: "1 line".into(),
                display: None,
                output: String::new(),
            }),
        });
    }
    let shown: Vec<String> = app
        .pending
        .iter()
        .map(|row| unstyled(row))
        .filter(|row| !row.is_empty())
        .collect();
    assert_eq!(
        shown,
        [
            "▤ read a.rs · 1 line",
            "  ↳ child: ✎ write b.rs · 1 line",
            "  ↳ child: ± edit c.rs · 1 line",
        ]
    );
}

#[test]
fn a_live_running_tool_row_keeps_the_spinner_instead_of_its_completion_icon() {
    let mut app = test_app();
    app.busy = Some(Instant::now());
    app.width = 80;
    app.running.push(Running {
        id: "1".into(),
        icon: tool_icon("read"),
        summary: "read src/main.rs".into(),
        label: None,
        started: Instant::now(),
    });
    for (spinner, frame) in QUARTER.iter().enumerate() {
        app.spinner = spinner;
        let (rows, _, _) = app.live();
        let shown: Vec<String> = rows.iter().map(|row| unstyled(row)).collect();
        let row = shown
            .iter()
            .find(|row| row.contains("src/main.rs"))
            .expect("the running tool has a row");
        assert!(row.starts_with(&format!("{frame} read")), "{row}");
        assert!(!row.contains(tool_icon("read")), "{row}");
        assert!(row.ends_with("· 0s"), "{row}");
        assert!(rows.iter().all(|row| text::width(row) <= 80), "{shown:?}");
    }
    assert!(app.pending.is_empty());
}

#[test]
fn a_running_snapshot_shows_a_whole_renaissance_word_not_snapshot() {
    let mut app = test_app();
    app.busy = Some(Instant::now());
    app.snapshotting.set(true);
    app.spinner = 8;
    app.width = 80;
    let (rows, _, _) = app.live();
    let shown: Vec<String> = rows.iter().map(|row| unstyled(row)).collect();
    assert!(
        shown.iter().any(|row| row.contains("chiaroscuro")),
        "{shown:?}"
    );
    assert!(
        !shown.iter().any(|row| row.contains("snapshot")),
        "{shown:?}"
    );
}

#[test]
fn a_full_live_area_shrinks_tasks_and_queue_before_the_running_call() {
    let mut app = test_app();
    app.height = 16;
    app.busy = Some(Instant::now());
    app.running.push(Running {
        id: "1".into(),
        icon: tool_icon("bash"),
        summary: "bash cargo test".into(),
        label: None,
        started: Instant::now(),
    });
    app.queued = vec!["first".into(), "second".into()];
    app.todos = (0..8)
        .map(|n| Todo {
            content: format!("task {n}"),
            status: "pending".into(),
        })
        .collect();
    let (rows, _, _) = app.live();
    let shown = rows
        .iter()
        .map(|row| unstyled(row))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(rows.len() <= 15, "{shown}");
    assert!(
        shown.contains("cargo test"),
        "the running call stays: {shown}"
    );
    assert!(
        shown.contains("Esc to interrupt"),
        "the spinner row stays: {shown}"
    );
    assert!(
        shown.contains("first"),
        "the queue stays while the task list shrinks: {shown}"
    );
    assert!(
        !shown.contains("task 7"),
        "the task list shrank first: {shown}"
    );
}

#[test]
fn parallel_subagents_with_the_same_call_id_keep_their_own_rows() {
    let mut app = test_app();
    let start = |id: &str| Event::ToolStart {
        id: id.into(),
        name: "bash".into(),
        summary: "bash make".into(),
    };
    let end = |id: &str| Event::ToolEnd {
        id: id.into(),
        is_error: false,
        brief: "done".into(),
        display: None,
        output: "ok".into(),
    };
    app.on_sub("one".into(), None, start("call_1"));
    app.on_sub("two".into(), None, start("call_1"));
    assert_eq!(app.running.len(), 2);
    app.on_sub("two".into(), None, end("call_1"));
    assert_eq!(app.running.len(), 1);
    assert_eq!(app.running[0].label.as_deref(), Some("one"));
}

#[test]
fn model_text_cannot_move_the_cursor() {
    let evil = "a\x1b]0;pwned\x07b\x1b[2Jc\x1b[3;7Hd\x07e\x1bf\r\tg\n**ok**\x1b[0K";
    let mut stream = text::Sanitizer::default();
    let mut partial = stream.push(evil);
    partial.push_str(&stream.finish());
    let mut markdown = Markdown::default();
    let mut history = History::new(80);
    for line in partial.split('\n') {
        markdown
            .line(line)
            .iter()
            .for_each(|row| history.push(Line::Row(row.clone())));
    }
    let shown: Vec<String> = history.rows().to_vec();
    assert!(
        shown.iter().any(|row| unstyled(row) == "abcde   g"),
        "{shown:?}"
    );
    assert!(shown.iter().any(|row| unstyled(row) == "ok"), "{shown:?}");
    for row in &shown {
        let bare = without_own_sgr(row);
        assert!(
            !bare.contains('\x1b') && !bare.chars().any(char::is_control),
            "{row:?}"
        );
    }
}

#[test]
fn a_retry_ends_the_partial_reply_in_its_own_row() {
    let mut app = test_app();
    app.thinking = Some((Instant::now(), "hmm".to_string()));
    app.on_agent(Event::Text("Here is the fi".to_string()));
    assert!(
        app.pending
            .iter()
            .all(|row| unstyled(row) != "Here is the fi"),
        "no newline yet, nothing committed"
    );
    app.on_agent(Event::Retry {
        attempt: 2,
        wait: Duration::from_secs(1),
        reason: "busy".to_string(),
    });
    assert!(
        app.thinking.is_none(),
        "the failed attempt's thinking is dropped"
    );
    app.on_agent(Event::Text("Here is the fix\n".to_string()));
    let rows: Vec<String> = app.pending.iter().map(|row| unstyled(row)).collect();
    let first = rows
        .iter()
        .position(|row| row == "Here is the fi")
        .expect("the partial reply is committed: {rows:?}");
    let second = rows
        .iter()
        .position(|row| row == "Here is the fix")
        .expect("the retried reply follows: {rows:?}");
    assert!(
        first < second && rows[first + 1..second].iter().any(|row| !row.is_empty()),
        "two separate rows: {rows:?}"
    );
    assert!(
        rows.iter().any(|row| row.contains("discarded")),
        "the retry says the partial reply was dropped: {rows:?}"
    );
}

#[test]
fn a_fullscreen_code_row_is_wrapped_to_the_width_it_has() {
    let mut app = test_app();
    app.fullscreen = true;
    app.width = 40;
    app.history.set_width(40);
    let link = "vless://214d975a-288c-47b0-a9af-187844dceaef@suhang.chinagpt.link:443";
    app.on_agent(Event::Text(format!("```\n{link}\n```\n")));
    let rows: Vec<String> = app.history.rows().iter().map(|row| unstyled(row)).collect();
    let code: Vec<&String> = rows
        .iter()
        .filter(|row| row.contains("vless") || row.contains("chinagpt"))
        .collect();
    assert!(code.len() > 1, "the width wraps it: {rows:?}");
    assert!(
        code.iter()
            .all(|row| text::width(row) <= 40 && !row.starts_with(' ')),
        "{rows:?}"
    );
}

#[test]
fn a_code_row_goes_to_the_scrollback_whole_so_a_copy_takes_all_of_it() {
    let mut app = test_app();
    app.width = 60;
    let link = "vless://214d975a-288c-47b0-a9af-187844dceaef@suhang.chinagpt.link:443?\
               encryption=none&security=tls&sni=suhang.chinagpt.link&type=ws&host=suhang.chinagpt.link\
               &path=%2F214d975a-288c-47b0-a9af-187844dceaef#suhang-VPS";
    app.on_agent(Event::Text(format!("```\n{link}\n```\n")));
    let rows: Vec<String> = app.pending.iter().map(|row| unstyled(row)).collect();
    let kept: Vec<&String> = rows.iter().filter(|row| row.contains("vless://")).collect();
    assert_eq!(kept.len(), 1, "one row, for the terminal to wrap: {rows:?}");
    assert_eq!(kept[0], link, "nothing added to it: {rows:?}");
}

#[test]
fn a_notice_ends_the_streamed_line_first() {
    let mut app = test_app();
    app.on_agent(Event::Text("hello".to_string()));
    app.on_agent(Event::Notice("a notice".to_string()));
    app.on_agent(Event::Text("world\n".to_string()));
    let rows: Vec<String> = app.pending.iter().map(|row| unstyled(row)).collect();
    let hello = rows
        .iter()
        .position(|row| row == "hello")
        .expect("the streamed line is committed: {rows:?}");
    let note = rows
        .iter()
        .position(|row| row == "a notice")
        .expect("the notice follows: {rows:?}");
    let world = rows
        .iter()
        .position(|row| row == "world")
        .expect("the continued reply follows: {rows:?}");
    assert!(
        hello < note && note < world && hello + 1 < world,
        "separate blocks, never glued: {rows:?}"
    );
}

#[test]
fn the_branch_is_reread_at_most_every_few_seconds() {
    let mut app = test_app();
    app.status.branch = Some("main*".into());
    app.branch_at = Some(Instant::now());
    app.refresh_branch();
    assert_eq!(
        app.status.branch.as_deref(),
        Some("main*"),
        "a fresh reading is kept"
    );
    app.branch_at = Some(Instant::now() - Duration::from_secs(6));
    app.refresh_branch();
    assert!(
        app.branch_at
            .is_some_and(|at| at.elapsed() < Duration::from_secs(5)),
        "a stale reading runs again"
    );
}

#[test]
fn outside_a_repository_there_is_no_branch() {
    let root = crate::test_temp::TempDir::new("killi-norepo");
    assert_eq!(App::branch_of(&root), None);
}

#[test]
fn the_file_menu_filters_once_per_query() {
    let mut app = test_app();
    app.files = Some(vec!["src/main.rs".into(), "src/tui/mod.rs".into()]);
    app.files_gen = 1;
    app.editor.insert("see @srct");
    let first = app.suggestions().expect("the query matches");
    assert!(app.file_menu_cache.is_some(), "the filter is remembered");
    assert_eq!(
        app.suggestions(),
        Some(first.clone()),
        "the same query reuses it"
    );
    app.files = Some(vec!["docs/other.md".into()]);
    app.files_gen = 2;
    assert_ne!(
        app.suggestions(),
        Some(first),
        "a new listing filters again"
    );
}

#[test]
fn the_streaming_preview_is_styled_once_per_tail() {
    let mut app = test_app();
    app.on_agent(Event::Text("hello *world*".into()));
    let (first, _, _) = app.live();
    let cached = app
        .preview_cache
        .clone()
        .expect("the tail's rows are remembered");
    assert_eq!(cached.0, "hello *world*");
    let (second, _, _) = app.live();
    assert_eq!(first, second);
    assert_eq!(
        app.preview_cache.as_ref().map(|c| &c.3),
        Some(&cached.3),
        "the same tail reuses its rows"
    );
    app.on_agent(Event::Text("!\n".into()));
    let (third, _, _) = app.live();
    assert!(
        app.preview_cache.is_none(),
        "a committed line drops the preview"
    );
    assert_ne!(first, third);
}

#[cfg(target_os = "macos")]
#[tokio::test(flavor = "current_thread")]
async fn skydive_input_and_default_choices_work_in_idle_and_busy_prompts() {
    for (busy, width) in [(false, 80), (true, 60)] {
        let mut app = test_app();
        app.busy = busy.then(Instant::now);
        app.width = width;
        app.entries = commands::command_entries().collect();
        app.editor.insert("/skydive ");
        let rows = app.live().0;
        assert!(rows.iter().all(|row| text::width(row) <= width));
        let shown: Vec<_> = rows.iter().map(|row| unstyled(row)).collect();
        for option in ["default text", "default audio", "en-US", "zh-CN"] {
            assert!(shown.iter().any(|row| row.contains(option)), "{shown:?}");
        }
        app.editor.insert("default ");
        for code in [KeyCode::Down, KeyCode::Tab] {
            let key = TermEvent::Key(KeyEvent::new(code, KeyModifiers::NONE));
            if busy {
                assert!(!app.on_key_busy(key).await);
            } else {
                assert!(matches!(app.on_key_idle(key).await, Idle::Continue));
            }
        }
        assert_eq!(app.editor.text(), "/skydive default audio");
        assert!(app.suggestions().is_none());
        assert!(app.run_local("skydive", "zh-CN"));
        assert!(
            app.skydive.is_none(),
            "a model without images opens nothing"
        );
        assert!(app.pending.iter().any(|row| row.contains("accepts images")));
    }
}

#[test]
fn the_busy_menu_offers_skills_and_skills_queue_their_prompt() {
    let mut app = test_app();
    app.busy = Some(Instant::now());
    app.entries = vec![
        Entry {
            name: "new".into(),
            aliases: Vec::new(),
            description: String::new(),
        },
        Entry {
            name: "btw".into(),
            aliases: Vec::new(),
            description: String::new(),
        },
        Entry {
            name: "demo-skill".into(),
            aliases: Vec::new(),
            description: "does demos".into(),
        },
    ];
    app.editor.insert("/");
    let names = |app: &mut App| {
        let menu = app.suggestions().expect("the menu opens while busy");
        menu.items
            .iter()
            .map(|i| i.value.as_str().to_string())
            .collect::<Vec<_>>()
    };
    let all = names(&mut app);
    assert!(
        all.contains(&"demo-skill".to_string()),
        "skills are offered while busy: {all:?}"
    );
    assert!(
        !all.contains(&"new".to_string()),
        "a command that can't run now isn't: {all:?}"
    );
    assert!(
        all.contains(&"btw".to_string()),
        "a command that runs now still is: {all:?}"
    );
    app.editor.insert("demo");
    assert_eq!(
        names(&mut app),
        vec!["demo-skill".to_string()],
        "typing narrows to the skill"
    );

    let dir = crate::test_temp::TempDir::new("killi-busy-skill");
    for (name, body) in [("demo-skill", "Be brief."), ("other-skill", "Be kind.")] {
        let folder = dir.path().join(format!(".agents/skills/{name}"));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: does things\n---\n{body}"),
        )
        .unwrap();
    }
    app.skills = crate::skills::Skills::discover(dir.path(), &["no-such-dir".to_string()]);
    app.editor.clear();
    app.editor.insert("/demo-skill make one");
    app.send_busy();
    assert_eq!(app.queued, ["/demo-skill make one".to_string()]);
    let steered = app.controls.steer.borrow();
    let (sent, images) = &steered[0];
    assert!(
        sent.contains("Use the demo-skill skill for this.")
            && sent.contains("Be brief.")
            && sent.ends_with("make one"),
        "{sent}"
    );
    assert!(images.is_empty());

    drop(steered);
    app.controls.steer.borrow_mut().clear();
    app.queued.clear();
    for text in [
        "/demo-skill make one\n/other-skill make two",
        "/demo-skill /other-skill both",
    ] {
        app.controls.steer.borrow_mut().clear();
        app.queued.clear();
        app.editor.clear();
        app.editor.insert(text);
        app.send_busy();
        let steered = app.controls.steer.borrow();
        let (sent, _) = steered.back().unwrap();
        assert!(
            sent.contains("Use the demo-skill skill for this.")
                && sent.contains("Use the other-skill skill for this.")
                && sent.contains("Be kind."),
            "from {text}: {sent}"
        );
    }
    assert!(app.editor.is_empty(), "the prompt was taken");
}

#[test]
fn the_suggestion_is_the_empty_prompts_placeholder_and_tab_fills_it() {
    let mut app = test_app();
    app.suggestion = Some("给 README 加上安装步骤".into());
    let (rows, _, _) = app.live();
    let shown = rows
        .iter()
        .map(|row| unstyled(row))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(shown.contains("给 README 加上安装步骤"), "{shown}");
    assert!(shown.contains("Tab or → fills it"), "{shown}");
    app.edit_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    assert_eq!(app.editor.text(), "给 README 加上安装步骤");
    let (rows, _, _) = app.live();
    let shown = rows
        .iter()
        .map(|row| unstyled(row))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!shown.contains("fills it"), "{shown}");
}

#[test]
fn the_right_arrow_fills_the_suggestion_too() {
    let mut app = test_app();
    app.suggestion = Some("run the tests".into());
    app.edit_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    assert_eq!(app.editor.text(), "run the tests");
}

#[test]
fn a_typed_prompt_hides_the_suggestion_and_the_keys_keep_their_meaning() {
    let mut app = test_app();
    app.suggestion = Some("run the tests".into());
    app.editor.insert("already typing");
    let (rows, _, _) = app.live();
    let shown = rows
        .iter()
        .map(|row| unstyled(row))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!shown.contains("run the tests"), "{shown}");
    app.edit_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    assert_eq!(
        app.editor.text(),
        "already typing",
        "the arrow moves the cursor in a prompt that has text"
    );
}

fn shown(app: &mut App) -> String {
    let (rows, _, _) = app.live();
    rows.iter()
        .map(|row| unstyled(row))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_draft_shows_its_continuation_after_the_cursor_and_tab_takes_it() {
    let mut app = test_app();
    app.editor.insert("fix the bu");
    app.suggestion = Some("fix the bug in the parser".into());
    let (rows, row, column) = app.live();
    let at = rows
        .iter()
        .position(|r| unstyled(r).contains("fix the bug in the parser"))
        .expect("the continuation is drawn after the draft");
    assert!(
        rows[at].contains(&format!("{FAINT}g in the parser")),
        "{:?}",
        rows[at]
    );
    assert_eq!(row, at, "the cursor stays on the draft's row");
    assert_eq!(
        column,
        2 + "fix the bu".len(),
        "the cursor stays where the draft ends"
    );
    app.edit_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    assert_eq!(app.editor.text(), "fix the bug in the parser");
    assert!(app.ghost().is_none());
    let mut app = test_app();
    app.editor.insert("fix the bu");
    app.suggestion = Some("fix the bug in the parser".into());
    app.edit_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    assert_eq!(app.editor.text(), "fix the bug in the parser");
}

#[test]
fn typing_along_the_continuation_keeps_it_and_other_typing_asks_after_a_pause() {
    let mut app = test_app();
    app.editor.insert("fix the bu");
    app.suggestion = Some("fix the bug in the parser".into());
    app.edit_key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE));
    app.edited();
    assert_eq!(app.ghost(), Some(" in the parser"));
    assert!(app.complete_at.is_none(), "the suggestion still leads on");
    app.edit_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE));
    app.edited();
    assert!(app.ghost().is_none());
    assert!(!shown(&mut app).contains("in the parser"));
    let due = app.complete_at.expect("a pause asks how the draft goes on");
    assert!(
        due > Instant::now() + crate::tui::suggest::COMPLETE_PAUSE / 2,
        "not before the pause"
    );
}

#[test]
fn taking_the_whole_suggestion_asks_at_once_for_more() {
    let mut app = test_app();
    app.suggestion = Some("run the tests".into());
    app.edit_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    app.edited();
    assert!(app.complete_at.expect("more is asked for") <= Instant::now());
    app.ask_suggestion();
    assert!(
        app.suggesting.is_some(),
        "the draft is sent for a continuation"
    );
}

#[test]
fn the_cursor_away_from_the_end_hides_the_continuation() {
    let mut app = test_app();
    app.editor.insert("fix the bu");
    app.suggestion = Some("fix the bug in the parser".into());
    app.edit_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
    assert!(app.ghost().is_none());
    assert!(!shown(&mut app).contains("in the parser"));
    app.edit_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    assert_eq!(app.editor.text(), "fix the bu", "→ moves the cursor");
    assert_eq!(app.ghost(), Some("g in the parser"), "back at the end");
}

#[test]
fn commands_shell_lines_and_history_are_not_continued() {
    for text in ["/hel", "!git st", "   "] {
        let mut app = test_app();
        app.editor.insert(text);
        app.ask_suggestion();
        assert!(app.suggesting.is_none(), "{text:?} was sent");
    }
    let mut app = test_app();
    app.editor.insert("fix the");
    app.busy = Some(Instant::now());
    app.ask_suggestion();
    assert!(app.suggesting.is_none(), "not while the agent works");
}

#[test]
fn a_new_turn_drops_the_suggestion_of_the_turn_before_it() {
    let mut app = test_app();
    app.suggestion = Some("run the tests".into());
    app.begin_turn("fix it", &[]);
    assert!(app.suggestion.is_none());
    let (rows, _, _) = app.live();
    let shown = rows
        .iter()
        .map(|row| unstyled(row))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!shown.contains("run the tests"), "{shown}");
}

#[test]
fn a_held_prompt_is_printed_before_anything_its_turn_prints() {
    let mut app = test_app();
    app.begin_turn("fix the slug", &[]);
    let shows = |rows: &[String]| rows.iter().any(|r| unstyled(r).contains("fix the slug"));
    assert!(!shows(&app.pending), "held, not printed yet");
    assert!(shows(&app.live().0), "the live area draws it meanwhile");

    app.notice("Compacted.");
    let printed: Vec<String> = app.pending.iter().map(|l| unstyled(l)).collect();
    let prompt = printed.iter().position(|l| l.contains("fix the slug"));
    let notice = printed.iter().position(|l| l.contains("Compacted."));
    assert!(prompt.is_some() && prompt < notice, "{printed:?}");
    assert!(app.held_prompt.is_none());
    assert!(!shows(&app.live().0), "drawn once, in the scrollback");
}

#[test]
fn a_report_waits_for_the_users_next_message_after_they_interrupted() {
    let mut app = test_app();
    app.controls
        .background
        .borrow_mut()
        .insert_ended(1, "review", "found two bugs");
    assert!(
        matches!(app.take_wake(), Some(Input::Wake)),
        "an idle report starts a turn"
    );

    app.wake_held = true;
    assert!(app.take_wake().is_none(), "not right after Esc");
    assert!(!app.background_ticking());
    app.on_background_done(1);
    let printed: Vec<String> = app.pending.iter().map(|l| unstyled(l)).collect();
    assert!(
        printed
            .iter()
            .any(|l| l.contains("you interrupted the last turn")),
        "{printed:?}"
    );
}

fn on_its_way() -> crate::tui::state::PendingSuggestion {
    Box::pin(std::future::pending())
}

#[test]
fn the_empty_prompt_carries_an_island_while_the_next_prompt_is_asked() {
    let mut app = test_app();
    app.suggesting = Some(on_its_way());
    let (rows, at, column) = app.live();
    assert_eq!(column, 2);
    let line = unstyled(&rows[at]);
    assert!(line.starts_with("❯  "), "{line}");
    assert!(line.ends_with(" suggesting… "), "{line}");
    assert_eq!(text::width(&line), column + 18);
    assert!(
        rows[at].contains(&SELECT.to_string()),
        "on the island's ground: {:?}",
        rows[at]
    );
    assert!(!line.contains("ask, / for commands"), "{line}");

    let width = app.width;
    for (narrow, expected) in [(19, "❯  suggesting… "), (14, "❯ ")] {
        app.width = narrow;
        let (rows, row, col) = app.live();
        assert_eq!((row, col), (at, column));
        assert_eq!(unstyled(&rows[row]), expected);
    }
    app.width = width;
    app.suggesting = None;
    app.suggestion = Some("run the tests".into());
    let shown = shown(&mut app);
    assert!(
        shown.contains("run the tests · Tab or → fills it"),
        "{shown}"
    );
    assert!(!shown.contains("suggesting"), "{shown}");
}

#[test]
fn the_usual_placeholder_is_back_once_no_request_is_on_its_way() {
    let mut app = test_app();
    app.suggesting = Some(on_its_way());
    assert!(shown(&mut app).contains("suggesting"));
    app.suggesting = None;
    let shown = shown(&mut app);
    assert!(!shown.contains("suggesting"), "{shown}");
    assert!(shown.contains("ask, / for commands and skills"), "{shown}");
}

#[test]
fn a_paused_draft_carries_the_island_a_cell_after_the_cursor() {
    let mut app = test_app();
    app.editor.insert("fix the bu");
    app.suggesting = Some(on_its_way());
    let (rows, row, column) = app.live();
    let line = unstyled(&rows[row]);
    assert!(line.starts_with("❯ fix the bu  "), "{line}");
    assert!(line.ends_with(" suggesting… "), "{line}");
    assert_eq!(text::width(&line), column + 1 + 18);
    assert_eq!(
        column,
        2 + "fix the bu".len(),
        "the cursor stays where the draft ends"
    );
    let before = rows.len();
    app.suggesting = None;
    let (rows, _, _) = app.live();
    assert_eq!(rows.len(), before, "the island takes no row of its own");
}

#[test]
fn a_draft_with_no_room_left_on_its_row_goes_without_the_island() {
    let mut app = test_app();
    app.width = 60;

    let draft = "x".repeat(45);
    app.editor.insert(&draft);
    app.suggesting = Some(on_its_way());
    let (rows, row, _) = app.live();
    assert_eq!(unstyled(&rows[row]), format!("❯ {draft}"));

    let mut app = test_app();
    app.width = 60;
    app.editor.insert(&"x".repeat(44));
    app.suggesting = Some(on_its_way());
    let (rows, row, _) = app.live();
    assert!(
        unstyled(&rows[row]).ends_with(" suggesting… "),
        "{:?}",
        rows[row]
    );
    assert_eq!(text::width(&rows[row]), 60);
}

#[test]
fn the_island_waits_for_the_ask_and_hides_where_no_suggestion_would_show() {
    let mut app = test_app();
    app.editor.insert("fix the bu");
    app.edited();
    assert!(
        app.complete_at.is_some() && !app.completing(),
        "not during the pause"
    );
    app.suggesting = Some(on_its_way());
    assert!(app.completing());
    app.edit_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
    assert!(!app.completing(), "the cursor left the end");
    assert!(!shown(&mut app).contains("suggesting"));
    app.edit_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    assert!(app.completing(), "back at the end");
    app.busy = Some(Instant::now());
    assert!(!app.completing(), "not while the agent works");
    app.busy = None;
    app.suggestion = Some("fix the bug".into());
    assert!(!app.completing(), "a continuation already shows");
}

#[test]
fn the_custom_flow_collects_its_answers_and_the_tick_picker_saves_them() {
    let key = |code: KeyCode| KeyEvent::new(code, KeyModifiers::NONE);
    let mut app = test_app();
    app.provider_pick("custom");

    app.on_key_asking(key(KeyCode::Enter));
    assert!(
        app.provider
            .as_ref()
            .is_some_and(|flow| flow.protocol.as_deref() == Some("openai"))
    );

    app.editor.insert("api.example.com");
    app.on_key_asking(key(KeyCode::Enter));
    assert!(
        app.provider
            .as_ref()
            .is_some_and(|flow| flow.endpoint.is_none())
    );
    assert!(
        app.pending
            .iter()
            .any(|line| unstyled(line).contains("The endpoint is its URL"))
    );
    app.editor.clear();
    app.editor.insert("https://api.example.com/v1");
    app.on_key_asking(key(KeyCode::Enter));
    assert_eq!(
        app.provider
            .as_ref()
            .and_then(|flow| flow.endpoint.as_deref()),
        Some("https://api.example.com/v1")
    );

    assert_eq!(app.editor.text(), "example");
    app.on_key_asking(key(KeyCode::Enter));
    assert_eq!(
        app.provider.as_ref().and_then(|flow| flow.name.as_deref()),
        Some("example")
    );
    app.editor.insert("sk");
    app.on_key_asking(key(KeyCode::Enter));
    assert!(matches!(app.next_input, Some(Input::CustomFetch(..))));

    app.custom = Some(CustomFlow {
        name: "example".into(),
        protocol: "openai".into(),
        endpoint: "https://api.example.com/v1".into(),
        key: "sk".into(),
    });
    let mut picker = Picker::new(
        "Models to add".into(),
        vec![
            ("gpt-4o".into(), String::new(), PickerChoice::Stay),
            ("gpt-4o-mini".into(), String::new(), PickerChoice::Stay),
        ],
        0,
    );
    picker.multi = true;
    app.picker = Some(picker);
    assert!(matches!(
        app.on_key_picker(key(KeyCode::Enter)),
        Idle::Continue
    ));
    app.on_key_picker(key(KeyCode::Char(' ')));
    app.on_key_picker(key(KeyCode::Down));
    app.on_key_picker(key(KeyCode::Char(' ')));
    match app.on_key_picker(key(KeyCode::Enter)) {
        Idle::Input(Input::CustomProvider(flow, models)) => {
            assert_eq!(
                (
                    flow.name.as_str(),
                    flow.protocol.as_str(),
                    flow.endpoint.as_str(),
                    flow.key.as_str()
                ),
                ("example", "openai", "https://api.example.com/v1", "sk")
            );
            assert_eq!(models, ["gpt-4o", "gpt-4o-mini"]);
        }
        _ => panic!("the ticked models save"),
    }

    app.custom = Some(CustomFlow {
        name: "example".into(),
        protocol: "openai".into(),
        endpoint: "https://api.example.com/v1".into(),
        key: "sk".into(),
    });
    let mut picker = Picker::new(
        "Models to add".into(),
        vec![("gpt-4o".into(), String::new(), PickerChoice::Stay)],
        0,
    );
    picker.multi = true;
    app.picker = Some(picker);
    app.on_key_picker(key(KeyCode::Esc));
    assert!(app.custom.is_none() && app.picker.is_none());
    assert!(
        app.pending
            .iter()
            .any(|line| unstyled(line).contains("/provider custom cancelled"))
    );
}

#[test]
fn text_typed_during_a_command_returns_to_the_prompt() {
    let mut app = test_app();

    app.controls
        .steer
        .borrow_mut()
        .push_back(("why X? (expanded)".into(), Vec::new()));
    app.queued.push("why X?".into());
    app.editor.insert("draft");
    app.restore_queued(&Ended::Done(Ok((String::new(), Stop::Completed))));
    assert_eq!(app.editor.text(), "why X?\n\ndraft");
    assert!(app.controls.steer.borrow().is_empty() && app.queued.is_empty());
    assert!(
        app.pending
            .iter()
            .any(|line| unstyled(line).contains("back in the prompt"))
    );

    let mut app = test_app();
    app.restore_queued(&Ended::Done(Ok((String::new(), Stop::Completed))));
    assert!(app.pending.is_empty(), "{:?}", app.pending);
}

#[test]
fn esc_during_a_command_drops_what_was_typed_and_says_so() {
    let mut app = test_app();
    app.controls
        .steer
        .borrow_mut()
        .push_back(("next".into(), Vec::new()));
    app.queued.push("next".into());
    app.restore_queued(&Ended::Interrupted);
    assert!(app.editor.is_empty());
    assert!(app.controls.steer.borrow().is_empty() && app.queued.is_empty());
    assert!(
        app.pending
            .iter()
            .any(|line| unstyled(line).trim() == "Cancelled.")
    );

    let mut app = test_app();
    app.controls
        .steer
        .borrow_mut()
        .push_back(("now".into(), Vec::new()));
    app.queued.push("now".into());
    app.send_now = true;
    app.restore_queued(&Ended::Interrupted);
    assert_eq!(app.queued, ["now"]);
    assert_eq!(app.controls.steer.borrow().len(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn esc_gives_up_on_an_undo_snapshot_the_turn_outlived() {
    use futures_util::stream;
    let mut app = test_app();
    app.busy = Some(Instant::now());
    let esc = TermEvent::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    let mut keys = stream::iter(vec![Ok(esc)]).chain(stream::pending());

    let never = std::future::pending();
    let cancel = crate::snapshot::Cancel::default();
    let tree = run::finish_snapshot(&mut app, &mut keys, never, &cancel)
        .await
        .unwrap();
    let why = format!("{:#}", tree.err().expect("no tree"));
    assert!(why.contains("Esc"), "{why}");
    assert!(cancel.is_set(), "the snapshot's git is stopped");
    assert!(app.running.is_empty(), "the wait's row goes with it");
}

#[test]
fn esc_on_a_slow_snapshot_stops_its_git_so_the_exit_and_the_next_snapshot_go_through() {
    use futures_util::stream;
    let root = crate::test_temp::TempDir::new("killi-esc-snap");
    let store = crate::test_temp::TempDir::new("killi-esc-snap-store");
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::write(root.join("a.txt"), "one").unwrap();
    let git_dir = store.join("shadow.git");
    let mut snapshots = Snapshots::in_dir(&root, &git_dir);
    snapshots.take();
    assert_eq!(snapshots.skipped, None);

    let started = store.join("filter-started");
    let mut config = std::fs::read_to_string(git_dir.join("config")).unwrap();
    #[cfg(unix)]
    let filter = format!("touch '{}'; sleep 30", started.display());
    #[cfg(windows)]
    let filter = format!(
        "echo started > '{}' && ping -n 31 127.0.0.1",
        started.to_string_lossy().replace('\\', "/")
    );
    config.push_str(&format!("[filter \"slow\"]\n\tclean = \"{filter}\"\n"));
    std::fs::write(git_dir.join("config"), config).unwrap();
    std::fs::write(root.join(".gitattributes"), "*.new filter=slow\n").unwrap();
    std::fs::write(root.join("b.new"), "new").unwrap();

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let tree = runtime.block_on(async {
        let work = snapshots.start_take().expect("enabled");
        let cancel = work.canceler();
        let snap = tokio::task::spawn_blocking(move || work.run());
        let waited = Instant::now() + Duration::from_secs(10);
        while !started.exists() && Instant::now() < waited {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(started.exists(), "git is in the clean filter");
        let mut app = test_app();
        app.busy = Some(Instant::now());
        let esc = TermEvent::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        let mut keys = stream::iter(vec![Ok(esc)]).chain(stream::pending());
        run::finish_snapshot(&mut app, &mut keys, snap, &cancel)
            .await
            .unwrap()
    });
    snapshots.commit_take(tree);
    let quitting = Instant::now();

    drop(runtime);
    assert!(
        quitting.elapsed() < Duration::from_secs(5),
        "the skipped snapshot's git doesn't hold up the exit"
    );
    let lock = git_dir.join(format!("index-{}.lock", std::process::id()));
    assert!(
        !lock.exists(),
        "the stopped git's lock on the index is gone"
    );
    std::fs::remove_file(root.join(".gitattributes")).unwrap();
    snapshots.take();
    assert_eq!(snapshots.skipped, None, "the next snapshot goes through");
    assert_eq!(snapshots.taken(), 3);
}

#[tokio::test(flavor = "current_thread")]
async fn a_snapshot_the_turn_outlived_is_waited_for() {
    use futures_util::stream;
    let mut app = test_app();
    app.busy = Some(Instant::now());
    let mut keys = stream::pending();
    let (done, finished) = oneshot::channel::<()>();
    let snap = async {
        let _ = finished.await;
        Ok(Err(anyhow::anyhow!("git failed")))
    };
    let tree = {
        let cancel = crate::snapshot::Cancel::default();
        let waiting = run::finish_snapshot(&mut app, &mut keys, snap, &cancel);
        tokio::pin!(waiting);
        tokio::select! {
            _ = &mut waiting => panic!("the snapshot hasn't finished"),
            () = tokio::task::yield_now() => {}
        }
        drop(done);
        waiting.await.unwrap()
    };
    assert!(format!("{:#}", tree.err().unwrap()).contains("git failed"));
    assert!(app.running.is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn the_status_line_follows_a_model_the_agent_moved_to() {
    let agent = crate::agent::tests::unanswered_agent("follow-model", "hi").await;
    let mut app = test_app();
    app.status.model = "primary".into();
    app.status.backup = Some("test".into());
    follow_model(&mut app, &agent, &Config::default());
    assert_eq!(app.status.model, agent.model_display());
    assert_eq!(app.status.backup, None);
}

#[tokio::test(flavor = "current_thread")]
async fn the_undo_snapshot_wait_has_a_row_of_its_own_at_any_width() {
    use futures_util::stream;
    for width in [80, 60] {
        let mut app = test_app();
        app.width = width;
        app.busy = Some(Instant::now());
        app.snapshotting.set(true);
        let mut keys = stream::pending();

        {
            let cancel = crate::snapshot::Cancel::default();
            let waiting =
                run::finish_snapshot(&mut app, &mut keys, std::future::pending(), &cancel);
            tokio::pin!(waiting);
            tokio::select! {
                _ = &mut waiting => panic!("the snapshot never finishes"),
                () = tokio::task::yield_now() => {}
            }
        }
        assert_eq!(app.running.len(), 1);
        let (live, _, _) = app.live();
        let shown: Vec<String> = live.iter().map(|row| unstyled(row)).collect();
        assert!(
            shown
                .iter()
                .any(|row| row.starts_with("◐ Finishing the undo snapshot… Esc skips it")),
            "{shown:?}"
        );
        assert!(
            shown.iter().all(|row| text::width(row) <= width),
            "{shown:?}"
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn esc_gives_up_on_a_slow_undo() {
    use futures_util::stream;
    let mut app = test_app();
    let esc = TermEvent::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    let mut keys = stream::iter(vec![Ok(esc)]).chain(stream::pending());

    let never = std::future::pending();
    let cancel = crate::snapshot::Cancel::default();
    let undone = run::wait_undo(&mut app, &mut keys, never, &cancel)
        .await
        .unwrap();
    assert!(undone.is_none(), "Esc canceled the undo");
    assert!(cancel.is_set(), "the undo's git is stopped");
    assert!(app.running.is_empty(), "the wait's row goes with it");
    assert!(app.busy.is_none(), "the spinner goes with it");
}

#[tokio::test(flavor = "current_thread")]
async fn the_undo_wait_has_a_row_of_its_own_at_any_width() {
    use futures_util::stream;
    for width in [80, 60] {
        let mut app = test_app();
        app.width = width;
        let mut keys = stream::pending();

        {
            let cancel = crate::snapshot::Cancel::default();
            let waiting = run::wait_undo(&mut app, &mut keys, std::future::pending(), &cancel);
            tokio::pin!(waiting);
            tokio::select! {
                _ = &mut waiting => panic!("the undo never finishes"),
                () = tokio::task::yield_now() => {}
            }
        }
        assert_eq!(app.running.len(), 1);
        let (live, _, _) = app.live();
        let shown: Vec<String> = live.iter().map(|row| unstyled(row)).collect();
        assert!(
            shown
                .iter()
                .any(|row| row.starts_with("◐ Putting the tree back… Esc cancels")),
            "{shown:?}"
        );
        assert!(
            shown.iter().all(|row| text::width(row) <= width),
            "{shown:?}"
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn the_prune_wait_has_its_own_spinner_row() {
    use futures_util::stream;
    for width in [80, 60] {
        let mut app = test_app();
        app.width = width;
        let mut keys = stream::pending();
        let cancel = AtomicBool::new(false);

        {
            let waiting = run::wait_prune(&mut app, &mut keys, std::future::pending(), &cancel);
            tokio::pin!(waiting);
            tokio::select! {
                _ = &mut waiting => panic!("the prune never finishes"),
                () = tokio::task::yield_now() => {}
            }
        }
        assert_eq!(app.running.len(), 1);
        let (live, _, _) = app.live();
        let shown: Vec<String> = live.iter().map(|row| unstyled(row)).collect();
        assert!(
            shown.iter().any(|row| row.contains("Pruning sessions…")),
            "{shown:?}"
        );
        assert!(
            shown
                .iter()
                .any(|row| row.contains("Pruning sessions…") && row.contains("Esc cancels")),
            "{shown:?}"
        );
        assert!(
            shown.iter().all(|row| !row.contains("Esc to interrupt")),
            "{shown:?}"
        );
        assert!(
            shown.iter().all(|row| text::width(row) <= width),
            "{shown:?}"
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn the_prune_wait_clears_the_spinner() {
    let mut app = test_app();
    let mut keys = futures_util::stream::pending();
    let cancel = AtomicBool::new(false);
    let task = tokio::task::spawn_blocking(|| {
        Ok::<crate::session::Pruned, anyhow::Error>(crate::session::Pruned {
            sessions: 2,
            bytes: 42,
        })
    });
    let pruned = run::wait_prune(&mut app, &mut keys, task, &cancel)
        .await
        .unwrap();
    assert_eq!(
        pruned,
        crate::session::Pruned {
            sessions: 2,
            bytes: 42,
        }
    );
    assert!(app.busy.is_none());
    assert!(app.running.is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn esc_cancels_prune_and_waits_for_the_blocking_task() {
    use futures_util::stream;
    let mut app = test_app();
    let esc = TermEvent::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    let mut keys = stream::iter(vec![Ok(esc)]).chain(stream::pending());
    let cancel = AtomicBool::new(false);

    {
        let waiting = run::wait_prune(&mut app, &mut keys, std::future::pending(), &cancel);
        tokio::pin!(waiting);
        let early = tokio::time::timeout(Duration::from_millis(50), &mut waiting).await;
        assert!(early.is_err(), "Esc returned before pruning finished");
    }
    assert!(cancel.load(Ordering::Relaxed));
    assert_eq!(app.running[0].summary, PRUNE_CANCEL_LABEL);
}

#[test]
fn a_discarded_attempt_is_marked_and_not_counted_twice() {
    let mut app = test_app();
    app.status.completion = 100;
    app.begin_busy();
    app.on_agent(Event::Reasoning("weighing".into()));
    app.on_agent(Event::Text("The primary's half".into()));
    assert_eq!(app.turn_out(), "~7 out");
    app.on_agent(Event::Discard {
        reason: "the backup model answers instead".into(),
    });
    assert_eq!(
        app.turn_out(),
        "0 out",
        "the backup's reply streams again from nothing"
    );
    assert!(app.thinking.is_none());
    assert!(app.retry.is_none(), "no countdown, unlike a retry");
    let rows: Vec<String> = app.pending.iter().map(|row| unstyled(row)).collect();
    let half = rows
        .iter()
        .position(|row| row == "The primary's half")
        .expect("what streamed stays: {rows:?}");
    let note = rows
        .iter()
        .position(|row| row == "the partial reply was discarded; the backup model answers instead")
        .expect("and is marked: {rows:?}");
    assert!(half < note, "{rows:?}");
}

#[test]
fn a_crash_record_says_where_the_panic_was() {
    let at = std::panic::Location::caller();
    let message = super::super::start::located("boom".into(), Some(at));
    assert_eq!(
        message,
        format!("boom (at {}:{}:{})", at.file(), at.line(), at.column())
    );
    assert_eq!(super::super::start::located("boom".into(), None), "boom");
}

#[test]
fn the_planet_fills_a_fresh_sessions_blank_rows_until_a_prompt_is_sent() {
    for width in [80, 60] {
        let mut app = test_app();
        app.width = width;
        app.content_rows = 2;
        app.idle_mark = Some(Instant::now());
        let (rows, _, _) = app.live();
        assert_eq!(
            rows.len(),
            app.height - 2,
            "the planet only fills the padding"
        );
        assert!(
            rows.iter().all(|row| text::width(row) <= app.width),
            "width {width}: {rows:?}"
        );
        let place = app.mark_rect.expect("planet is visible");
        assert_eq!(
            place.column,
            (app.width - place.columns) / 2,
            "width {width}"
        );
        assert!(place.row + place.rows <= rows.len(), "width {width}");
        assert!(place.column + place.columns <= app.width, "width {width}");
        assert!(
            rows.iter().any(|row| unstyled(row)
                .chars()
                .any(|c| ('\u{2800}'..='\u{28ff}').contains(&c))),
            "width {width}: {rows:?}"
        );
        app.content_rows = 22;
        assert!(
            app.live().0.iter().all(|row| !unstyled(row)
                .chars()
                .any(|c| ('\u{2800}'..='\u{28ff}').contains(&c))),
            "no room, no planet"
        );
        app.content_rows = 2;
        app.commit_prompt("hello");
        let (rows, _, _) = app.live();
        assert!(app.idle_mark.is_none());
        assert!(
            rows.iter().all(|row| !unstyled(row)
                .chars()
                .any(|c| ('\u{2800}'..='\u{28ff}').contains(&c))),
            "{rows:?}"
        );
    }
}

#[test]
fn the_fullscreen_planet_hit_area_follows_the_history_offset() {
    let mut app = test_app();
    app.fullscreen = true;
    app.idle_mark = Some(Instant::now());
    app.live();
    let relative = app.mark_rect.expect("planet is visible");
    app.draw().expect("draw the fresh session");
    let placed = app.mark_rect.expect("planet stays clickable");
    assert_eq!(placed.row, app.view_rows + relative.row);
    assert_eq!(placed.column, relative.column);
    assert_eq!(placed.rows, relative.rows);
    assert_eq!(placed.columns, relative.columns);
}

#[test]
fn a_click_on_the_planet_creates_a_local_flare_and_a_click_elsewhere_does_not() {
    let mut app = test_app();
    app.content_rows = 2;
    app.live();
    assert!(
        app.mark_rect.is_none() && app.mark_click.is_none(),
        "no planet, no flare"
    );

    let press = |app: &mut App, row: usize, column: usize| {
        app.on_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            row: row as u16,
            column: column as u16,
            modifiers: KeyModifiers::NONE,
        });
    };
    let (row, rows, column, columns) = (10, 14, 40, 28);
    app.mark_rect = Some(banner::Place {
        row,
        rows,
        column,
        columns,
    });
    press(&mut app, 2, 3);
    assert!(app.mark_click.is_none(), "outside it");
    for (col, side) in [
        (column, -1.0),
        (column + columns / 2 - 1, -1.0),
        (column + columns / 2, 1.0),
        (column + columns - 1, 1.0),
    ] {
        press(&mut app, row + rows - 1, col);
        let (at, pressed_side) = app.mark_click.expect("local flare");
        assert_eq!(pressed_side, side, "column {col}");
        assert!(at.elapsed() < Duration::from_secs(1));
    }
    app.mark_rect = None;
    press(&mut app, row, column);
    assert!(
        app.mark_click.is_none(),
        "no planet on screen: nothing to light"
    );
}

#[test]
fn image_setup_walks_the_answers_and_keeps_the_waiting_prompt() {
    let mut app = test_app();
    app.image = Some(ImageFlow::new(
        crate::config::ImageConfig::default(),
        Some("a cat".into()),
    ));
    app.image_pick("openai");
    app.editor.clear();
    app.image_answer("gpt-image-1", false);
    app.editor.clear();
    app.image_answer("sk-test", true);
    app.editor.clear();

    app.image_answer("huge", false);
    assert!(app.image.is_some() && app.next_input.is_none());
    app.editor.clear();
    app.image_answer("1024x1024", false);
    match app.next_input {
        Some(Input::Image(config, prompt)) => {
            assert_eq!(
                config.base_url.as_deref(),
                Some("https://api.openai.com/v1")
            );
            assert_eq!(config.model.as_deref(), Some("gpt-image-1"));
            assert_eq!(config.api_key.as_deref(), Some("sk-test"));
            assert_eq!(config.size.as_deref(), Some("1024x1024"));
            assert_eq!(prompt.as_deref(), Some("a cat"));
        }
        _ => panic!("the setup hands over an Input::Image"),
    }
}

#[test]
fn image_setup_custom_asks_for_its_url_and_checks_it() {
    let mut app = test_app();
    app.image = Some(ImageFlow::new(crate::config::ImageConfig::default(), None));
    app.image_pick("custom");
    app.editor.clear();
    app.image_answer("not-a-url", false);
    let flow = app.image.as_ref().expect("still asking");
    assert!(flow.base_url.is_none(), "a bad URL is not kept");
    app.editor.clear();
    app.image_answer("http://localhost:8080/v1/", false);
    let flow = app.image.as_ref().expect("on to the model");
    assert_eq!(flow.base_url.as_deref(), Some("http://localhost:8080/v1"));
}
