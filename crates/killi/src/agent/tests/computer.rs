use super::*;

fn computer() -> ToolCall {
    ToolCall {
        name: "computer".into(),
        ..call(r#"{"action":"invalid"}"#)
    }
}

#[tokio::test(flavor = "current_thread")]
async fn computer_rejects_the_whole_batch_before_any_call_runs() {
    let mut agent = idle_agent("computer-batch", Controls::default(), Rc::new(|_| {}));
    let write = ToolCall {
        name: "write".into(),
        ..call(r#"{"path":"unexpected","content":"ran"}"#)
    };
    for pair in [
        [write.clone(), computer()],
        [computer(), write],
        [computer(), computer()],
    ] {
        let calls = pair
            .into_iter()
            .enumerate()
            .map(|(i, c)| (i.to_string(), c))
            .collect();
        let start = agent.messages.len();
        let batch = agent.execute_calls(calls, false).await.unwrap();
        assert!(batch.screen.is_none());
        let results = &agent.messages[start..];
        assert_eq!(results.len(), 2);
        for (i, result) in results.iter().enumerate() {
            assert_eq!(result["tool_call_id"], i.to_string());
            assert!(
                result["content"]
                    .as_str()
                    .unwrap()
                    .contains("only tool call")
            );
        }
    }
    assert_eq!(agent.stats.tool_calls, 0);
    assert!(!agent.ctx.cwd.join("unexpected").exists());
}

#[cfg(target_os = "macos")]
#[tokio::test(flavor = "current_thread")]
async fn computer_requires_the_main_session_outside_plan_mode_and_vision() {
    let mut agent = idle_agent("computer-access", Controls::default(), Rc::new(|_| {}));
    let call = computer();
    let args = parse_args(&call).unwrap();
    for (depth, peer, plan, images, reason) in [
        (1, false, false, true, "main session"),
        (0, true, false, true, "main session"),
        (0, false, true, true, "Plan mode"),
        (0, false, false, false, "images"),
    ] {
        agent.depth = depth;
        Rc::make_mut(&mut agent.settings).peer_task = peer;
        agent.controls.plan.set(plan);
        agent.ctx.images.set(images);
        let output = agent.dispatch(&call, &args).await;
        assert!(
            output.is_error && output.text.contains(reason),
            "{}",
            output.text
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn only_the_next_request_sees_the_screen_and_other_images_stay() {
    let (url, bodies) = recording_stub(vec![ok(&sse("Anything else?", "stop")); 4]).await;
    let mut agent = idle_agent("computer-screen", Controls::default(), Rc::new(|_| {}));
    let client = Rc::get_mut(&mut agent.client).unwrap();
    client.model.base_url = url;
    client.model.capabilities.image_in = true;
    agent.ctx.images.set(true);
    agent
        .push(json!({"role":"system", "content":"sys"}))
        .unwrap();
    agent
        .push(json!({"role":"user", "content":"look"}))
        .unwrap();
    let pasted = "data:image/png;base64,AAAA";
    agent
        .push_images(&[Image {
            label: "paste".into(),
            url: pasted.into(),
        }])
        .unwrap();
    let screens = ["data:image/png;base64,BBBB", "data:image/png;base64,CCCC"];
    for (i, url) in screens.iter().enumerate() {
        let mut batch = dispatch::Batch::default();
        let mut output = tools::Output::ok("Captured.");
        output.image = Some(url.to_string());
        batch.take_screen(&computer(), &mut output);
        assert!(output.image.is_none());
        agent
            .finish_call(&i.to_string(), &computer(), output, Duration::ZERO, None)
            .unwrap();
        let history = agent.messages.clone();
        let reply = agent.request(batch.screen).await.unwrap();
        assert!(Rc::ptr_eq(&history, &agent.messages));
        agent.record_reply(&reply).unwrap();
    }
    assert!(agent.repeat_block(&computer()).is_none());
    agent.run("next turn", &[]).await.unwrap();
    agent.compact(None).await.unwrap();
    let bodies = bodies.lock().unwrap();
    assert_eq!(bodies.len(), 4);
    let log = std::fs::read_to_string(&agent.session.log_path).unwrap();
    for (i, url) in screens.iter().enumerate() {
        assert!(!log.contains(url));
        for (j, body) in bodies.iter().enumerate() {
            assert_eq!(body.matches(url).count(), usize::from(i == j));
        }
    }
    assert!(bodies[..3].iter().all(|body| body.contains(pasted)));
    assert!(log.contains(pasted));
}

#[cfg(target_os = "macos")]
#[tokio::test(flavor = "current_thread")]
async fn computer_grants_are_scoped_to_user_turns() {
    let mut agent = idle_agent("computer-grants", Controls::default(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.base_url =
        stub_replies(vec![sse("Anything else?", "stop"); 6]).await;
    agent
        .push(json!({"role":"system", "content":"sys"}))
        .unwrap();
    let id = "com.example.Editor";
    agent.computer_use("once com.example.Editor");
    for invalid in ["once", "once bad/id", "off extra", "once a b"] {
        assert!(agent.computer_use(invalid).contains("Usage"));
    }
    agent.wake().await.unwrap();
    assert!(!agent.messages.iter().any(|m| m.to_string().contains(id)));
    let status = agent.computer_use("");
    assert!(status.contains(id) && status.contains("next task") && status.contains("Usage"));
    for (command, enabled) in [
        ("", true),
        ("", false),
        (id, true),
        ("", true),
        ("off", false),
    ] {
        agent.computer_use(command);
        let start = agent.messages.len();
        agent.run("look", &[]).await.unwrap();
        let reminded = agent.messages[start..]
            .iter()
            .any(|m| m["role"] == "user" && m["content"].as_str().is_some_and(|s| s.contains(id)));
        assert_eq!(reminded, enabled);
        assert!(agent.computer.active.upgrade().is_none());
    }
}

#[cfg(target_os = "macos")]
#[tokio::test(flavor = "current_thread")]
async fn cancelling_a_prompt_revokes_its_computer_grant() {
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut agent = idle_agent("computer-cancel", Controls::default(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.base_url =
        format!("http://{}", silent.local_addr().unwrap());
    agent
        .push(json!({"role":"system", "content":"sys"}))
        .unwrap();
    agent.computer_use("once com.example.Editor");
    tokio::select! {
        _ = agent.run("look", &[]) => panic!("the stub never answers"),
        result = silent.accept() => { result.unwrap(); }
    }
    assert!(agent.retract().unwrap());
    assert!(
        !agent
            .messages
            .iter()
            .any(|m| m.to_string().contains("com.example.Editor"))
    );
    assert!(agent.computer_use("").starts_with("Computer use: off"));
    agent.ctx.images.set(true);
    let output = agent
        .dispatch(&computer(), &json!({"action":"invalid"}))
        .await;
    assert!(output.is_error && output.text.contains("disabled"));
}

#[test]
fn a_regular_tool_image_is_not_a_screen() {
    let mut batch = dispatch::Batch::default();
    let mut output = tools::Output::ok("read");
    output.image = Some("image".into());
    batch.take_screen(&call("{}"), &mut output);
    assert!(batch.screen.is_none());
    assert_eq!(output.image.as_deref(), Some("image"));
}
