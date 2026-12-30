use super::*;

fn skydive() -> ToolCall {
    ToolCall {
        name: "skydive".into(),
        ..call(r#"{"action":"invalid"}"#)
    }
}

#[tokio::test(flavor = "current_thread")]
async fn skydive_rejects_the_whole_batch_before_any_call_runs() {
    let mut agent = idle_agent("skydive-batch", Controls::default(), Rc::new(|_| {}));
    let write = ToolCall {
        name: "write".into(),
        ..call(r#"{"path":"unexpected","content":"ran"}"#)
    };
    for combo in [
        [write.clone(), skydive()],
        [skydive(), write],
        [skydive(), skydive()],
    ] {
        let calls = combo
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

#[tokio::test(flavor = "current_thread")]
async fn skydive_requires_the_main_session_outside_plan_mode_and_vision() {
    let mut agent = idle_agent("skydive-access", Controls::default(), Rc::new(|_| {}));
    let call = skydive();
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
    let mut agent = idle_agent("skydive-screen", Controls::default(), Rc::new(|_| {}));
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
        batch.take_screen(&skydive(), &mut output);
        assert!(output.image.is_none());
        agent
            .finish_stored_call(&i.to_string(), &skydive(), output, Duration::ZERO, &batch)
            .unwrap();
        let history = agent.messages.clone();
        let reply = agent.request(batch.screen).await.unwrap();
        assert!(Rc::ptr_eq(&history, &agent.messages));
        agent.record_reply(&reply).unwrap();
    }
    assert!(agent.repeat_block(&skydive()).is_none());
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

fn vision(alias: &str, url: &str) -> Client {
    let mut client = test_client_at(alias, url);
    client.model.model = alias.into();
    client.model.capabilities.image_in = true;
    client
}

#[tokio::test(flavor = "current_thread")]
async fn skydive_failures_never_switch_models_or_send_a_screen_to_the_backup() {
    let denied = "HTTP/1.1 401 Unauthorized\r\nconnection: close\r\n\r\nnope";
    let (main, sent) = recording_stub(vec![denied.into(); 4]).await;
    let (backup, received) = recording_stub(vec![ok(&sse("Backup.", "stop"))]).await;
    let mut agent = idle_agent("skydive-backup", Controls::default(), Rc::new(|_| {}));
    agent.switch_model(vision("chosen", &main)).unwrap();
    agent.set_backup(vision("backup", &backup));
    agent
        .push(json!({"role":"user", "content":"look"}))
        .unwrap();

    let screen = "data:image/png;base64,BBBB";
    for (grant, image) in [
        (Some(1), Some(screen)),
        (Some(1), None),
        (None, Some(screen)),
    ] {
        agent.controls.skydive.set(grant);
        let error = agent.request(image.map(String::from)).await.unwrap_err();
        assert_eq!(
            error.downcast_ref::<ProviderError>().unwrap().status,
            Some(401)
        );
        assert_eq!(agent.model_alias(), "chosen");
        assert_eq!(agent.backup_alias(), Some("backup"));
        assert!(received.lock().unwrap().is_empty());
    }
    assert_eq!(agent.request(None).await.unwrap().text, "Backup.");
    assert_eq!(agent.model_alias(), "backup");
    let sent = sent.lock().unwrap();
    assert_eq!(sent.len(), 4);
    assert!(sent[0].contains(screen));
    let received = received.lock().unwrap();
    assert_eq!(received.len(), 1);
    assert!(!received[0].contains(screen));
}

#[tokio::test(flavor = "current_thread")]
async fn a_provider_echoing_a_screen_cannot_put_it_in_retries_or_the_next_prompt() {
    let screen = "data:image/png;base64,BBBB";
    let (main, sent) = recording_stub(vec![
        format!("HTTP/1.1 422 Unprocessable Entity\r\nconnection: close\r\n\r\n{screen}"),
        format!("HTTP/1.1 401 Unauthorized\r\nconnection: close\r\n\r\n{screen}"),
        ok(&sse("Finished.", "stop")),
    ])
    .await;
    let mut agent = idle_agent("skydive-echo", Controls::default(), Rc::new(|_| {}));
    agent.switch_model(vision("chosen", &main)).unwrap();
    agent
        .push(json!({"role":"system", "content":"sys"}))
        .unwrap();
    agent
        .push(json!({"role":"user", "content":"look"}))
        .unwrap();
    agent.controls.skydive.set(Some(1));
    let error = agent.request(Some(screen.into())).await.unwrap_err();
    let provider = error.downcast_ref::<ProviderError>().unwrap();
    assert_eq!(provider.status, Some(401));
    assert_eq!(provider.attempts, 2);
    agent.recover_failed(&error.to_string()).unwrap();
    agent.run("continue", &[]).await.unwrap();
    let sent = sent.lock().unwrap();
    assert_eq!(sent.len(), 3);
    assert!(sent[0].contains(screen));
    assert!(!sent[2].contains(screen));
    let log = std::fs::read_to_string(&agent.session.log_path).unwrap();
    assert!(!log.contains(screen));
}

#[tokio::test(flavor = "current_thread")]
async fn the_panel_follows_model_changes_and_pauses_automatic_plans_and_reviews() {
    let mut replies = vec![ok(&sse("Finished.", "stop")); 3];
    replies.push(ok(&sse(&"An ordinary answer. ".repeat(12), "stop")));
    let (main, sent) = recording_stub(replies).await;
    let (advisor, asked) = recording_stub(vec![
        ok(&sse("Check the work.", "stop")),
        ok(&sse("DONE", "stop")),
    ])
    .await;
    let mut agent = idle_agent("skydive-model", Controls::default(), Rc::new(|_| {}));
    agent
        .push(json!({"role":"system", "content":"sys"}))
        .unwrap();
    Rc::make_mut(&mut agent.settings).orchestrator = true;
    agent.set_advisor(vision("advisor", &advisor));
    agent.switch_model(vision("first", &main)).unwrap();
    agent.controls.skydive.set(Some(1));
    agent.run("look", &[]).await.unwrap();
    assert!(asked.lock().unwrap().is_empty());
    agent.switch_model(vision("second", &main)).unwrap();
    agent.run("look again", &[]).await.unwrap();
    let screen = "data:image/png;base64,BBBB";
    agent.request(Some(screen.into())).await.unwrap();
    assert!(asked.lock().unwrap().is_empty());

    agent.controls.skydive.set(None);
    agent.run("ordinary turn", &[]).await.unwrap();
    let sent = sent.lock().unwrap();
    let models: Vec<_> = sent
        .iter()
        .map(|body| serde_json::from_str::<Value>(body).unwrap()["model"].clone())
        .collect();
    assert_eq!(models, ["first", "second", "second", "second"]);
    assert!(sent[2].contains(screen));
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    assert!(
        asked
            .iter()
            .all(|body| body.contains("ordinary turn") && !body.contains(screen))
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_short_skydive_explanation_is_not_a_request_to_force_an_action() {
    let reason = "I can't submit a personal attestation for you.";
    let (url, sent) =
        recording_stub(vec![ok(&sse(reason, "stop")), ok(&sse("Again.", "stop"))]).await;
    let mut agent = idle_agent("skydive-explanation", Controls::default(), Rc::new(|_| {}));
    agent.switch_model(vision("chosen", &url)).unwrap();
    agent
        .push(json!({"role":"system", "content":"sys"}))
        .unwrap();
    agent.controls.skydive.set(Some(1));
    let (reply, _) = agent.run("submit this form", &[]).await.unwrap();
    assert_eq!(reply, reason);
    assert_eq!(agent.stats.tool_calls, 0);
    assert_eq!(sent.lock().unwrap().len(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn the_open_panel_grants_skydive_and_each_change_is_told_once() {
    let mut agent = idle_agent("skydive-grant", Controls::default(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.base_url =
        stub_replies(vec![sse("Anything else?", "stop"); 5]).await;
    agent
        .push(json!({"role":"system", "content":"sys"}))
        .unwrap();
    agent.ctx.images.set(true);
    let told = |agent: &Agent, note: &str| {
        agent
            .messages
            .iter()
            .filter(|m| m["content"] == note)
            .count()
    };
    for (host, on, off, reason) in [
        (None, 0, 0, "Skydive is off"),
        (Some(1), 1, 0, "Take a screenshot first"),
        (Some(1), 1, 0, "Take a screenshot first"),
        (None, 1, 1, "Skydive is off"),
        (Some(1), 2, 1, "Take a screenshot first"),
    ] {
        agent.controls.skydive.set(host);
        agent.run("look", &[]).await.unwrap();
        assert_eq!(told(&agent, crate::agent::skydive::ON), on);
        assert_eq!(told(&agent, crate::agent::skydive::OFF), off);
        assert_eq!(
            crate::agent::skydive::last_skydive_state(&agent.messages),
            host.is_some()
        );
        let output = agent.dispatch(&skydive(), &json!({"action":"click"})).await;
        assert!(
            output.is_error && output.text.contains(reason),
            "{}",
            output.text
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_repeated_action_only_stalls_when_the_screen_repeats() {
    let call = skydive();
    for changing in [true, false] {
        let mut agent = idle_agent("skydive-repeat", Controls::default(), Rc::new(|_| {}));
        for i in 1..=dispatch::REPEAT_STOP {
            let mut batch = dispatch::Batch::default();
            let mut output = tools::Output::ok("Window captured.");
            output.image = Some(format!("frame:{}", if changing { i } else { 1 }));
            batch.take_screen(&call, &mut output);
            let stopped = agent
                .finish_stored_call(&i.to_string(), &call, output, Duration::ZERO, &batch)
                .unwrap();
            assert_eq!(stopped, !changing && i == dispatch::REPEAT_STOP);
        }
        assert!(
            !std::fs::read_to_string(&agent.session.log_path)
                .unwrap()
                .contains("frame:")
        );
    }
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
