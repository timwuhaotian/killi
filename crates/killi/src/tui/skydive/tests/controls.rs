use super::*;
use crate::config::SkydiveInput::{Audio, Text};
use crate::test_temp::TempDir;

#[test]
fn toggles_overrides_and_default_commands_are_distinct() {
    assert_eq!(command("", Text, false), Some(Command::Open(Text, "")));
    assert_eq!(command("", Audio, false), Some(Command::Open(Audio, "")));
    assert_eq!(command("", Audio, true), Some(Command::Close));
    for open in [false, true] {
        for (arg, expected) in [
            ("text", Command::Open(Text, "")),
            ("audio", Command::Open(Audio, "")),
            ("audio en-US", Command::Open(Audio, "en-US")),
            ("zh-CN", Command::Open(Audio, "zh-CN")),
            ("default audio", Command::Default(Audio)),
            ("default text", Command::Default(Text)),
        ] {
            assert_eq!(command(arg, Text, open), Some(expected), "{arg}");
        }
        for bad in [
            "default",
            "default mic",
            "default audio extra",
            "audio text",
            "text en",
            "--help",
            "audio ../x",
        ] {
            assert_eq!(command(bad, Audio, open), None, "{bad}");
        }
    }
}

#[test]
fn changing_the_default_never_starts_the_mic_and_failed_writes_keep_the_old_choice() {
    let dir = TempDir::new("killi-skydive-settings");
    let path = dir.join("config.toml");
    let mut app = test_app();
    assert_eq!(app.skydive_input, Text);
    std::fs::write(&path, "[ui]\nfullscreen = true\n").unwrap();
    app.save_skydive_input(&path, Audio);
    assert_eq!(app.skydive_input, Audio);
    assert!(app.skydive.is_none());
    let config: Config = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(config.ui.skydive_input, Audio);
    app.save_skydive_input(&dir, Text);
    assert_eq!(app.skydive_input, Audio);
    assert!(app.controls.skydive.get().is_none());
}

#[cfg(target_os = "macos")]
#[tokio::test(flavor = "current_thread")]
async fn changing_input_preserves_the_grant_and_closing_drops_buffered_events() {
    let dir = TempDir::new("killi-skydive-switch");
    let mut app = test_app();
    app.sees_images = true;
    let script = r#"while read -r line; do case "$line" in
        '{"input":"zh-CN"}') echo '{"event":"ready","text":"zh-CN"}';;
        '{"input":"text"}') echo '{"event":"ready","text":"text"}';;
        *) echo '{"event":"error","text":"unexpected input"}';;
    esac; done"#;
    app.skydive = Some(fake(script, &dir.join("lock")).unwrap());
    app.on_heard_idle(Heard::Ready("text".into()));
    for (arg, expected) in [("audio zh-CN", "zh-CN"), ("text", "text")] {
        app.skydive_command(arg);
        let heard = tokio::time::timeout(Duration::from_secs(5), next_heard(&mut app.skydive))
            .await
            .unwrap();
        assert_eq!(heard, Heard::Ready(expected.into()));
        app.on_heard_idle(heard);
        assert_eq!(app.controls.skydive.get(), Some(7));
    }
    app.skydive_command("");
    assert!(app.skydive.is_none());
    app.on_heard_idle(Heard::Ready("text".into()));
    assert_eq!(app.controls.skydive.get(), None);
}

#[tokio::test(flavor = "current_thread")]
async fn stop_is_drained_before_a_ready_model_response() {
    let dir = TempDir::new("killi-skydive-race");
    let mut app = test_app();
    let mut panel = fake(r#"echo '{"event":"stop"}'; cat"#, &dir.join("lock")).unwrap();
    panel.lines.get_mut().fill_buf().await.unwrap();
    app.skydive = Some(panel);
    app.begin_busy();
    let (_events, mut rx) = mpsc::unbounded_channel();
    let mut keys = futures_util::stream::pending();
    let result = run_turn(&mut app, &mut keys, &mut rx, async {
        panic!("Stop should win")
    })
    .await
    .unwrap();
    assert!(matches!(result, Ended::Interrupted));
}

#[tokio::test(flavor = "current_thread")]
async fn a_panel_turn_can_be_cancelled_before_the_first_action_and_blocks_automatic_turns() {
    let dir = TempDir::new("killi-skydive-prompt");
    let mut app = test_app();
    app.skydive = Some(fake("cat", &dir.join("lock")).unwrap());
    app.on_heard_idle(Heard::Ready("text".into()));
    assert!(!app.schedule_ready());
    let Some(Input::Skydive(text)) = app.on_heard_idle(Heard::Say("look".into())) else {
        panic!()
    };
    app.begin_turn(&text, &[]);
    assert!(app.on_heard_busy(Heard::Closed));
    assert!(app.schedule_ready());
    assert!(app.controls.skydive.get().is_none());
}

#[tokio::test(flavor = "current_thread")]
async fn changing_session_or_losing_vision_revokes_control() {
    let dir = TempDir::new("killi-skydive-reset");
    let mut app = test_app();
    for reset in [false, true] {
        app.sees_images = true;
        app.skydive = Some(fake("cat", &dir.join("lock")).unwrap());
        app.on_heard_idle(Heard::Ready("text".into()));
        app.check_skydive_model();
        assert_eq!(app.controls.skydive.get(), Some(7));
        if reset {
            app.reset_conversation(&mut Snapshots::new(&dir), &dir);
        } else {
            app.sees_images = false;
            app.check_skydive_model();
        }
        assert!(app.skydive.is_none());
        assert!(app.controls.skydive.get().is_none());
    }
}

#[test]
fn internal_answers_are_not_displayed_or_queued_as_instructions() {
    let mut app = test_app();
    let (reply, _rx) = oneshot::channel();
    app.asking = Some(Asking {
        question: Question {
            text: "Secret?".into(),
            options: Vec::new(),
            plan: false,
            reply,
        },
        selected: 0,
        internal: true,
        secret: true,
    });
    app.editor.insert("private-draft");
    assert!(
        app.on_heard_idle(Heard::Say("private-input".into()))
            .is_none()
    );
    assert!(!app.on_heard_busy(Heard::Say("private-input".into())));
    assert!(app.controls.steer.borrow().is_empty());
    assert!(app.asking.is_some());
    app.on_key_asking(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(app.editor.is_empty());
    assert!(app.pending.iter().all(|line| !line.contains("private-")));
}
