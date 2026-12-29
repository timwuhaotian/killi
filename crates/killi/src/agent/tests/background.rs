use super::*;

use tokio::sync::mpsc;

use crate::agent::background::{BgStart, STOPPED_FOR_MESSAGE, UNANSWERED_MESSAGE};
use crate::agent::subagent::{Child, tag};

fn attached() -> (Controls, mpsc::UnboundedReceiver<BgFuture>) {
    let controls = Controls {
        interactive: true,
        ..Controls::default()
    };
    let (tx, rx) = mpsc::unbounded_channel();
    controls.background.borrow_mut().attach(tx);
    (controls, rx)
}

async fn slow_stub(replies: Vec<String>, delay: Duration) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        for reply in replies {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut chunk = [0u8; 65536];
            let _ = socket.read(&mut chunk).await;
            tokio::time::sleep(delay).await;
            let body = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{reply}"
            );
            let _ = socket.write_all(body.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });
    url
}

fn agent_call(id: &str, args: Value) -> (String, ToolCall) {
    (
        id.to_string(),
        ToolCall {
            extra_content: None,
            id: id.into(),
            name: "agent".into(),
            arguments: args.to_string(),
        },
    )
}

fn tool_call(id: &str, name: &str, args: Value) -> (String, ToolCall) {
    (
        id.to_string(),
        ToolCall {
            extra_content: None,
            id: id.into(),
            name: name.into(),
            arguments: args.to_string(),
        },
    )
}

fn tool_reply(id: &str, name: &str, args: Value) -> String {
    let chunk = json!({"choices": [{"delta": {"tool_calls": [{
        "index": 0, "id": id, "type": "function",
        "function": {"name": name, "arguments": args.to_string()}
    }]}, "finish_reason": "tool_calls"}]});
    format!("data: {chunk}\n\ndata: [DONE]\n\n")
}

fn last_tool(agent: &Agent) -> String {
    agent
        .messages
        .iter()
        .rev()
        .find(|m| m["role"] == "tool")
        .and_then(|m| m["content"].as_str())
        .unwrap_or_default()
        .to_string()
}

fn reminders_with(agent: &Agent, needle: &str) -> usize {
    agent
        .messages
        .iter()
        .filter(|m| m["role"] == "user")
        .filter_map(|m| m["content"].as_str())
        .filter(|text| text.contains(needle))
        .count()
}

#[tokio::test(flavor = "current_thread")]
async fn a_message_moves_a_running_subagent_to_the_background_and_its_report_comes_once() {
    let url = slow_stub(
        vec![sse("found the bug\\nStatus: ready", "stop")],
        Duration::from_millis(600),
    )
    .await;
    let (controls, mut rx) = attached();
    let mut agent = idle_agent("bg-focus", controls.clone(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.base_url = url;
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    let calls = vec![agent_call(
        "a",
        json!({"prompt": "find the bug", "description": "hunt"}),
    )];
    let steer = controls.steer.clone();
    let (ran, ()) = tokio::join!(agent.execute_calls(calls, false), async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        steer
            .borrow_mut()
            .push_back(("what is 2+2?".into(), Vec::new()));
    });
    ran.unwrap();
    let moved = last_tool(&agent);
    assert!(
        moved.contains("Moved to the background as task 1"),
        "{moved}"
    );
    assert_eq!(
        controls.background.borrow().tasks[&1].state,
        BgState::Running
    );

    let work = rx.recv().await.expect("the work went to the terminal");
    assert_eq!(work.await, 1);
    assert_eq!(controls.background.borrow().tasks[&1].state, BgState::Done);
    agent.deliver_background().unwrap();
    agent.deliver_background().unwrap();
    assert_eq!(reminders_with(&agent, "found the bug"), 1);
    assert!(controls.background.borrow().tasks[&1].delivered);

    let again = agent.background_output(1, &json!({"id": 1})).await;
    assert!(again.text.contains("already had"), "{}", again.text);
    let log = std::fs::read_to_string(&agent.session.log_path).unwrap();
    assert!(log.contains("\"type\":\"bg_start\""), "{log}");
    assert!(!log.contains("\"type\":\"bg_end\""), "{log}");
    let entry: Value = serde_json::from_str(log.lines().last().unwrap()).unwrap();
    assert_eq!(entry["bg_delivered"], json!([1]));
    assert_eq!(entry["message"], *agent.messages.last().unwrap());
    assert!(
        crate::session::load(&agent.session.log_path)
            .unwrap()
            .background
            .is_empty()
    );
}

#[tokio::test(flavor = "current_thread")]
async fn task_output_delivers_only_when_its_result_is_recorded() {
    let (controls, mut rx) = attached();
    let mut agent = idle_agent("bg-output", controls.clone(), Rc::new(|_| {}));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    let id = agent.launch(
        running_start("check"),
        Box::pin(async {
            (
                tools::Output::error("failed check"),
                Stats {
                    requests: 3,
                    ..Stats::default()
                },
            )
        }),
    );
    rx.recv().await.unwrap().await;
    let args = json!({"id": id});
    let (call_id, call) = tool_call("check", "task_output", args.clone());
    agent.push(json!({"role": "assistant", "tool_calls": [{
        "id": call_id, "type": "function", "function": {"name": call.name, "arguments": call.arguments}
    }]})).unwrap();
    let log = agent.session.log_path.clone();
    let output = agent.dispatch(&call, &args).await;
    assert!(output.is_error && output.text.contains("failed check"));
    assert!(
        crate::session::load(&log)
            .unwrap()
            .background
            .contains_key(&id)
    );
    assert_eq!(controls.background.borrow().undelivered(), 1);
    assert_eq!(agent.stats.requests, 0);

    agent
        .finish_call(&call_id, &call, output, Duration::ZERO, None)
        .unwrap();
    let loaded = crate::session::load(&log).unwrap();
    assert!(loaded.background.is_empty());
    assert!(loaded.tools[&call_id].is_error);
    let text = std::fs::read_to_string(&log).unwrap();
    let entry: Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    assert_eq!(entry["bg_delivered"], json!([id]));
    assert_eq!(entry["message"]["tool_call_id"], call_id);
    assert_eq!(loaded.messages, *agent.messages);
    assert_eq!(controls.background.borrow().undelivered(), 0);
    agent.deliver_background().unwrap();
    assert_eq!(reminders_with(&agent, "failed check"), 0);
    assert_eq!(agent.stats.requests, 3);
}

#[tokio::test(flavor = "current_thread")]
async fn a_deferred_batch_acknowledges_only_the_reports_it_still_delivers() {
    let (controls, mut rx) = attached();
    let mut agent = idle_agent("bg-defer", controls.clone(), Rc::new(|_| {}));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    for text in ["first result", "second result", "third result"] {
        agent.launch(
            running_start("check"),
            Box::pin(async move {
                (
                    tools::Output::ok(text),
                    Stats {
                        requests: 1,
                        ..Stats::default()
                    },
                )
            }),
        );
        rx.recv().await.unwrap().await;
    }
    agent.push(json!({"role": "assistant", "tool_calls": [{
        "id": "read", "type": "function", "function": {"name": "task_output", "arguments": "{\"id\":2}"}
    }]})).unwrap();
    agent
        .push(json!({"role": "user", "content": "before"}))
        .unwrap();
    agent.deliver_background().unwrap();
    agent.deliver_background().unwrap();
    agent
        .push(json!({"role": "user", "content": "after"}))
        .unwrap();
    let log = agent.session.log_path.clone();
    assert_eq!(crate::session::load(&log).unwrap().background.len(), 3);
    assert_eq!(controls.background.borrow().undelivered(), 3);
    assert_eq!(agent.stats.requests, 0);

    let from = agent.messages.len();
    agent
        .execute_calls(
            vec![tool_call("read", "task_output", json!({"id": 2}))],
            false,
        )
        .await
        .unwrap();
    agent.deliver_background().unwrap();
    let added = &agent.messages[from..];
    assert_eq!(added.len(), 4);
    assert!(last_tool(&agent).contains("second result"));
    assert_eq!(added[1]["content"], "before");
    assert_eq!(added[3]["content"], "after");
    assert_eq!(reminders_with(&agent, "first result"), 1);
    assert_eq!(reminders_with(&agent, "second result"), 0);
    assert_eq!(reminders_with(&agent, "third result"), 1);
    assert_eq!(agent.stats.requests, 3);
    let loaded = crate::session::load(&log).unwrap();
    assert_eq!(loaded.messages, *agent.messages);
    assert!(loaded.background.is_empty());
    let text = std::fs::read_to_string(&log).unwrap();
    let batch: Value = serde_json::from_str(text.lines().rev().nth(1).unwrap()).unwrap();
    assert_eq!(batch["bg_delivered"], json!([1, 3]));
    assert_eq!(batch["message"], added[2]);
}

#[tokio::test(flavor = "current_thread")]
async fn a_running_poll_or_blocked_call_cannot_acknowledge_a_later_report() {
    let (controls, mut rx) = attached();
    let mut agent = idle_agent("bg-poll", controls.clone(), Rc::new(|_| {}));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    let id = agent.launch(
        running_start("check"),
        Box::pin(async { (tools::Output::ok("fresh report"), Stats::default()) }),
    );
    let args = json!({"id": id});
    let (call_id, call) = tool_call("poll", "task_output", args.clone());
    let output = agent.dispatch(&call, &args).await;
    assert!(output.text.contains("still running"));
    rx.recv().await.unwrap().await;
    agent
        .finish_call(&call_id, &call, output, Duration::ZERO, None)
        .unwrap();
    let calls = vec![tool_call(
        "msg",
        "agent_message",
        json!({"id": id, "message": "hi"}),
    )];
    agent.execute_calls(calls, false).await.unwrap();
    let calls = vec![
        tool_call("blocked", "task_output", args),
        tool_call("screen", "skydive", json!({})),
    ];
    agent.execute_calls(calls, false).await.unwrap();
    assert!(
        crate::session::load(&agent.session.log_path)
            .unwrap()
            .background
            .contains_key(&id)
    );
    assert_eq!(controls.background.borrow().undelivered(), 1);
    agent.deliver_background().unwrap();
    assert_eq!(reminders_with(&agent, "fresh report"), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn without_a_terminal_a_subagent_stays_in_the_foreground() {
    let url = stub_replies(vec![sse("done\\nStatus: ready", "stop")]).await;

    let controls = Controls {
        interactive: true,
        ..Controls::default()
    };
    let mut agent = idle_agent("bg-headless", controls.clone(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.base_url = url;
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    controls.mode.set(crate::mode::Mode::Orchestrate);
    let calls = vec![agent_call(
        "a",
        json!({"prompt": "go", "description": "kid"}),
    )];
    agent.execute_calls(calls, false).await.unwrap();
    assert!(last_tool(&agent).contains("done"), "{}", last_tool(&agent));
    assert!(controls.background.borrow().tasks.is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn orchestrate_starts_a_forked_subagent_in_the_background_at_once() {
    let (controls, mut rx) = attached();
    controls.mode.set(crate::mode::Mode::Orchestrate);
    let mut agent = idle_agent("bg-orchestrate", controls.clone(), Rc::new(|_| {}));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent
        .push(json!({"role": "user", "content": "the parent's own request"}))
        .unwrap();
    agent.current_reply = agent.messages.len();
    let calls = vec![agent_call(
        "a",
        json!({"prompt": "go", "description": "kid"}),
    )];
    agent.execute_calls(calls, false).await.unwrap();
    let moved = last_tool(&agent);
    assert!(
        moved.contains("Running in the background as task 1"),
        "{moved}"
    );
    assert!(rx.try_recv().is_ok(), "the work went to the terminal");

    let child_log = std::fs::read_to_string(agent.session.dir.join("agent-1.jsonl")).unwrap();
    assert!(
        child_log.contains("the parent's own request"),
        "{child_log}"
    );

    agent.before_request().await.unwrap();
    agent.before_request().await.unwrap();
    assert_eq!(reminders_with(&agent, "Orchestrate mode is on"), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn a_stopped_background_subagent_brings_no_report() {
    let (controls, mut rx) = attached();
    controls.mode.set(crate::mode::Mode::Orchestrate);
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut agent = idle_agent("bg-stop", controls.clone(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.base_url =
        format!("http://{}", silent.local_addr().unwrap());
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    let calls = vec![agent_call(
        "a",
        json!({"prompt": "go", "description": "kid", "fork": false}),
    )];
    agent.execute_calls(calls, false).await.unwrap();
    let work = rx.recv().await.unwrap();
    let running = agent.background_output(1, &json!({"id": 1})).await;
    assert!(running.text.contains("Task 1"), "{}", running.text);
    let stop = vec![tool_call("s", "task_stop", json!({"id": 1}))];
    agent.execute_calls(stop, false).await.unwrap();
    assert!(last_tool(&agent).contains("Stopped task 1"));
    assert!(
        crate::session::load(&agent.session.log_path)
            .unwrap()
            .background
            .is_empty()
    );
    assert_eq!(work.await, 1);
    assert_eq!(
        controls.background.borrow().tasks[&1].state,
        BgState::Stopped
    );
    let before = agent.messages.len();
    agent.deliver_background().unwrap();
    assert_eq!(agent.messages.len(), before, "nothing to deliver");
}

#[tokio::test(flavor = "current_thread")]
async fn agent_message_reaches_a_background_subagent_and_the_tree_is_guarded() {
    let (controls, _rx) = attached();
    controls.mode.set(crate::mode::Mode::Orchestrate);
    let mut agent = idle_agent("bg-message", controls.clone(), Rc::new(|_| {}));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    let calls = vec![agent_call(
        "a",
        json!({"prompt": "go", "description": "kid", "fork": false}),
    )];
    agent.execute_calls(calls, false).await.unwrap();
    let message = vec![tool_call(
        "m",
        "agent_message",
        json!({"id": 1, "message": "use the v2 API"}),
    )];
    agent.execute_calls(message, false).await.unwrap();
    assert!(
        last_tool(&agent).contains("Told task 1"),
        "{}",
        last_tool(&agent)
    );
    let queued = controls.background.borrow().tasks[&1]
        .steers
        .first()
        .unwrap()
        .borrow()
        .front()
        .map(|(text, _)| text.clone())
        .unwrap();
    assert!(queued.contains("use the v2 API") && queued.contains("not from the user"));
    let unknown = vec![tool_call(
        "u",
        "agent_message",
        json!({"id": 9, "message": "hi"}),
    )];
    agent.execute_calls(unknown, false).await.unwrap();
    assert!(last_tool(&agent).contains("No subagent works in the background as task 9"));

    controls
        .background
        .borrow_mut()
        .tasks
        .get_mut(&1)
        .unwrap()
        .state = BgState::Running;
    let git = vec![tool_call(
        "g",
        "bash",
        json!({"command": "git checkout -- ."}),
    )];
    agent.execute_calls(git, false).await.unwrap();
    let refused = last_tool(&agent);
    assert!(
        refused.contains("background task 1") && refused.starts_with("Not run"),
        "{refused}"
    );

    let stop = vec![tool_call("s", "task_stop", json!({"id": 1}))];
    agent.execute_calls(stop, false).await.unwrap();
    assert_eq!(
        controls.background.borrow().tasks[&1].state,
        BgState::Stopped
    );
    assert!(agent.sibling_at_work().is_none());
}

#[tokio::test(flavor = "current_thread")]
async fn a_wake_turn_reads_the_report_before_its_prompt_and_is_no_user_prompt() {
    let url = stub_replies(vec![
        sse("report text\\nStatus: ready", "stop"),
        sse("told the user", "stop"),
    ])
    .await;
    let (controls, mut rx) = attached();
    controls.mode.set(crate::mode::Mode::Orchestrate);
    let mut agent = idle_agent("bg-wake", controls.clone(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.base_url = url;
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    let calls = vec![agent_call(
        "a",
        json!({"prompt": "go", "description": "kid", "fork": false}),
    )];
    agent.execute_calls(calls, false).await.unwrap();
    rx.recv().await.unwrap().await;
    let (text, _) = agent.wake().await.unwrap();
    assert_eq!(text, "told the user");
    let report = agent
        .messages
        .iter()
        .position(|m| {
            m["content"]
                .as_str()
                .is_some_and(|t| t.contains("report text"))
        })
        .unwrap();
    let wake = agent
        .messages
        .iter()
        .position(|m| {
            m["content"]
                .as_str()
                .is_some_and(|text| text.ends_with(crate::agent::background::WAKE_PROMPT))
        })
        .unwrap();
    assert!(report < wake, "the report comes before the prompt");
    assert!(
        agent.user_prompts().is_empty(),
        "{:?}",
        agent.user_prompts()
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_resumed_session_continues_its_paused_subagents_from_their_logs() {
    let url = stub_replies(vec![sse(
        "finished after the resume\\nStatus: ready",
        "stop",
    )])
    .await;
    let dir = crate::test_temp::TempDir::new("killi-bg-resume");
    let log = dir.join("1-1.jsonl");
    let folder = dir.join("1-1");
    std::fs::create_dir_all(&folder).unwrap();
    let sent = "do it\n\nEnd your final message with one line";
    let line = |value: Value| value.to_string();

    std::fs::write(
        folder.join("agent-1.jsonl"),
        [
            line(json!({"type": "compaction", "messages": [{"role": "system", "content": "sys"}]})),
            line(json!({"type": "message", "message": {"role": "user", "content": sent}})),
            line(json!({"type": "message", "message": {"role": "assistant", "content": "already reported"}})),
        ]
        .join("\n")
            + "\n",
    )
    .unwrap();
    std::fs::write(
        folder.join("agent-2.jsonl"),
        [
            line(json!({"type": "compaction", "messages": [{"role": "system", "content": "sys"}]})),
            line(json!({"type": "message", "message": {"role": "user", "content": sent}})),
        ]
        .join("\n")
            + "\n",
    )
    .unwrap();
    std::fs::write(
        &log,
        [
            line(json!({"type": "message", "message": {"role": "system", "content": "sys"}})),
            line(json!({"type": "message", "message": {"role": "user", "content": "hi"}})),
            line(json!({"type": "bg_start", "id": 4, "label": "done one", "items": [], "logs": ["agent-1.jsonl"], "sent": [sent]})),
            line(json!({"type": "bg_start", "id": 6, "label": "paused one", "items": [], "logs": ["agent-2.jsonl"], "sent": [sent]})),

            line(json!({"type": "compaction", "messages": [{"role": "system", "content": "sys"}, {"role": "user", "content": "hi"}]})),
        ]
        .join("\n")
            + "\n",
    )
    .unwrap();
    let (controls, mut rx) = attached();
    let (locked, report) = Session::resume(&log).unwrap();
    let mut agent = Agent::resume_reported(
        test_client_at("test", &url),
        None,
        &dir,
        locked,
        report,
        Vec::new(),
        Settings::default(),
        controls.clone(),
        Rc::new(|_| {}),
    )
    .unwrap();
    assert_eq!(agent.resume_background(), 2);

    assert_eq!(agent.ctx.tasks.borrow_mut().reserve_id(), 7);
    let mut ended = Vec::new();
    for _ in 0..2 {
        ended.push(rx.recv().await.unwrap().await);
    }
    ended.sort();
    assert_eq!(ended, [4, 6]);
    agent.deliver_background().unwrap();
    assert_eq!(reminders_with(&agent, "already reported"), 1);
    assert_eq!(reminders_with(&agent, "finished after the resume"), 1);
    drop(agent);
    let (_, report) = Session::resume(&log).unwrap();
    assert!(report.loaded.background.is_empty());
    let continued = std::fs::read_to_string(folder.join("agent-2.jsonl")).unwrap();
    assert!(
        continued.contains("stopped while you were working"),
        "{continued}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_message_moves_a_running_swarm_to_the_background_as_one_task() {
    let url = slow_stub(
        vec![
            sse("one\\nStatus: ready", "stop"),
            sse("one, with the new emphasis\\nStatus: ready", "stop"),
            sse("two\\nStatus: ready", "stop"),
        ],
        Duration::from_millis(500),
    )
    .await;
    let (controls, mut rx) = attached();
    let mut agent = idle_agent("bg-swarm", controls.clone(), Rc::new(|_| {}));
    agent.swarm_parallel.set(1);
    Rc::get_mut(&mut agent.client).unwrap().model.base_url = url;
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    let calls = vec![tool_call(
        "s",
        "agent_swarm",
        json!({"description": "swarm", "prompt_template": "do {{item}}", "items": ["a", "b"]}),
    )];
    let steer = controls.steer.clone();
    let (ran, ()) = tokio::join!(agent.execute_calls(calls, false), async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        steer.borrow_mut().push_back(("hello".into(), Vec::new()));
    });
    ran.unwrap();
    assert!(last_tool(&agent).contains("Moved to the background as task 1"));
    assert_eq!(controls.background.borrow().tasks[&1].members, 2);
    assert!(
        agent.partial_swarm.is_none(),
        "the call is answered by its task"
    );

    let message = agent.background_message(1, &json!({"id": 1, "message": "focus on security"}));
    assert!(!message.is_error, "{}", message.text);
    assert!(
        message.text.contains("2 subagents of task 1"),
        "{}",
        message.text
    );
    for steer in &controls.background.borrow().tasks[&1].steers {
        let queued = steer
            .borrow()
            .front()
            .map(|(text, _)| text.clone())
            .unwrap();
        assert!(queued.contains("focus on security") && queued.contains("not from the user"));
    }
    assert_eq!(rx.recv().await.unwrap().await, 1);
    assert!(
        controls.background.borrow().tasks[&1].steers.is_empty(),
        "a member that ended no longer takes messages"
    );
    let second = std::fs::read_to_string(agent.session.dir.join("agent-2.jsonl")).unwrap();
    assert!(second.contains("focus on security"), "{second}");
    let (report, failed) = controls.background.borrow().tasks[&1]
        .report
        .clone()
        .unwrap();
    assert!(!failed, "{report}");
    let (one, two) = (report.find("one").unwrap(), report.find("two").unwrap());
    assert!(one < two, "items in order: {report}");
    let late = agent.background_message(1, &json!({"id": 1, "message": "hi"}));
    assert!(
        late.is_error && late.text.contains("already ended"),
        "{}",
        late.text
    );
}

async fn one_reply_stub(reply: String) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let mut held = Vec::new();
        let mut reply = Some(reply);
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut chunk = [0u8; 65536];
            let _ = socket.read(&mut chunk).await;
            if let Some(reply) = reply.take() {
                let body = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{reply}"
                );
                let _ = socket.write_all(body.as_bytes()).await;
                let _ = socket.shutdown().await;
            } else {
                held.push(socket);
            }
        }
    });
    url
}

#[tokio::test(flavor = "current_thread")]
async fn a_stopped_swarm_says_what_its_finished_members_reported() {
    let url = one_reply_stub(sse("found the leak\\nStatus: ready", "stop")).await;
    let (controls, mut rx) = attached();
    controls.mode.set(crate::mode::Mode::Orchestrate);
    let mut agent = idle_agent("bg-swarm-stop", controls.clone(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.base_url = url;
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    let calls = vec![tool_call(
        "s",
        "agent_swarm",
        json!({"description": "swarm", "prompt_template": "do {{item}}", "items": ["a", "b"]}),
    )];
    agent.execute_calls(calls, false).await.unwrap();
    assert!(last_tool(&agent).contains("Running in the background as task 1"));

    let mut work = rx.recv().await.unwrap();
    while controls.background.borrow().tasks[&1].finished_members == 0 {
        let _ = tokio::time::timeout(Duration::from_millis(20), &mut work).await;
    }
    let stop = vec![tool_call("x", "task_stop", json!({"id": 1}))];
    agent.execute_calls(stop, false).await.unwrap();
    let stopped = last_tool(&agent);
    assert!(stopped.starts_with("Stopped task 1."), "{stopped}");
    assert!(
        stopped.contains("found the leak") && stopped.contains("completed: 1, failed: 1"),
        "{stopped}"
    );
    assert!(
        stopped.contains("Stopped with its task before it finished"),
        "{stopped}"
    );
    assert_eq!(
        agent.stats.requests, 1,
        "the finished member's request counts"
    );
    assert_eq!(work.await, 1);
    let before = agent.messages.len();
    agent.deliver_background().unwrap();
    assert_eq!(agent.messages.len(), before, "nothing more to deliver");
}

#[tokio::test(flavor = "current_thread")]
async fn what_a_stopped_subagent_used_still_counts() {
    let url = one_reply_stub(tool_reply(
        "t",
        "todo_write",
        json!({"todos": [{"content": "look", "status": "in_progress"}]}),
    ))
    .await;
    let (controls, mut rx) = attached();
    controls.mode.set(crate::mode::Mode::Orchestrate);
    let mut agent = idle_agent("bg-stop-counts", controls.clone(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.base_url = url;
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    let calls = vec![agent_call(
        "a",
        json!({"prompt": "go", "description": "kid", "fork": false}),
    )];
    agent.execute_calls(calls, false).await.unwrap();
    let mut work = rx.recv().await.unwrap();
    while controls.background.borrow().tasks[&1].calls == 0 {
        let _ = tokio::time::timeout(Duration::from_millis(20), &mut work).await;
    }
    assert_eq!((agent.stats.requests, agent.stats.tool_calls), (0, 1));
    let stop = vec![tool_call("s", "task_stop", json!({"id": 1}))];
    agent.execute_calls(stop, false).await.unwrap();

    assert_eq!((agent.stats.requests, agent.stats.tool_calls), (1, 3));
    assert_eq!(work.await, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn a_task_stopped_in_the_middle_of_its_step_still_leaves_its_counts() {
    let url = one_reply_stub(tool_reply(
        "t",
        "todo_write",
        json!({"todos": [{"content": "look", "status": "in_progress"}]}),
    ))
    .await;
    let (controls, mut rx) = attached();
    controls.mode.set(crate::mode::Mode::Orchestrate);
    let mut agent = idle_agent("bg-stop-mid-step", controls.clone(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.base_url = url;
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    let calls = vec![agent_call(
        "a",
        json!({"prompt": "go", "description": "kid", "fork": false}),
    )];
    agent.execute_calls(calls, false).await.unwrap();
    let mut work = rx.recv().await.unwrap();
    while controls.background.borrow().tasks[&1].calls == 0 {
        let _ = tokio::time::timeout(Duration::from_millis(20), &mut work).await;
    }

    let slot = controls.background.borrow().work_slot(1).unwrap();
    let in_use = slot.borrow_mut();
    assert!(agent.background_stop(1).text.contains("Stopped task 1"));
    assert_eq!(
        controls.background.borrow().tasks[&1].state,
        BgState::Running
    );
    drop(in_use);
    drop(slot);
    assert_eq!(work.await, 1);
    assert_eq!(
        controls.background.borrow().tasks[&1].state,
        BgState::Stopped
    );

    assert_eq!(agent.stats.requests, 0);
    agent.deliver_background().unwrap();
    assert_eq!((agent.stats.requests, agent.stats.tool_calls), (1, 2));
}

#[tokio::test(flavor = "current_thread")]
async fn a_foreground_subagent_cut_off_by_an_interruption_leaves_its_counts() {
    let url = one_reply_stub(tool_reply(
        "t",
        "todo_write",
        json!({"todos": [{"content": "look", "status": "in_progress"}]}),
    ))
    .await;

    let called = Rc::new(Cell::new(false));
    let sink: Sink = {
        let called = called.clone();
        Rc::new(move |event| {
            if let Event::Sub { event, .. } = event
                && matches!(*event, Event::ToolStart { .. })
            {
                called.set(true);
            }
        })
    };
    let mut agent = idle_agent("fg-cut-off", Controls::default(), sink);
    Rc::get_mut(&mut agent.client).unwrap().model.base_url = url;
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    let calls = vec![agent_call(
        "a",
        json!({"prompt": "go", "description": "kid", "fork": false}),
    )];
    {
        let turn = agent.execute_calls(calls, false);
        tokio::pin!(turn);
        while !called.get() {
            let _ = tokio::time::timeout(Duration::from_millis(20), &mut turn).await;
        }
    }
    assert_eq!((agent.stats.requests, agent.stats.tool_calls), (0, 1));
    agent.count_cut_off();
    assert_eq!((agent.stats.requests, agent.stats.tool_calls), (1, 2));

    agent.count_cut_off();
    assert_eq!((agent.stats.requests, agent.stats.tool_calls), (1, 2));
}

#[tokio::test(flavor = "current_thread")]
async fn work_the_terminal_lets_go_of_is_dropped_with_it() {
    struct Flag(Rc<Cell<bool>>);
    impl Drop for Flag {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }
    let (controls, mut rx) = attached();
    let mut agent = idle_agent("bg-let-go", controls.clone(), Rc::new(|_| {}));
    let dropped = Rc::new(Cell::new(false));
    let flag = Flag(dropped.clone());
    let id = agent.launch(
        running_start("held"),
        Box::pin(async move {
            let _flag = flag;
            std::future::pending::<(tools::Output, Stats)>().await
        }),
    );

    drop(rx.recv().await.unwrap());
    assert!(dropped.get(), "the registry kept the work alive");
    assert!(agent.background_stop(id).text.contains("Stopped task"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_resumed_subagent_that_compacted_and_reported_is_not_sent_its_task_again() {
    let url = stub_replies(vec![sse("did it all over again\\nStatus: ready", "stop")]).await;
    let dir = crate::test_temp::TempDir::new("killi-bg-resume-compacted");
    let log = dir.join("1-1.jsonl");
    let folder = dir.join("1-1");
    std::fs::create_dir_all(&folder).unwrap();
    let sent = "do it\n\nEnd your final message with one line";
    let line = |value: Value| value.to_string();

    std::fs::write(
        folder.join("agent-1.jsonl"),
        [
            line(json!({"type": "compaction", "messages": [{"role": "system", "content": "sys"}]})),
            line(json!({"type": "message", "message": {"role": "user", "content": sent}})),
            line(json!({"type": "compaction", "cause": {"context": 9}, "messages": [
                {"role": "system", "content": "sys"},
                {"role": "user", "content": "Summary of the work so far."},
            ]})),
            line(json!({"type": "message", "message": {"role": "assistant", "content": "reported after compacting"}})),
        ]
        .join("\n")
            + "\n",
    )
    .unwrap();
    std::fs::write(
        &log,
        [
            line(json!({"type": "message", "message": {"role": "system", "content": "sys"}})),
            line(json!({"type": "message", "message": {"role": "user", "content": "hi"}})),
            line(json!({"type": "bg_start", "id": 2, "label": "long one", "items": [], "logs": ["agent-1.jsonl"], "sent": [sent]})),
        ]
        .join("\n")
            + "\n",
    )
    .unwrap();
    let (controls, mut rx) = attached();
    let (locked, report) = Session::resume(&log).unwrap();
    let mut agent = Agent::resume_reported(
        test_client_at("test", &url),
        None,
        &dir,
        locked,
        report,
        Vec::new(),
        Settings::default(),
        controls.clone(),
        Rc::new(|_| {}),
    )
    .unwrap();
    assert_eq!(agent.resume_background(), 1);
    assert_eq!(rx.recv().await.unwrap().await, 2);
    agent.deliver_background().unwrap();
    assert_eq!(reminders_with(&agent, "reported after compacting"), 1);
    assert_eq!(reminders_with(&agent, "did it all over again"), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn a_subagent_paused_mid_call_answers_the_call_and_goes_on() {
    let url = stub_replies(vec![sse("went on\\nStatus: ready", "stop")]).await;
    let dir = crate::test_temp::TempDir::new("killi-bg-midcall");
    let log = dir.join("1-1.jsonl");
    let folder = dir.join("1-1");
    std::fs::create_dir_all(&folder).unwrap();
    let sent = "build it";
    let line = |value: Value| value.to_string();

    std::fs::write(
        folder.join("agent-1.jsonl"),
        [
            line(json!({"type": "compaction", "messages": [{"role": "system", "content": "sys"}]})),
            line(json!({"type": "message", "message": {"role": "user", "content": sent}})),
            line(json!({"type": "message", "message": {"role": "assistant", "content": "", "tool_calls": [
                {"id": "r1", "type": "function", "function": {"name": "read", "arguments": "{\"path\":\"a\"}"}},
                {"id": "b1", "type": "function", "function": {"name": "bash", "arguments": "{\"command\":\"make\"}"}}
            ]}})),
            line(json!({"type": "message", "message": {"role": "tool", "tool_call_id": "r1", "content": "a's text"}})),
        ]
        .join("\n")
            + "\n",
    )
    .unwrap();
    std::fs::write(
        &log,
        [
            line(json!({"type": "message", "message": {"role": "system", "content": "sys"}})),
            line(json!({"type": "message", "message": {"role": "user", "content": "hi"}})),
            line(json!({"type": "bg_start", "id": 2, "label": "build", "items": [], "logs": ["agent-1.jsonl"], "sent": [sent]})),
        ]
        .join("\n")
            + "\n",
    )
    .unwrap();
    let (controls, mut rx) = attached();
    let (locked, report) = Session::resume(&log).unwrap();
    let mut agent = Agent::resume_reported(
        test_client_at("test", &url),
        None,
        &dir,
        locked,
        report,
        Vec::new(),
        Settings::default(),
        controls.clone(),
        Rc::new(|_| {}),
    )
    .unwrap();
    assert_eq!(agent.resume_background(), 1);
    assert_eq!(rx.recv().await.unwrap().await, 2);
    let (report, failed) = controls.background.borrow().tasks[&2]
        .report
        .clone()
        .unwrap();
    assert!(!failed && report.contains("went on"), "{report}");
    let continued = std::fs::read_to_string(folder.join("agent-1.jsonl")).unwrap();
    let b1 = continued
        .find("\"tool_call_id\":\"b1\"")
        .expect("the open call is answered");
    let note = continued
        .find("stopped while you were working")
        .expect("the note is sent");
    assert!(
        b1 < note,
        "the call's result comes before the note: {continued}"
    );
    assert!(!continued.contains("The user interrupted"), "{continued}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_reply_announcing_background_work_ends_the_turn() {
    let url = stub_replies(vec![
        tool_reply(
            "a",
            "agent",
            json!({"prompt": "go", "description": "kid", "fork": false}),
        ),
        sse(
            "Started the review in the background; next I'll report what it finds.",
            "stop",
        ),
    ])
    .await;
    let (controls, _rx) = attached();
    controls.mode.set(crate::mode::Mode::Orchestrate);
    let mut agent = idle_agent("bg-announce", controls.clone(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.base_url = url;
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    let (text, stop) = agent.run("review it", &[]).await.unwrap();
    assert_eq!(stop, Stop::Completed);
    assert!(text.contains("in the background"), "{text}");
    assert_eq!(agent.stats.requests, 2, "no extra request to go on");
}

#[tokio::test(flavor = "current_thread")]
async fn open_task_items_wait_for_background_work_before_the_agent_is_asked_about_them() {
    let url = stub_replies(vec![
        sse("The review runs in the background.", "stop"),
        sse("The review found nothing.", "stop"),
        sse("Marked it done.", "stop"),
    ])
    .await;
    let (controls, mut rx) = attached();
    let mut agent = idle_agent("bg-open-tasks", controls.clone(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.base_url = url;
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent.todos = vec![Todo {
        content: "review the change".into(),
        status: "in_progress".into(),
    }];
    agent.launch(
        running_start("review"),
        Box::pin(async { (tools::Output::ok("nothing found"), Stats::default()) }),
    );

    agent.run("review it", &[]).await.unwrap();
    assert_eq!(agent.stats.requests, 1, "not asked to do what still runs");
    assert_eq!(reminders_with(&agent, "task list still has"), 0);

    rx.recv().await.unwrap().await;
    agent.wake().await.unwrap();
    assert_eq!(reminders_with(&agent, "nothing found"), 1);
    assert_eq!(reminders_with(&agent, "task list still has 1 open"), 1);
    assert_eq!(agent.stats.requests, 3);
}

fn running_start(label: &str) -> BgStart {
    BgStart {
        label: label.into(),
        members: 1,
        logs: Vec::new(),
        sent: Vec::new(),
        items: Vec::new(),
        steers: Vec::new(),
        started: true,
        since: Instant::now(),
        partial: None,
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_wait_ends_when_another_task_does_and_a_timed_out_one_says_not_to_poll() {
    let (controls, mut rx) = attached();
    let mut agent = idle_agent("bg-wait", controls.clone(), Rc::new(|_| {}));
    let slow = agent.launch(
        running_start("slow"),
        Box::pin(std::future::pending::<(tools::Output, Stats)>()),
    );
    let quick = agent.launch(
        running_start("quick"),
        Box::pin(async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            (tools::Output::ok("quick report"), Stats::default())
        }),
    );
    let _slow_work = rx.recv().await.unwrap();
    let quick_work = rx.recv().await.unwrap();

    let begun = Instant::now();
    let args = json!({"id": slow, "wait": 30});
    let (waited, ended) = tokio::join!(agent.background_output(slow, &args), quick_work);
    assert_eq!(ended, quick);
    assert!(begun.elapsed() < Duration::from_secs(5));
    assert!(
        waited
            .text
            .contains(&format!("[Stopped waiting: background task {quick} ended")),
        "{}",
        waited.text
    );
    assert!(!waited.text.contains("Rather than waiting again"));

    agent.deliver_background().unwrap();
    assert_eq!(reminders_with(&agent, "quick report"), 1);

    let timed_out = agent
        .background_output(slow, &json!({"id": slow, "wait": 1}))
        .await;
    assert!(
        timed_out.text.contains("is still running")
            && timed_out.text.contains("Rather than waiting again"),
        "{}",
        timed_out.text
    );
    let look = agent.background_output(slow, &json!({"id": slow})).await;
    assert!(
        !look.text.contains("Rather than waiting again"),
        "{}",
        look.text
    );

    let earlier = agent.launch(
        running_start("earlier"),
        Box::pin(async { (tools::Output::ok("earlier report"), Stats::default()) }),
    );
    rx.recv().await.unwrap().await;
    let begun = Instant::now();
    let waited = agent
        .background_output(slow, &json!({"id": slow, "wait": 30}))
        .await;
    assert!(begun.elapsed() < Duration::from_secs(5));
    assert!(
        waited.text.contains(&format!(
            "[Stopped waiting: background task {earlier} ended"
        )),
        "{}",
        waited.text
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_wait_right_after_one_stopped_for_a_message_is_refused_until_the_model_replies() {
    let (controls, mut rx) = attached();
    let mut agent = idle_agent("bg-rewait", controls.clone(), Rc::new(|_| {}));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    let slow = agent.launch(
        running_start("slow"),
        Box::pin(std::future::pending::<(tools::Output, Stats)>()),
    );
    let _work = rx.recv().await.unwrap();

    controls
        .steer
        .borrow_mut()
        .push_back(("the plan first, please".into(), Vec::new()));
    let stopped = agent
        .background_output(slow, &json!({"id": slow, "wait": 30}))
        .await;
    assert!(
        stopped.text.contains(STOPPED_FOR_MESSAGE),
        "{}",
        stopped.text
    );
    agent
        .push(json!({"role": "tool", "tool_call_id": "w0", "content": stopped.text}))
        .unwrap();
    agent.before_request().await.unwrap();
    let reply = |ids: &[&str], args: Value, text: &str| {
        json!({"role": "assistant", "content": text, "tool_calls": ids
            .iter()
            .map(|id| json!({"id": id, "type": "function", "function": {
                "name": "task_output", "arguments": args.to_string()
            }}))
            .collect::<Vec<_>>()})
    };
    let results = |agent: &Agent, from: usize| -> Vec<String> {
        agent.messages[from..]
            .iter()
            .filter(|m| m["role"] == "tool")
            .filter_map(|m| m["content"].as_str().map(String::from))
            .collect()
    };

    let wait = json!({"id": slow, "wait": 30});
    agent.push(reply(&["w1", "w2"], wait.clone(), "")).unwrap();
    let from = agent.messages.len();
    let begun = Instant::now();
    let calls = vec![
        tool_call("w1", "task_output", wait.clone()),
        tool_call("w2", "task_output", wait),
    ];
    agent.execute_calls(calls, false).await.unwrap();
    assert!(begun.elapsed() < Duration::from_secs(5));
    let refused = results(&agent, from);
    assert_eq!(refused.len(), 2, "{refused:?}");
    assert!(
        refused
            .iter()
            .all(|text| text.contains(UNANSWERED_MESSAGE) && text.contains("Reply to it")),
        "{refused:?}"
    );

    agent.push(reply(&["l"], json!({"id": slow}), "")).unwrap();
    let from = agent.messages.len();
    agent
        .execute_calls(
            vec![tool_call("l", "task_output", json!({"id": slow}))],
            false,
        )
        .await
        .unwrap();
    assert!(
        results(&agent, from)[0].contains("is still running"),
        "{:?}",
        results(&agent, from)
    );
    agent
        .push(reply(
            &["w3"],
            json!({"id": slow, "wait": 1}),
            "The plan, as asked:",
        ))
        .unwrap();
    let from = agent.messages.len();
    agent
        .execute_calls(
            vec![tool_call(
                "w3",
                "task_output",
                json!({"id": slow, "wait": 1}),
            )],
            false,
        )
        .await
        .unwrap();
    let waited = &results(&agent, from)[0];
    assert!(
        waited.contains("is still running") && !waited.contains(UNANSWERED_MESSAGE),
        "{waited}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_result_skipped_for_the_message_does_not_bury_the_stop_a_wait_is_refused_after() {
    let (controls, mut rx) = attached();
    let mut agent = idle_agent("bg-buried", controls.clone(), Rc::new(|_| {}));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    let slow = agent.launch(
        running_start("slow"),
        Box::pin(std::future::pending::<(tools::Output, Stats)>()),
    );
    let _work = rx.recv().await.unwrap();

    controls
        .steer
        .borrow_mut()
        .push_back(("the plan first, please".into(), Vec::new()));
    let wait = json!({"id": slow, "wait": 1});
    let stopped = agent.background_output(slow, &wait).await;
    assert!(
        stopped.text.contains(STOPPED_FOR_MESSAGE),
        "{}",
        stopped.text
    );
    agent
        .push(json!({"role": "tool", "tool_call_id": "w0", "content": stopped.text}))
        .unwrap();
    agent
        .push(json!({"role": "tool", "tool_call_id": "b1", "content": SKIPPED_FOR_MESSAGE}))
        .unwrap();
    agent.before_request().await.unwrap();
    agent
        .push(json!({"role": "assistant", "content": "", "tool_calls": [{
            "id": "w1", "type": "function",
            "function": {"name": "task_output", "arguments": wait.to_string()}
        }]}))
        .unwrap();
    let from = agent.messages.len();
    agent
        .execute_calls(vec![tool_call("w1", "task_output", wait)], false)
        .await
        .unwrap();
    let refused = agent.messages[from..]
        .iter()
        .find(|message| message["role"] == "tool")
        .and_then(|message| message["content"].as_str())
        .unwrap();
    assert!(
        refused.contains(UNANSWERED_MESSAGE) && refused.contains("Reply to it"),
        "{refused}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_resume_numbers_past_every_task_the_log_named() {
    let dir = crate::test_temp::TempDir::new("killi-bg-ids");
    let log = dir.join("1-1.jsonl");
    std::fs::create_dir_all(dir.join("1-1")).unwrap();
    let line = |value: Value| value.to_string();
    let call = |id: &str, name: &str| {
        json!({"role": "assistant", "content": "", "tool_calls": [
            {"id": id, "type": "function", "function": {"name": name, "arguments": "{}"}}
        ]})
    };
    std::fs::write(
        &log,
        [
            line(json!({"type": "message", "message": {"role": "system", "content": "sys"}})),
            line(json!({"type": "message", "message": {"role": "user", "content": "hi"}})),
            line(json!({"type": "message", "message": call("a", "agent_swarm")})),
            line(json!({"type": "bg_start", "id": 1, "label": "swarm", "items": [], "logs": [], "sent": []})),
            line(json!({"type": "message", "message": {"role": "tool", "tool_call_id": "a", "content": "Running in the background as task 1. Its report arrives as a reminder when it ends."}})),
            line(json!({"type": "bg_end", "id": 1})),
            line(json!({"type": "message", "message": call("b", "bash")})),
            line(json!({"type": "message", "message": {"role": "tool", "tool_call_id": "b", "content": "Started background task 4. Read its output with task_output."}})),
            line(json!({"type": "message", "message": {"role": "assistant", "content": "done"}})),
        ]
        .join("\n")
            + "\n",
    )
    .unwrap();
    let (controls, _rx) = attached();
    let (locked, report) = Session::resume(&log).unwrap();
    let agent = Agent::resume_reported(
        test_client_at("test", "http://127.0.0.1:9"),
        None,
        &dir,
        locked,
        report,
        Vec::new(),
        Settings::default(),
        controls,
        Rc::new(|_| {}),
    )
    .unwrap();

    assert_eq!(agent.ctx.tasks.borrow_mut().reserve_id(), 5);
}

#[tokio::test(flavor = "current_thread")]
async fn a_subagent_past_its_time_limit_is_stopped_and_reported_as_timed_out() {
    let url = slow_stub(
        vec![sse("never", "stop"), sse("late", "stop")],
        Duration::from_secs(30),
    )
    .await;
    let mut parent = idle_agent("child-timeout", Controls::default(), Rc::new(|_| {}));
    Rc::get_mut(&mut parent.client).unwrap().model.base_url = url;
    Rc::get_mut(&mut parent.settings).unwrap().subagent_timeout = Duration::from_millis(300);
    parent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    let agent = parent
        .subagent("child", None, false, &Default::default())
        .unwrap();
    let job = Ok(Child {
        agent,
        sent: "review it".into(),
        route: Default::default(),
    });
    let started = Instant::now();
    let done = tag(0, job, parent.ctx.clone()).await;
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(done.output.is_error);
    assert!(
        done.output.text.contains("timed out after 300ms"),
        "{}",
        done.output.text
    );
    assert!(done.limited.is_none(), "a timeout is not a provider limit");
    assert_eq!(done.stats.unwrap().requests, 0);
}

#[tokio::test(flavor = "current_thread")]
async fn a_zero_time_limit_lets_a_subagent_run_to_its_report() {
    let url = slow_stub(vec![sse("done", "stop")], Duration::from_millis(200)).await;
    let mut parent = idle_agent("child-no-limit", Controls::default(), Rc::new(|_| {}));
    Rc::get_mut(&mut parent.client).unwrap().model.base_url = url;
    parent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    let agent = parent
        .subagent("child", None, false, &Default::default())
        .unwrap();
    let job = Ok(Child {
        agent,
        sent: "review it".into(),
        route: Default::default(),
    });
    let done = tag(0, job, parent.ctx.clone()).await;
    assert!(!done.output.is_error, "{}", done.output.text);
    assert_eq!(done.output.text, "done");
}

#[tokio::test(flavor = "current_thread")]
async fn a_subagents_log_says_its_effort() {
    let mut parent = idle_agent("child-effort-log", Controls::default(), Rc::new(|_| {}));
    Rc::get_mut(&mut parent.client).unwrap().model.thinking = Thinking::Effort("low".into());
    parent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    let child = parent
        .subagent("child", None, false, &Default::default())
        .unwrap();
    let log = std::fs::read_to_string(&child.session.log_path).unwrap();
    let first: Value = serde_json::from_str(log.lines().next().unwrap()).unwrap();
    assert_eq!(first["effort"], "low");
}
