use super::*;

#[test]
fn pair_turns_stand_apart_and_keep_their_details_at_narrow_widths() {
    for width in [60, 80] {
        let mut app = test_app();
        app.width = width;
        app.on_agent(Event::Text("Previous report".into()));
        app.on_agent(Event::PairTurn {
            role: Role::Executor,
            model: "commandcode/meta/muse-spark-1.3-contributor".into(),
            effort: "high".into(),
            what: "round 1".into(),
        });
        let rows: Vec<String> = app.pending.iter().map(|row| unstyled(row)).collect();
        assert!(
            rows.iter().any(|row| row.contains("→ Executor · round 1")),
            "{rows:?}"
        );
        assert!(
            rows.iter()
                .any(|row| row.contains("commandcode/meta/muse-spark-1.3-contributor (high)")),
            "{rows:?}"
        );
        assert!(app.pending.iter().all(|row| text::width(row) <= width));
        assert!(
            app.pending
                .iter()
                .any(|row| row.contains(BOLD) && row.contains("Executor"))
        );
    }
}

#[test]
fn typed_text_interjects_to_the_driving_pair() {
    let mut app = test_app();
    app.pair_ctl = Some(PairControls::default());
    app.editor.insert("go left");
    app.send_busy();
    assert!(
        app.controls.steer.borrow().len() == 1,
        "a paused pair leaves typing to the session"
    );
    assert!(!app.take_pair_interrupt());
    app.pair_driving = true;
    app.editor.insert("go right");
    app.send_busy();
    let ctl = app.pair_ctl.as_ref().unwrap();
    assert_eq!(ctl.interject.borrow().len(), 1);
    assert_eq!(ctl.interject.borrow()[0].0, "go right");
    assert!(
        app.take_pair_interrupt(),
        "the turn in flight is interrupted"
    );
    assert_eq!(
        app.controls.steer.borrow().len(),
        1,
        "nothing more queues for the session"
    );
}

#[test]
fn pair_picks_advance_the_setup_to_the_task() {
    let mut app = test_app();
    let config = Config::default();
    app.pair_setup = Some(PairSetup {
        step: PairStep::MentorModel,
        mentor_model: String::new(),
        mentor_effort: String::new(),
        executor_model: String::new(),
        executor_effort: String::new(),
        config_only: None,
    });
    let step = |app: &App| app.pair_setup.as_ref().unwrap().step;
    pair_pick(&mut app, &config, Role::Mentor, "m", false);
    assert_eq!(step(&app), PairStep::MentorEffort);
    assert!(app.picker.is_some());
    pair_pick(&mut app, &config, Role::Mentor, "high", true);
    assert_eq!(step(&app), PairStep::ExecutorModel);
    pair_pick(&mut app, &config, Role::Executor, "e", false);
    assert_eq!(step(&app), PairStep::ExecutorEffort);
    pair_pick(&mut app, &config, Role::Executor, "low", true);
    assert_eq!(step(&app), PairStep::Task);
    assert_eq!(app.pair_cfg.mentor_model, "m");
    assert_eq!(app.pair_cfg.mentor_effort, "high");
    assert_eq!(app.pair_cfg.executor_model, "e");
    assert_eq!(app.pair_cfg.executor_effort, "low");
    pair_pick(&mut app, &config, Role::Mentor, "x", false);
    assert_eq!(step(&app), PairStep::Task, "a stale pick is dropped");
}

#[test]
fn a_config_only_pick_saves_the_role_and_ends_the_setup() {
    let mut app = test_app();
    let config = Config::default();
    app.pair_setup = Some(PairSetup {
        step: PairStep::ExecutorModel,
        mentor_model: "m".into(),
        mentor_effort: "high".into(),
        executor_model: String::new(),
        executor_effort: String::new(),
        config_only: Some(Role::Executor),
    });
    pair_pick(&mut app, &config, Role::Executor, "e", false);
    pair_pick(&mut app, &config, Role::Executor, "low", true);
    assert!(app.pair_setup.is_none());
    assert_eq!(app.pair_cfg.executor_model, "e");
    assert_eq!(app.pair_cfg.executor_effort, "low");
    assert_eq!(app.pair_cfg.mentor_model, "m");
}

#[tokio::test(flavor = "current_thread")]
async fn an_interjected_pair_turn_keeps_the_shared_budget() {
    let home_dir = crate::test_temp::TempDir::new("killi-pair-budget-home");
    let _home = crate::test_temp::Home::set(home_dir.path());
    let cwd = crate::test_temp::TempDir::new("killi-pair-budget-cwd");
    let mentor = stub_replies(vec![sse("the plan", "stop"), sse("TASK_COMPLETE", "stop")]).await;
    let executor = stub_replies(vec![sse("did it", "stop")]).await;
    let settings = crate::agent::Settings {
        budget: crate::agent::BudgetLimits {
            time: Some(Duration::from_secs(1)),
            ..crate::agent::BudgetLimits::default()
        },
        ..crate::agent::Settings::default()
    };
    let sink: Sink = Rc::new(|_| {});
    let mut agent = Agent::new(
        client_at("test", ""),
        cwd.path(),
        "test",
        Vec::new(),
        settings,
        Controls::default(),
        sink,
    )
    .unwrap();
    agent
        .pair_begin(
            &PairConfig {
                mentor_model: "mentor-test".into(),
                mentor_effort: "high".into(),
                executor_model: "executor-test".into(),
                executor_effort: "low".into(),
            },
            client_at("mentor-test", &mentor),
            client_at("executor-test", &executor),
            "do the thing",
            vec![],
        )
        .unwrap();
    agent.begin_budget();
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    if let Some(ctl) = agent.pair_ctl() {
        ctl.interject
            .borrow_mut()
            .push_back(("go left".into(), Vec::new()));
    }
    agent.pair_interject();
    let mut app = test_app();
    app.pair_ctl = agent.pair_ctl();
    let mut snapshots = Snapshots::new(cwd.path());
    let mut keys = futures_util::stream::pending();
    let (_tx, mut rx) = mpsc::unbounded_channel();
    pair_turn(
        &mut app,
        &mut agent,
        &mut snapshots,
        &mut keys,
        &mut rx,
        Some(("go left".into(), Vec::new())),
        false,
    )
    .await
    .unwrap();
    assert!(
        matches!(agent.pair_outcome(), Some(Outcome::TurnBudget(_))),
        "{}",
        agent.pair_status().unwrap_or_default()
    );
}

fn client_at(alias: &str, base_url: &str) -> Client {
    let mut model = crate::config::ResolvedModel::unconfigured();
    model.alias = alias.into();
    model.base_url = base_url.into();
    Client::new(model).unwrap()
}

fn sse(text: &str, finish_reason: &str) -> String {
    format!(
        "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{text}\"}},\"finish_reason\":\"{finish_reason}\"}}]}}\n\ndata: [DONE]\n\n"
    )
}

async fn stub_replies(replies: Vec<String>) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        for reply in replies {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buffer = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                if let Some(end) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&buffer[..end]).to_ascii_lowercase();
                    let length = head
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|value| value.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if buffer.len() >= end + 4 + length {
                        break;
                    }
                }
                match socket.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => buffer.extend_from_slice(&chunk[..n]),
                }
            }
            let body = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{reply}"
            );
            let _ = socket.write_all(body.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });
    url
}
