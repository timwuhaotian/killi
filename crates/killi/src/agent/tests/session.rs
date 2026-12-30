use super::*;

#[test]
fn a_new_agent_starts_without_a_backup() {
    let agent = idle_agent("backup-none", Controls::default(), Rc::new(|_| {}));
    assert_eq!(
        agent.backup_alias(),
        None,
        "an agent starts without one; Setup gives the config's"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_rate_limited_primary_switches_to_the_backup() {
    let primary = rate_limited_stub(10, "slow down").await;
    let backup = answering_stub("from backup").await;
    let mut agent = idle_agent("backup-switch", Controls::default(), Rc::new(|_| {}));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent
        .push(json!({"role": "user", "content": "hi"}))
        .unwrap();
    agent.client = Rc::new(test_client_at("primary", &primary));
    agent.set_backup(test_client_at("backup", &backup));

    let reply = agent.request(None).await.unwrap();
    assert_eq!(reply.text, "from backup");
    assert_eq!(
        agent.model_alias(),
        "backup",
        "the backup became the running model"
    );
    assert_eq!(
        agent.backup_alias(),
        None,
        "the backup was consumed by the switch"
    );
}

async fn request_with_backup(name: &str, primary: Option<Vec<String>>) -> (Agent, Result<Reply>) {
    let primary = match primary {
        Some(replies) => serve_raw(replies).await,
        None => {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            format!("http://{}", listener.local_addr().unwrap())
        }
    };
    let backup = answering_stub("from backup").await;
    let mut agent = idle_agent(name, Controls::default(), Rc::new(|_| {}));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent
        .push(json!({"role": "user", "content": "hi"}))
        .unwrap();
    agent.client = Rc::new(test_client_at("primary", &primary));
    agent.set_backup(test_client_at("backup", &backup));
    let result = agent.request(None).await;
    (agent, result)
}

fn failing(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\nretry-after: 0\r\nconnection: close\r\n\r\n{body}"
    )
}

#[tokio::test(flavor = "current_thread")]
async fn a_server_error_primary_switches_to_the_backup() {
    let down = failing(
        "503 Service Unavailable",
        "{\"error\":{\"message\":\"overloaded\"}}",
    );
    let (agent, reply) = request_with_backup("backup-5xx", Some(vec![down; 10])).await;
    assert_eq!(reply.unwrap().text, "from backup");
    assert_eq!(agent.model_alias(), "backup");
}

#[tokio::test(flavor = "current_thread")]
async fn a_spent_quota_switches_to_the_backup() {
    let spent = failing(
        "429 Too Many Requests",
        "{\"error\":{\"message\":\"usage limit reached\"}}",
    );

    let (agent, reply) = request_with_backup("backup-quota", Some(vec![spent; 2])).await;
    assert_eq!(reply.unwrap().text, "from backup");
    assert_eq!(agent.model_alias(), "backup");
}

#[tokio::test(flavor = "current_thread")]
async fn an_unreachable_primary_switches_to_the_backup() {
    let (agent, reply) = request_with_backup("backup-refused", None).await;
    assert_eq!(reply.unwrap().text, "from backup");
    assert_eq!(agent.model_alias(), "backup");
}

#[tokio::test(flavor = "current_thread")]
async fn a_rejected_key_spent_credit_or_an_unknown_model_switches_to_the_backup() {
    for (name, status, message) in [
        ("backup-401", "401 Unauthorized", "nope"),
        ("backup-404", "404 Not Found", "nope"),
        (
            "backup-400-model",
            "400 Bad Request",
            "model gpt-9 not found",
        ),
        (
            "backup-400-credit",
            "400 Bad Request",
            "Your credit balance is too low to access the API",
        ),
        ("backup-403-balance", "403 Forbidden", "余额不足"),
        (
            "backup-400-signature",
            "400 Bad Request",
            "messages.1.content.0: Invalid `signature` in `thinking` block",
        ),
    ] {
        let rejected = failing(
            status,
            &format!("{{\"error\":{{\"message\":\"{message}\"}}}}"),
        );
        let (agent, reply) = request_with_backup(name, Some(vec![rejected])).await;
        assert_eq!(reply.unwrap().text, "from backup", "{status}");
        assert_eq!(agent.model_alias(), "backup", "{status}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_malformed_request_is_resent_once_and_keeps_the_primary_and_the_backup() {
    let filtered = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{}",
        sse("partial", "content_filter")
    );

    for (name, reply, kind, attempts) in [
        (
            "keep-400",
            failing(
                "400 Bad Request",
                "{\"error\":{\"message\":\"roles must alternate\"}}",
            ),
            ErrorKind::Invalid,
            2,
        ),
        (
            "keep-422",
            failing(
                "422 Unprocessable Entity",
                "{\"error\":{\"message\":\"bad schema\"}}",
            ),
            ErrorKind::Invalid,
            2,
        ),
        ("keep-refusal", filtered, ErrorKind::Refused, 1),
    ] {
        let sent = match attempts {
            2 => vec![reply.clone(), reply.clone()],
            _ => vec![reply.clone()],
        };
        let (agent, result) = request_with_backup(name, Some(sent)).await;
        let error = result.unwrap_err();
        let provider = error.downcast_ref::<ProviderError>().unwrap();
        assert_eq!(provider.kind, kind, "{name}");
        assert_eq!(provider.attempts, attempts, "{name}");
        assert_eq!(agent.model_alias(), "primary", "{name}");
        assert_eq!(agent.backup_alias(), Some("backup"), "{name}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_structural_400_is_resent_once_and_the_turn_goes_on() {
    let rejected = failing(
        "400 Bad Request",
        "{\"error\":{\"message\":\"messages: roles must alternate\"}}",
    );
    let answer = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{}",
        sse("fixed", "stop")
    );
    let (agent, result) = request_with_backup("resend-fixed", Some(vec![rejected, answer])).await;
    assert_eq!(result.unwrap().text, "fixed");
    assert_eq!(agent.model_alias(), "primary");
    assert_eq!(agent.backup_alias(), Some("backup"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_call_cut_off_at_the_output_limit_says_so() {
    let cut = "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"a\",\"function\":{\"name\":\"read\",\"arguments\":\"{\\\"path\\\":\\\"src/ma\"}}]}}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n\ndata: [DONE]\n\n";
    let url = stub_replies(vec![cut.to_string(), sse("done", "stop")]).await;
    let mut agent = idle_agent("cut-call", Controls::default(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.base_url = url;
    let (text, _) = agent.run("read it", &[]).await.unwrap();
    assert_eq!(text, "done");
    let call = agent
        .messages
        .iter()
        .find_map(|m| m["tool_calls"][0]["function"]["arguments"].as_str())
        .unwrap();
    assert_eq!(call, r#"{"path":"src/ma"#, "kept as streamed");
    let result = agent
        .messages
        .iter()
        .find(|m| m["role"] == "tool")
        .and_then(|m| m["content"].as_str())
        .unwrap();
    assert!(result.contains("output token limit"), "{result}");
    assert!(result.contains("src/ma"), "{result}");
}

#[test]
fn a_compacted_session_is_not_discarded() {
    let summary = format!(
        "{} to save space.</system-reminder>\n\nThe work so far.",
        crate::session::COMPACTED_MARK
    );
    let mut agent = idle_agent("discard-compacted", Controls::default(), Rc::new(|_| {}));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent
        .push(json!({"role": "user", "content": summary}))
        .unwrap();
    agent.discard_if_unused();
    assert!(
        agent.session.log_path.exists(),
        "a summary stands for what was said before it"
    );

    let mut agent = idle_agent("discard-reminded", Controls::default(), Rc::new(|_| {}));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent
        .push(
            json!({"role": "user", "content": "<system-reminder>note</system-reminder>\n\nhello"}),
        )
        .unwrap();
    agent.discard_if_unused();
    assert!(
        agent.session.log_path.exists(),
        "a prompt behind a reminder is still a prompt"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn an_overflow_keeps_the_primary_and_the_backup() {
    let long = failing(
        "400 Bad Request",
        "{\"error\":{\"message\":\"maximum context length exceeded\"}}",
    );
    let (agent, reply) = request_with_backup("backup-overflow", Some(vec![long])).await;
    assert!(reply.is_err());
    assert_eq!(agent.model_alias(), "primary");
    assert_eq!(agent.backup_alias(), Some("backup"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_rate_limited_primary_without_a_backup_fails_as_before() {
    let primary = rate_limited_stub(10, "slow down").await;
    let mut agent = idle_agent("backup-absent", Controls::default(), Rc::new(|_| {}));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent
        .push(json!({"role": "user", "content": "hi"}))
        .unwrap();
    agent.client = Rc::new(test_client_at("primary", &primary));

    let error = agent.request(None).await.unwrap_err();
    assert_eq!(
        error.downcast_ref::<ProviderError>().map(|p| p.kind),
        Some(ErrorKind::RateLimited)
    );
    assert_eq!(agent.model_alias(), "primary");
}

#[tokio::test(flavor = "current_thread")]
async fn retries_are_recorded_in_the_session_log() {
    let limited = failing(
        "429 Too Many Requests",
        "{\"error\":{\"message\":\"slow down\"}}",
    );
    let good = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{}",
        sse("done", "stop")
    );
    let url = serve_raw(vec![limited, good]).await;
    let mut agent = idle_agent("retry-log", Controls::default(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.base_url = url;
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent
        .push(json!({"role": "user", "content": "hi"}))
        .unwrap();

    let reply = agent.request(None).await.unwrap();
    assert_eq!(reply.text, "done");
    let log = std::fs::read_to_string(&agent.session.log_path).unwrap();
    assert!(log.contains("\"type\":\"retry\""), "{log}");
    assert!(log.contains("\"attempt\":1"), "{log}");
    assert!(log.contains("\"wait_ms\":0"), "{log}");
    assert!(log.contains("slow down"), "{log}");
    assert!(
        !log.contains("\"type\":\"abort\""),
        "a settled request is no abort: {log}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_request_dropped_before_it_settles_leaves_an_abort_in_the_log() {
    let mut agent = unanswered_agent("abort-log", "push changes").await;
    let log = std::fs::read_to_string(&agent.session.log_path).unwrap();
    let abort: Value = log
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|entry| entry["type"] == "abort")
        .unwrap_or_else(|| panic!("no abort entry: {log}"));
    assert!(abort["ms"].as_u64().unwrap() >= 100, "{abort}");
    assert!(abort["first_token_ms"].is_null(), "no token came: {abort}");
    assert!(
        agent.retract().unwrap(),
        "the prompt can still be taken back"
    );
    let log = std::fs::read_to_string(&agent.session.log_path).unwrap();
    assert!(
        log.trim_end().ends_with('}'),
        "the log still appends whole lines"
    );
}

#[test]
fn subagents_forks_and_tasks_share_the_sessions_cache_key() {
    let controls = Controls::default();
    let mut parent = idle_agent("cache-key", controls.clone(), Rc::new(|_| {}));
    parent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    parent.share();
    assert_eq!(parent.cache_key, parent.session.id);
    let fresh = parent
        .subagent("fresh", None, false, &Default::default())
        .unwrap();
    assert!(
        fresh.session.id.starts_with("agent-"),
        "{}",
        fresh.session.id
    );
    assert_eq!(
        fresh.cache_key, parent.cache_key,
        "its requests open with the session's prefix"
    );
    let fork = parent
        .subagent("fork", None, true, &Default::default())
        .unwrap();
    assert_eq!(
        fork.cache_key, parent.cache_key,
        "a fork opens with the parent's history"
    );
    let task = task_agent(&controls.aside.borrow(), None, Rc::new(|_| {}), 1).unwrap();
    assert_eq!(task.cache_key, parent.cache_key);
}

#[tokio::test(flavor = "current_thread")]
async fn a_request_dropped_during_a_retry_backoff_logs_the_retry_then_the_abort() {
    let limited = "HTTP/1.1 429 Too Many Requests\r\ncontent-type: application/json\r\nretry-after: 30\r\nconnection: close\r\n\r\n{\"error\":{\"message\":\"slow down\"}}".to_string();
    let url = serve_raw(vec![limited]).await;
    let mut agent = idle_agent("abort-retry", Controls::default(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.base_url = url;
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent
        .push(json!({"role": "user", "content": "hi"}))
        .unwrap();
    tokio::select! {
        _ = agent.request(None) => panic!("the backoff outlasts the test"),
        () = tokio::time::sleep(Duration::from_millis(500)) => {}
    }
    let log = std::fs::read_to_string(&agent.session.log_path).unwrap();
    let kinds: Vec<String> = log
        .lines()
        .map(|line| {
            serde_json::from_str::<Value>(line).unwrap()["type"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .filter(|kind| kind == "retry" || kind == "abort")
        .collect();
    assert_eq!(kinds, ["retry", "abort"], "{log}");
    assert!(log.contains("\"wait_ms\":30000"), "{log}");
}

#[test]
fn a_log_with_an_abort_resumes_without_skipping_a_line() {
    let dir = crate::test_temp::TempDir::new("killi-resume-abort");
    let log = dir.join("session.jsonl");
    let lines = [
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}).to_string(),
        json!({"type": "message", "message": {"role": "user", "content": "hi"}}).to_string(),
        json!({"type": "abort", "ms": 4000, "first_token_ms": null}).to_string(),
    ];
    std::fs::write(&log, lines.join("\n") + "\n").unwrap();
    let (_locked, report) = Session::resume(&log).unwrap();
    assert_eq!(report.skipped, 0);
    assert_eq!(report.loaded.messages.len(), 2);
}

#[tokio::test(flavor = "current_thread")]
async fn compaction_restores_a_childs_delegation_reminder() {
    let url = answering_stub_times("summary", 1).await;
    let mut parent = idle_agent(
        "child-compact-reminder",
        Controls::default(),
        Rc::new(|_| {}),
    );
    parent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    parent.client = Rc::new(test_client_at("primary", &url));
    let mut child = parent
        .subagent("child", None, true, &Default::default())
        .unwrap();
    child
        .push(json!({"role": "user", "content": "task"}))
        .unwrap();
    child.compact(None).await.unwrap();
    assert_eq!(
        child.messages.last().unwrap()["content"],
        super::super::subagent::CHILD_REMINDER
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_rate_limited_swarm_member_finishes_its_work_on_the_backup() {
    let primary = rate_limited_stub(30, "slow down").await;
    let backup = answering_stub_times("from backup", 4).await;
    let mut agent = idle_agent("swarm-backup", Controls::default(), Rc::new(|_| {}));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent.client = Rc::new(test_client_at("primary", &primary));
    agent.set_backup(test_client_at("backup", &backup));

    let call = ToolCall {
        extra_content: None,
        id: "s1".into(),
        name: "agent_swarm".into(),
        arguments: json!({"prompt_template": "Do {{item}}.", "items": ["a", "b"]}).to_string(),
    };
    let output = agent.run_swarm("s1", &call).await;
    assert!(!output.is_error, "{}", output.text);
    assert!(
        output.text.contains("<summary>completed: 2</summary>"),
        "{}",
        output.text
    );
    assert_eq!(
        output.text.matches("from backup").count(),
        2,
        "every member kept its work: {}",
        output.text
    );
    assert_eq!(
        agent.model_alias(),
        "primary",
        "the session stays on its own model"
    );
    assert_eq!(
        agent.backup_alias(),
        Some("backup"),
        "the session keeps its backup for the next rate limit"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_limited_swarm_stops_instead_of_running_every_item_into_the_same_limit() {
    for (name, body, why) in [
        ("swarm-limited", "slow down", "is rate-limiting requests"),
        ("swarm-quota", "usage limit reached", "has spent its quota"),
    ] {
        let primary = rate_limited_stub(10, body).await;
        let controls = Controls {
            interactive: true,
            ..Controls::default()
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        controls.background.borrow_mut().attach(tx);
        let mut agent = idle_agent(name, controls, Rc::new(|_| {}));
        agent
            .push(json!({"role": "system", "content": "sys"}))
            .unwrap();
        agent.client = Rc::new(test_client_at("primary", &primary));

        let call = ToolCall {
            extra_content: None,
            id: "s1".into(),
            name: "agent_swarm".into(),
            arguments: json!({"prompt_template": "Do {{item}}.", "items": ["a", "b", "c"]})
                .to_string(),
        };
        let output = agent.run_swarm("s1", &call).await;
        assert!(output.is_error, "{name}: {}", output.text);
        assert!(
            output
                .text
                .contains("<summary>completed: 0, failed: 3</summary>"),
            "{name}: {}",
            output.text
        );
        assert!(output.text.contains(body), "{name}: {}", output.text);
        assert!(
            output.text.contains(&format!(
                "Not run: the provider {why} (subagent #1 failed on it)"
            )),
            "{name}: {}",
            output.text
        );
        assert!(
            output
                .text
                .contains("Run the remaining work again once it clears"),
            "{name}: {}",
            output.text
        );
        assert_eq!(
            output.text.matches("Partial log:").count(),
            1,
            "only the member that ran has a log: {}",
            output.text
        );
        assert!(agent.has_paused_swarm());
        let backup = answering_stub_times("done", 3).await;
        agent.client = Rc::new(test_client_at("backup", &backup));
        let id = agent.resume_swarm().unwrap();
        assert_eq!(rx.try_recv().unwrap().await, id);
        assert!(!agent.has_paused_swarm());
        let registry = agent.controls.background.borrow();
        let (report, failed) = registry.tasks[&id].report.as_ref().unwrap();
        assert!(!failed && report.contains("completed: 3"), "{report}");
    }
}

#[test]
fn compaction_estimates_only_the_appended_suffix_and_reserves_output() {
    let mut agent = idle_agent("compaction-estimate", Controls::default(), Rc::new(|_| {}));
    agent.settings = Rc::new(Settings {
        compact_at: Some(crate::config::CompactAt::Tokens(10_000)),
        ..Settings::default()
    });
    Rc::get_mut(&mut agent.client).unwrap().model.max_output = Some(1_000);
    agent.stats.context = 9_000;
    assert!(
        !agent.compaction_due(),
        "the exact input-plus-output boundary is still allowed"
    );
    agent.stats.context = 9_001;
    assert!(
        agent.compaction_due(),
        "the output reserve counts before the next request"
    );

    agent.stats.context = 100;
    agent
        .push(json!({"role": "user", "content": "old ".repeat(20_000)}))
        .unwrap();
    agent.accounted_messages = agent.messages.len();
    assert!(
        !agent.compaction_due(),
        "the fixed prefix is not estimated a second time"
    );
    agent
        .push(json!({"role": "user", "content": "new ".repeat(5_000)}))
        .unwrap();
    assert!(
        agent.compaction_due(),
        "the unbilled appended suffix counts conservatively"
    );
}

#[test]
fn compaction_aims_at_seventy_percent_of_the_window_by_default() {
    let mut agent = idle_agent("compaction-window", Controls::default(), Rc::new(|_| {}));
    let client = Rc::get_mut(&mut agent.client).unwrap();
    client.model.context_window = Some(1_000_000);
    client.model.max_output = Some(128_000);
    agent.accounted_messages = agent.messages.len();

    agent.stats.context = 572_000;
    assert!(!agent.compaction_due(), "the boundary is still allowed");
    agent.stats.context = 572_001;
    assert!(
        agent.compaction_due(),
        "the capped reserve counts before the next request"
    );
}

#[test]
fn an_explicit_compact_at_overrides_the_window_share_and_zero_disables() {
    let mut agent = idle_agent("compaction-explicit", Controls::default(), Rc::new(|_| {}));
    let client = Rc::get_mut(&mut agent.client).unwrap();
    client.model.context_window = Some(1_000_000);
    client.model.max_output = Some(128_000);
    agent.accounted_messages = agent.messages.len();
    agent.stats.context = 8_000;
    assert!(
        !agent.compaction_due(),
        "without a setting the window share applies"
    );
    agent.settings = Rc::new(Settings {
        compact_at: Some(crate::config::CompactAt::Tokens(10_000)),
        ..Settings::default()
    });

    agent.stats.context = 7_500;
    assert!(!agent.compaction_due());
    agent.stats.context = 7_501;
    assert!(
        agent.compaction_due(),
        "the explicit limit wins over the window share"
    );
    agent.settings = Rc::new(Settings {
        compact_at: Some(crate::config::CompactAt::Tokens(0)),
        ..Settings::default()
    });
    agent.stats.context = 900_000;
    assert!(
        !agent.compaction_due(),
        "zero keeps proactive compaction off"
    );
}

#[test]
fn a_compact_at_percent_uses_the_current_window() {
    let mut agent = idle_agent("compaction-percent", Controls::default(), Rc::new(|_| {}));
    let client = Rc::get_mut(&mut agent.client).unwrap();
    client.model.context_window = Some(1_000_000);
    client.model.max_output = Some(128_000);
    agent.accounted_messages = agent.messages.len();
    agent.settings = Rc::new(Settings {
        compact_at: Some(crate::config::CompactAt::Percent(80)),
        ..Settings::default()
    });
    agent.stats.context = 672_000;
    assert!(
        !agent.compaction_due(),
        "80% of 1M less the 128k output reserve"
    );
    agent.stats.context = 672_001;
    assert!(agent.compaction_due());
    Rc::get_mut(&mut agent.client).unwrap().model.context_window = Some(200_000);
    agent.stats.context = 120_000;
    assert!(
        !agent.compaction_due(),
        "the same 80% follows the new window"
    );
    agent.stats.context = 120_001;
    assert!(agent.compaction_due());
    agent.settings = Rc::new(Settings {
        compact_at: Some(crate::config::CompactAt::Percent(90)),
        ..Settings::default()
    });
    agent.stats.context = 127_500;
    assert!(
        !agent.compaction_due(),
        "90% is capped at 85% of the window"
    );
    agent.stats.context = 127_501;
    assert!(agent.compaction_due());
}

#[test]
fn a_huge_window_does_not_overflow_the_percentage() {
    let mut agent = idle_agent(
        "compaction-huge-window",
        Controls::default(),
        Rc::new(|_| {}),
    );
    Rc::get_mut(&mut agent.client).unwrap().model.context_window = Some(u64::MAX);
    agent.accounted_messages = agent.messages.len();
    agent.settings = Rc::new(Settings {
        compact_at: Some(crate::config::CompactAt::Percent(80)),
        ..Settings::default()
    });
    assert_eq!(
        agent.compaction_pressure().unwrap().2,
        (u64::MAX as u128 * 80 / 100) as u64
    );
    agent.settings = Rc::new(Settings {
        compact_at: Some(crate::config::CompactAt::Percent(100)),
        ..Settings::default()
    });
    assert_eq!(
        agent.compaction_pressure().unwrap().2,
        (u64::MAX as u128 * 85 / 100) as u64
    );
    agent.settings = Rc::new(Settings::default());
    assert_eq!(
        agent.compaction_pressure().unwrap().2,
        (u64::MAX as u128 * 70 / 100) as u64
    );
}

#[test]
fn a_compact_at_percent_without_a_window_falls_back_to_a_fixed_limit() {
    let mut agent = idle_agent(
        "compaction-percent-unknown",
        Controls::default(),
        Rc::new(|_| {}),
    );
    Rc::get_mut(&mut agent.client).unwrap().model.max_output = None;
    agent.accounted_messages = agent.messages.len();
    agent.settings = Rc::new(Settings {
        compact_at: Some(crate::config::CompactAt::Percent(80)),
        ..Settings::default()
    });
    agent.stats.context = DEFAULT_COMPACT_AT - DEFAULT_OUTPUT_RESERVE;
    assert!(!agent.compaction_due());
    agent.stats.context += 1;
    assert!(agent.compaction_due());
    agent.settings = Rc::new(Settings {
        compact_at: Some(crate::config::CompactAt::Percent(0)),
        ..Settings::default()
    });
    agent.stats.context = 900_000;
    assert!(!agent.compaction_due(), "0% disables, like 0 tokens");
}

#[test]
fn an_unknown_window_falls_back_to_a_fixed_limit() {
    let mut agent = idle_agent("compaction-unknown", Controls::default(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.max_output = None;
    agent.accounted_messages = agent.messages.len();
    agent.stats.context = DEFAULT_COMPACT_AT - DEFAULT_OUTPUT_RESERVE;
    assert!(!agent.compaction_due());
    agent.stats.context += 1;
    assert!(
        agent.compaction_due(),
        "the default reserve applies without an output cap"
    );
}

#[test]
fn after_a_compaction_proactive_compaction_waits_for_real_growth() {
    let notices = Rc::new(RefCell::new(Vec::new()));
    let seen = notices.clone();
    let sink: Sink = Rc::new(move |event| {
        if let Event::Notice(text) = event {
            seen.borrow_mut().push(text);
        }
    });
    let mut agent = idle_agent("compaction-growth", Controls::default(), sink.clone());
    agent.settings = Rc::new(Settings {
        compact_at: Some(crate::config::CompactAt::Tokens(10_000)),
        ..Settings::default()
    });
    Rc::get_mut(&mut agent.client).unwrap().model.max_output = Some(1_000);
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent
        .push(json!({"role": "user", "content": "s".repeat(16_000)}))
        .unwrap();
    agent.after_compaction(10_000);
    assert!(
        notices.borrow().is_empty(),
        "the compacted history is under the limit"
    );
    agent.stats.context = 9_400;
    assert!(
        !agent.compaction_due(),
        "grown by less than a fifth of the limit since the compaction"
    );
    agent.stats.context = 10_600;
    assert!(
        agent.compaction_due(),
        "a fifth of the limit of growth compacts again"
    );

    let mut agent = idle_agent("compaction-cant-shrink", Controls::default(), sink);
    agent.settings = Rc::new(Settings {
        compact_at: Some(crate::config::CompactAt::Tokens(10_000)),
        ..Settings::default()
    });
    Rc::get_mut(&mut agent.client).unwrap().model.max_output = Some(1_000);
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent
        .push(json!({"role": "user", "content": "s".repeat(24_000)}))
        .unwrap();
    agent.after_compaction(10_000);
    assert_eq!(
        notices.borrow().len(),
        1,
        "a summary over the limit says so once"
    );
    assert!(
        notices.borrow()[0].contains("the system prompt and kept requests alone exceed compact_at"),
        "{}",
        notices.borrow()[0]
    );
    agent.stats.context = 11_000;
    assert!(
        !agent.compaction_due(),
        "a history the summary can't shrink doesn't compact before every step"
    );
}

#[test]
fn a_fork_accounts_its_inherited_history_once() {
    let mut agent = idle_agent("fork-estimate", Controls::default(), Rc::new(|_| {}));
    agent.settings = Rc::new(Settings {
        compact_at: Some(crate::config::CompactAt::Tokens(10_000)),
        ..Settings::default()
    });
    Rc::get_mut(&mut agent.client).unwrap().model.max_output = Some(1_000);
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent
        .push(json!({"role": "user", "content": "x".repeat(20_000)}))
        .unwrap();
    agent.stats.context = 5_000;
    agent.current_reply = agent.messages.len();
    let child = agent
        .subagent("fork", None, true, &Default::default())
        .unwrap();
    assert_eq!(child.stats.context, 5_000);
    assert_eq!(child.accounted_messages, child.messages.len());
    assert!(
        !child.compaction_due(),
        "the inherited history isn't estimated a second time on top of its billing"
    );
}

#[test]
fn switching_model_keeps_the_billed_size_as_the_estimate() {
    let mut agent = idle_agent("switch-estimate", Controls::default(), Rc::new(|_| {}));
    agent.settings = Rc::new(Settings {
        compact_at: Some(crate::config::CompactAt::Tokens(10_000)),
        ..Settings::default()
    });
    Rc::get_mut(&mut agent.client).unwrap().model.max_output = Some(1_000);
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent
        .push(json!({"role": "user", "content": "x".repeat(40_000)}))
        .unwrap();
    agent.stats.context = 8_000;
    agent.accounted_messages = agent.messages.len();
    assert!(
        !agent.compaction_due(),
        "under the old model's billing it fits"
    );
    agent.switch_model(agent.client()).unwrap();
    assert_eq!(
        (agent.stats.context, agent.accounted_messages),
        (8_000, agent.messages.len())
    );
    assert!(
        !agent.compaction_due(),
        "20,000 tokens by its characters, 8,000 as billed: the switch alone doesn't compact it"
    );

    let mut smaller = agent.client();
    smaller.model.context_window = Some(10_000);
    agent.switch_model(smaller).unwrap();
    assert!(
        agent.compaction_due(),
        "a model with a smaller window still compacts what no longer fits it"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn switching_model_updates_image_capability() {
    let mut agent = idle_agent("switch-images", Controls::default(), Rc::new(|_| {}));
    agent.ctx.images.set(true);
    std::fs::write(
        agent.ctx.cwd.join("pic.png"),
        [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x01, 0x02],
    )
    .unwrap();
    let args = json!({"path": "pic.png"});
    let before = dispatch_tool(&agent.ctx, "read", args.clone(), None).await;
    assert!(
        !before.is_error && before.image.is_some(),
        "{}",
        before.text
    );
    let mut client = agent.client();
    client.model.capabilities.image_in = false;
    agent.switch_model(client).unwrap();
    assert!(!agent.ctx.images.get());
    let after = dispatch_tool(&agent.ctx, "read", args, None).await;
    assert!(after.is_error, "{}", after.text);
    assert!(after.text.contains("can't see images"), "{}", after.text);
    assert!(after.image.is_none());
    std::fs::remove_file(agent.ctx.cwd.join("pic.png")).unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn a_rejected_image_is_stripped_once_and_the_turn_goes_on() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let replies = [
            "HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n{\"error\":{\"message\":\"the image is too large\"}}",
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"done\"}}]}\n\ndata: [DONE]\n\n",
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"done\"}}]}\n\ndata: [DONE]\n\n",
        ];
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
            let _ = socket.write_all(reply.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });
    let notices = Rc::new(RefCell::new(Vec::new()));
    let seen = notices.clone();
    let sink: Sink = Rc::new(move |event| {
        if let Event::Notice(text) = event {
            seen.borrow_mut().push(text);
        }
    });
    let mut agent = idle_agent("media-recovery", Controls::default(), sink);
    let client = Rc::get_mut(&mut agent.client).unwrap();
    client.model.base_url = url;
    client.model.capabilities.image_in = true;
    agent.ctx.images.set(true);
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    let images = vec![Image {
        label: "[Image #1]".into(),
        url: "data:image/png;base64,AAAA".into(),
    }];
    let (text, _) = agent.run("look", &images).await.unwrap();
    assert_eq!(text, "done");
    let flat = agent
        .messages
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!flat.contains("image_url"), "{flat}");
    assert!(flat.contains(IMAGE_OMITTED), "{flat}");
    assert!(
        notices
            .borrow()
            .iter()
            .any(|notice| notice.contains("placeholder")),
        "{:?}",
        notices.borrow()
    );
    let log = std::fs::read_to_string(&agent.session.log_path).unwrap();
    assert!(log.contains("\"media_rejected\""), "{log}");
    let loaded = crate::session::load(&agent.session.log_path).unwrap();
    assert!(
        loaded
            .messages
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n")
            .contains(IMAGE_OMITTED)
    );
}

#[test]
fn a_recorded_recap_loads_back_for_a_resume() {
    let mut agent = idle_agent("recap-record", Controls::default(), Rc::new(|_| {}));
    agent.record_recap("fixed it").unwrap();
    agent.record_recap("  ").unwrap();
    let log = std::fs::read_to_string(&agent.session.log_path).unwrap();
    assert!(log.contains("\"type\":\"recap\""), "{log}");
    assert!(log.contains("fixed it"), "{log}");
    assert_eq!(
        log.lines().count(),
        1,
        "an empty recap keeps nothing: {log}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn session_totals_survive_compaction_and_repeated_resumes_without_charging_the_run() {
    let dir = crate::test_temp::TempDir::new("killi-resume-usage");
    let log = dir.join("session.jsonl");
    let system = json!({"role": "system", "content": "sys"});
    let call = json!({"role": "assistant", "tool_calls": [{"id": "a"}]});
    let result = json!({"role": "tool", "tool_call_id": "a", "content": "ok"});
    let entries = [
        json!({"type": "message", "message": system}),
        json!({"type": "usage", "prompt": 100, "cached": null, "completion": 8, "reasoning": 3}),
        json!({"type": "message", "message": call}),
        json!({"type": "message", "message": result, "tool": {"name": "read", "ms": 1}}),
        json!({"type": "usage", "prompt": 200, "cached": 90, "completion": 7}),
        json!({"type": "compaction", "messages": [system, call, result]}),
        json!({"type": "compaction", "messages": [system]}),
        json!({"type": "advisor", "prompt": 20, "cached": 10, "completion": 5}),
    ];
    std::fs::write(
        &log,
        entries.iter().map(|e| format!("{e}\n")).collect::<String>(),
    )
    .unwrap();
    let reply = json!({
        "choices": [{"delta": {"content": "done"}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 40, "completion_tokens": 2}
    });
    let url = stub_replies(vec![format!("data: {reply}\n\ndata: [DONE]\n\n")]).await;
    let resume = || {
        let (session, report) = Session::resume(&log).unwrap();
        Agent::resume_reported(
            test_client_at("test", &url),
            None,
            &dir,
            session,
            report,
            Vec::new(),
            Settings::default(),
            Controls::default(),
            Rc::new(|_| {}),
        )
        .unwrap()
    };
    let mut agent = resume();
    assert_eq!((agent.stats.requests, agent.stats.tool_calls), (0, 0));
    assert_eq!(agent.stats.context, 0);
    let totals = agent.session_stats();
    assert_eq!((totals.requests, totals.tool_calls), (2, 1));
    assert_eq!((totals.usage.prompt, totals.usage.cached), (320, 100));
    assert_eq!((totals.usage.completion, totals.usage.reasoning), (20, 3));

    agent.request(None).await.unwrap();
    assert_eq!((agent.stats.requests, agent.stats.usage.prompt), (1, 40));
    assert_eq!(agent.stats.first_prompt, Some(40));
    let check = |stats: Stats| {
        assert_eq!((stats.requests, stats.tool_calls), (3, 1));
        assert_eq!((stats.usage.prompt, stats.usage.completion), (360, 22));
    };
    check(agent.session_stats());
    drop(agent);
    crate::test_temp::await_unlocked(&log);
    let reopened = resume();
    assert_eq!((reopened.stats.requests, reopened.stats.context), (0, 40));
    assert_eq!(reopened.stats.first_prompt, None);
    check(reopened.session_stats());
}

#[test]
fn a_resumed_session_keeps_the_plan_mode_it_ended_in_and_drops_the_queue() {
    let dir = crate::test_temp::TempDir::new("killi-resume-plan");
    let log = dir.join("session.jsonl");
    let lines = [
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}).to_string(),
        json!({"type": "message", "message": {"role": "user", "content": plan::ON}}).to_string(),
        json!({"type": "message", "message": {"role": "user", "content": "keep planning"}})
            .to_string(),
    ];
    std::fs::write(&log, lines.join("\n") + "\n").unwrap();
    let controls = Controls::default();
    controls
        .steer
        .borrow_mut()
        .push_back(("queued".into(), Vec::new()));
    let (locked, report) = Session::resume(&log).unwrap();
    let agent = Agent::resume_reported(
        test_client(),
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
    assert!(agent.plan_announced, "the log ended in plan mode");
    assert!(
        controls.steer.borrow().is_empty(),
        "resume drops another session's queued messages"
    );
    drop(agent);
    crate::test_temp::await_unlocked(&log);
    let off = [
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}).to_string(),
        json!({"type": "message", "message": {"role": "user", "content": plan::OFF}}).to_string(),
    ];
    std::fs::write(&log, off.join("\n") + "\n").unwrap();
    let (locked, report) = Session::resume(&log).unwrap();
    let agent = Agent::resume_reported(
        test_client(),
        None,
        &dir,
        locked,
        report,
        Vec::new(),
        Settings::default(),
        Controls::default(),
        Rc::new(|_| {}),
    )
    .unwrap();
    assert!(!agent.plan_announced, "the log ended out of plan mode");
}

#[tokio::test(flavor = "current_thread")]
async fn length_continuations_keep_every_part() {
    let url = stub_replies(vec![sse("part1", "length"), sse("part2", "stop")]).await;
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    let sink: Sink = Rc::new(move |event| match event {
        Event::Text(text) => seen.borrow_mut().push(text),
        Event::Settled => seen.borrow_mut().push("|settled|".into()),
        _ => {}
    });
    let mut agent = idle_agent("length-text", Controls::default(), sink);
    Rc::get_mut(&mut agent.client).unwrap().model.base_url = url;
    let (text, stop) = agent.run("go", &[]).await.unwrap();
    assert_eq!((text.as_str(), stop), ("part1part2", Stop::Completed));
    assert_eq!(
        events.borrow().concat(),
        "part1|settled|part2|settled|",
        "each recorded part is settled before the next streams, so `-p` keeps it on a retry"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn max_tokens_with_a_nonempty_report_is_not_a_successful_agent() {
    let url = stub_replies(vec![sse("partial report", "length"); 4]).await;
    let mut agent = idle_agent("agent-truncated", Controls::default(), Rc::new(|_| {}));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent.client = Rc::new(test_client_at("test", &url));
    let call = ToolCall {
        extra_content: None,
        id: "a1".into(),
        name: "agent".into(),
        arguments: json!({"prompt": "Do the work."}).to_string(),
    };
    let outputs = agent.run_subagents(&[("a1".into(), call)]).await;
    assert!(
        outputs[0].is_error,
        "truncated agent reported success: {}",
        outputs[0].text
    );
    assert!(outputs[0].text.contains("MaxTokens"), "{}", outputs[0].text);
    assert!(
        outputs[0].text.contains(&"partial report".repeat(4)),
        "{}",
        outputs[0].text
    );
}

#[tokio::test(flavor = "current_thread")]
async fn max_tokens_with_nonempty_reports_is_not_a_completed_swarm() {
    let url = stub_replies(vec![sse("partial report", "length"); 8]).await;
    let mut agent = idle_agent("swarm-truncated", Controls::default(), Rc::new(|_| {}));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent.client = Rc::new(test_client_at("test", &url));
    let call = ToolCall {
        extra_content: None,
        id: "s1".into(),
        name: "agent_swarm".into(),
        arguments: json!({"prompt_template": "Do {{item}}.", "items": ["a", "b"]}).to_string(),
    };
    let output = agent.run_swarm("s1", &call).await;
    assert!(
        output.is_error,
        "truncated swarm reported success: {}",
        output.text
    );
    assert!(
        output
            .text
            .contains("<summary>completed: 0, failed: 2</summary>"),
        "{}",
        output.text
    );
    assert_eq!(
        output.text.matches("outcome=\"failed\"").count(),
        2,
        "{}",
        output.text
    );
    assert_eq!(
        output.text.matches(&"partial report".repeat(4)).count(),
        2,
        "{}",
        output.text
    );
    assert_eq!(
        output.text.matches("MaxTokens").count(),
        2,
        "{}",
        output.text
    );
}

#[tokio::test(flavor = "current_thread")]
async fn four_length_replies_stop_at_max_tokens_with_text() {
    let url = stub_replies(vec![sse("partial report", "length"); 4]).await;
    let mut agent = idle_agent("max-tokens-report", Controls::default(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.base_url = url;
    let (text, stop) = agent.run("go", &[]).await.unwrap();
    assert_eq!(stop, Stop::MaxTokens);
    assert_eq!(text, "partial report".repeat(4));
}

#[tokio::test(flavor = "current_thread")]
async fn interrupted_parallel_agents_keep_finished_reports_on_recovery_and_resume() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        async fn request(socket: &mut tokio::net::TcpStream) -> String {
            let mut bytes = Vec::new();
            let mut buf = [0; 4096];
            loop {
                let n = socket.read(&mut buf).await.unwrap();
                assert_ne!(n, 0);
                bytes.extend_from_slice(&buf[..n]);
                if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&bytes[..end]).to_ascii_lowercase();
                    let length = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .unwrap()
                        .trim()
                        .parse::<usize>()
                        .unwrap();
                    if bytes.len() >= end + 4 + length {
                        break;
                    }
                }
            }
            String::from_utf8(bytes).unwrap()
        }
        let (mut first, _) = listener.accept().await.unwrap();
        let (mut second, _) = listener.accept().await.unwrap();
        let first_request = request(&mut first).await;
        let second_request = request(&mut second).await;
        let fast = if first_request.contains("second") {
            &mut first
        } else {
            assert!(second_request.contains("second"));
            &mut second
        };
        let reply = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{}",
            sse("finished report", "stop")
        );
        fast.write_all(reply.as_bytes()).await.unwrap();
        fast.shutdown().await.unwrap();
        std::future::pending::<()>().await;
    });
    let dir = crate::test_temp::TempDir::new("killi-agent-interrupt");
    let log = dir.join("session.jsonl");
    std::fs::write(&log, "").unwrap();
    let finished = Rc::new(RefCell::new(None));
    let seen = finished.clone();
    let sink: Sink = Rc::new(move |event| {
        if let Event::Sub { label, event, .. } = event
            && matches!(*event, Event::Finished { .. })
        {
            *seen.borrow_mut() = Some(label);
        }
    });
    let mut agent = Agent::assemble(
        test_client_at("test", &url),
        &dir,
        Vec::new(),
        Settings::default(),
        Controls::default(),
        sink,
        Session::open(&log).unwrap(),
    );
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent.push(json!({"role": "assistant", "tool_calls": [{"id": "prior"}, {"id": "a", "function": {"name": "agent"}}, {"id": "b", "function": {"name": "agent"}}]})).unwrap();
    agent
        .push(json!({"role": "tool", "tool_call_id": "prior", "content": "prior result"}))
        .unwrap();
    let calls: Vec<_> = [("a", "first"), ("b", "second")]
        .into_iter()
        .map(|(id, label)| {
            (
                id.to_string(),
                ToolCall {
                    id: id.into(),
                    name: "agent".into(),
                    arguments: json!({"description": label, "prompt": label}).to_string(),
                    extra_content: None,
                },
            )
        })
        .collect();
    {
        let future = agent.execute_calls(calls, false);
        tokio::pin!(future);
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                tokio::select! {
                    result = &mut future => panic!("batch unexpectedly completed: {result:?}"),
                    _ = tokio::task::yield_now() => if finished.borrow().is_some() { break; },
                }
            }
        })
        .await
        .unwrap();
    }
    assert_eq!(finished.borrow().as_deref(), Some("second"));
    let done = "b";
    let pending = "a";
    let snapshot = dir.join("snapshot.jsonl");
    std::fs::copy(&log, &snapshot).unwrap();
    let prefix = agent.messages.to_vec();
    agent.recover().unwrap();
    assert_eq!(&agent.messages[..prefix.len()], prefix);
    let check = |messages: &[Value]| {
        let content = |id: &str| {
            messages.iter().find(|m| m["tool_call_id"] == id).unwrap()["content"]
                .as_str()
                .unwrap()
        };
        assert_eq!(content("prior"), "prior result");
        assert!(
            content(done).contains("finished report"),
            "{}",
            content(done)
        );
        assert!(
            content(pending).contains("side effects"),
            "{}",
            content(pending)
        );
    };
    check(&agent.messages);
    let (locked, report) = Session::resume(&snapshot).unwrap();
    let resumed = Agent::resume_reported(
        test_client(),
        None,
        &dir,
        locked,
        report,
        Vec::new(),
        Settings::default(),
        Controls::default(),
        Rc::new(|_| {}),
    )
    .unwrap();
    assert_eq!(&resumed.messages[..prefix.len()], prefix);
    check(&resumed.messages);
    drop(resumed);
    crate::test_temp::await_unlocked(&snapshot);
    let (locked, report) = Session::resume(&snapshot).unwrap();
    let resumed_again = Agent::resume_reported(
        test_client(),
        None,
        &dir,
        locked,
        report,
        Vec::new(),
        Settings::default(),
        Controls::default(),
        Rc::new(|_| {}),
    )
    .unwrap();
    check(&resumed_again.messages);
    server.abort();
}

#[test]
fn a_resumed_session_with_many_child_logs_keeps_delegating() {
    use crate::agent::background::Route;
    let dir = crate::test_temp::TempDir::new("killi-children-resume");
    let log = dir.join("session.jsonl");
    let system = json!({"type": "message", "message": {"role": "system", "content": "sys"}});
    std::fs::write(&log, format!("{system}\n")).unwrap();
    let spill = dir.join("session");
    std::fs::create_dir_all(&spill).unwrap();
    for n in 1..=101 {
        std::fs::write(spill.join(format!("agent-{n}.jsonl")), "taken").unwrap();
    }
    let (session, report) = Session::resume(&log).unwrap();
    let mut agent = Agent::resume_reported(
        test_client(),
        None,
        &dir,
        session,
        report,
        Vec::new(),
        Settings::default(),
        Controls::default(),
        Rc::new(|_| {}),
    )
    .unwrap();
    assert_eq!(agent.children, 101, "a resume counts the children it had");
    let first = agent
        .subagent("first", None, false, &Route::default())
        .unwrap();
    assert!(
        first.session.log_path.ends_with("agent-102.jsonl"),
        "{:?}",
        first.session.log_path
    );
    let second = agent
        .subagent("second", None, false, &Route::default())
        .unwrap();
    assert!(
        second.session.log_path.ends_with("agent-103.jsonl"),
        "{:?}",
        second.session.log_path
    );
    assert_eq!(agent.children, 103);
}

#[test]
fn recover_keeps_finished_swarm_reports() {
    let mut agent = idle_agent("recover-swarm", Controls::default(), Rc::new(|_| {}));
    agent
        .push(json!({"role": "assistant", "tool_calls": [{"id": "s1"}]}))
        .unwrap();
    agent.partial_swarm = Some(PartialSwarm {
        id: "s1".into(),
        items: vec!["a".into(), "b".into()],
        results: vec![Some(("item zero report".into(), false)), None],
        logs: vec!["agent-1.jsonl".into(), "agent-2.jsonl".into()],
    });
    agent.recover().unwrap();
    assert!(agent.interrupted);
    assert!(agent.partial_swarm.is_none());
    let results: Vec<&Value> = agent
        .messages
        .iter()
        .filter(|m| m["role"] == "tool" && m["tool_call_id"] == "s1")
        .collect();
    assert_eq!(results.len(), 1);
    let content = results[0]["content"].as_str().unwrap();
    assert!(content.contains("item zero report"), "{content}");
    assert!(
        content.contains("<subagent item=\"a\" outcome=\"completed\">"),
        "{content}"
    );
    assert!(
        content.contains("<subagent item=\"b\" outcome=\"failed\">"),
        "{content}"
    );
    assert!(
        content.contains(
            "Interrupted by the user before this subagent finished, so it has no result."
        ),
        "{content}"
    );
    assert!(content.contains("Rerun only the failed items"), "{content}");
    assert!(
        content.contains("Partial log: agent-2.jsonl."),
        "the unfinished item points at its partial work: {content}"
    );
    assert!(
        content.contains("read an item's log before retrying it"),
        "{content}"
    );
    assert_ne!(content, "Interrupted by the user before this finished.");
}

#[test]
fn recover_marks_a_tool_result_as_interrupted() {
    let mut agent = idle_agent("recover-tool", Controls::default(), Rc::new(|_| {}));
    agent.recover().unwrap();
    assert!(!agent.interrupted);
    agent
        .push(json!({"role": "assistant", "tool_calls": [{"id": "a"}]}))
        .unwrap();
    agent
        .push(json!({"role": "tool", "tool_call_id": "a", "content": "done"}))
        .unwrap();
    agent.recover().unwrap();
    assert!(agent.interrupted);
}

#[test]
fn a_history_ending_in_killis_own_notes_was_not_cut_off() {
    use crate::agent::history::ends_unanswered;
    let system = json!({"role": "system", "content": "sys"});
    let summary = json!({"role": "user", "content": format!("{} to save space. <user-requests>\n<request>\nfix it\n</request>\n</user-requests>", crate::session::COMPACTED_MARK)});
    let reminder = json!({"role": "user", "content": "<system-reminder>\nplan mode is on\n</system-reminder>"});
    let answer = json!({"role": "assistant", "content": "done"});
    let prompt = json!({"role": "user", "content": "fix it"});
    let result = json!({"role": "tool", "tool_call_id": "a", "content": "ok"});

    assert!(!ends_unanswered(&[system.clone(), summary.clone()]));
    assert!(!ends_unanswered(&[
        system.clone(),
        summary.clone(),
        reminder.clone()
    ]));
    assert!(!ends_unanswered(&[
        system.clone(),
        answer.clone(),
        reminder.clone()
    ]));

    assert!(ends_unanswered(&[system.clone(), answer, prompt]));
    assert!(ends_unanswered(&[system.clone(), result.clone()]));
    assert!(ends_unanswered(&[system, summary, result, reminder]));
}

#[test]
fn resume_does_not_compact_away_records_appended_after_a_load() {
    let dir = crate::test_temp::TempDir::new("killi-resume-race");
    let log = dir.join("1-1.jsonl");
    let lines = [
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
        json!({"type": "message", "message": {"role": "assistant", "tool_calls": [{"id": "c1"}]}}),
        json!({"type": "message", "message": {"role": "user", "content": "continue"}}),
    ];
    std::fs::write(
        &log,
        lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
    )
    .unwrap();
    let preview = crate::session::load_reported(&log).unwrap();
    assert_eq!(preview.repaired, 1);
    let mut other = Session::open(&log).unwrap();
    other
        .record(&json!({"type": "message", "message": {"role": "user", "content": "appended"}}))
        .unwrap();
    other
        .record(&json!({"type": "model", "model": "new/model"}))
        .unwrap();
    other
        .record(&json!({"type": "recap", "text": "new recap"}))
        .unwrap();
    drop(other);
    let (locked, report) = Session::resume(&log).unwrap();
    assert_eq!(report.loaded.choice.model.as_deref(), Some("new/model"));
    assert_eq!(report.loaded.recap.as_deref(), Some("new recap"));
    let agent = Agent::resume_reported(
        test_client(),
        None,
        &dir,
        locked,
        report,
        Vec::new(),
        Settings::default(),
        Controls::default(),
        Rc::new(|_| {}),
    )
    .unwrap();
    drop(agent);
    let loaded = crate::session::load(&log).unwrap();
    assert!(loaded.messages.iter().any(|m| m["content"] == "appended"));
}

#[test]
fn resume_rebuilds_an_interrupted_swarm_from_persisted_results() {
    let dir = crate::test_temp::TempDir::new("killi-resume-swarm");
    let log = dir.join("1-1.jsonl");
    let lines = [
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
        json!({"type": "message", "message": {"role": "user", "content": "do it"}}),
        json!({"type": "message", "message": {"role": "assistant", "tool_calls": [{"id": "s1"}]}}),
        json!({"type": "swarm", "id": "s1", "items": ["a", "b"], "logs": ["agent-1.jsonl", "agent-2.jsonl"]}),
        json!({"type": "swarm_result", "id": "s1", "index": 0, "is_error": false, "text": "item zero report"}),
    ];
    std::fs::write(
        &log,
        lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
    )
    .unwrap();
    let (locked, report) = Session::resume(&log).unwrap();
    let agent = Agent::resume_reported(
        test_client(),
        None,
        &dir,
        locked,
        report,
        Vec::new(),
        Settings::default(),
        Controls::default(),
        Rc::new(|_| {}),
    )
    .unwrap();
    assert!(agent.interrupted);
    let content = agent
        .messages
        .iter()
        .find(|m| m["role"] == "tool" && m["tool_call_id"] == "s1")
        .map(|m| m["content"].as_str().unwrap_or_default().to_string())
        .unwrap();
    assert!(content.contains("item zero report"), "{content}");
    assert!(
        content.contains("<subagent item=\"b\" outcome=\"failed\">"),
        "{content}"
    );
    assert!(
        content.contains("Partial log: agent-2.jsonl."),
        "the unfinished item points at its partial work: {content}"
    );
    assert!(content.contains("Rerun only the failed items"), "{content}");
}

#[test]
fn resume_reports_skipped_lines_and_keeps_the_dangling_call_repair() {
    let dir = crate::test_temp::TempDir::new("killi-resume-repair");
    let log = dir.join("1-1.jsonl");
    let call = |id: &str| json!({"id": id, "type": "function", "function": {"name": "read", "arguments": "{}"}});
    let lines = [
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
        json!({"type": "message", "message": {"role": "user", "content": "do it"}}),
        json!({"type": "message", "message": {"role": "assistant", "content": "on it", "tool_calls": [call("c1")]}}),
        json!({"type": "message", "message": {"role": "user", "content": "keep going"}}),
        json!({"type": "message", "message": {"role": "assistant", "content": "later", "tool_calls": [call("c2")]}}),
    ];
    let mut text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    text.push_str("{\"type\":\"messa");
    std::fs::write(&log, text).unwrap();
    let notices = Rc::new(RefCell::new(Vec::new()));
    let seen = notices.clone();
    let sink: Sink = Rc::new(move |event| {
        if let Event::Notice(notice) = event {
            seen.borrow_mut().push(notice);
        }
    });
    let (locked, report) = Session::resume(&log).unwrap();
    let agent = Agent::resume_reported(
        test_client(),
        None,
        &dir,
        locked,
        report,
        Vec::new(),
        Settings::default(),
        Controls::default(),
        sink,
    )
    .unwrap();
    let placeholder = agent
        .messages
        .iter()
        .find(|m| m["role"] == "tool" && m["tool_call_id"] == "c1")
        .map(|m| m["content"].as_str().unwrap_or_default().to_string());
    assert!(
        placeholder.as_deref().is_some_and(|c| !c.is_empty()),
        "{placeholder:?}"
    );
    assert!(
        notices
            .borrow()
            .iter()
            .any(|n| n.contains("Skipped 1 unreadable")),
        "{:?}",
        notices.borrow()
    );
    drop(agent);
    let replayed = crate::session::load(&log).unwrap();
    assert!(
        replayed.messages.iter().any(|m| m["tool_call_id"] == "c1"),
        "the repair is kept as a compaction-kind entry, so a later load replays it"
    );
}

#[test]
fn resume_from_another_folder_warns_with_the_way_back() {
    let dir = crate::test_temp::TempDir::new("killi-resume-cwd");
    let log = dir.join("1-1.jsonl");
    let lines = [
        json!({"type": "session", "cwd": "/definitely/not/here", "model": "m"}),
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
        json!({"type": "message", "message": {"role": "user", "content": "hi"}}),
    ];
    std::fs::write(
        &log,
        lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
    )
    .unwrap();
    let notices = Rc::new(RefCell::new(Vec::new()));
    let seen = notices.clone();
    let sink: Sink = Rc::new(move |event| {
        if let Event::Notice(notice) = event {
            seen.borrow_mut().push(notice);
        }
    });
    let (locked, report) = Session::resume(&log).unwrap();
    let agent = Agent::resume_reported(
        test_client(),
        None,
        &dir,
        locked,
        report,
        Vec::new(),
        Settings::default(),
        Controls::default(),
        sink,
    )
    .unwrap();
    assert!(
        notices
            .borrow()
            .iter()
            .any(|n| n.contains("/definitely/not/here") && n.contains("cd /definitely/not/here")),
        "the resume names the folder it left: {:?}",
        notices.borrow()
    );
    drop(agent);

    let home = [
        json!({"type": "session", "cwd": dir.as_os_str().to_str().unwrap(), "model": "m"}),
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
    ];
    std::fs::write(
        &log,
        home.iter().map(|l| format!("{l}\n")).collect::<String>(),
    )
    .unwrap();
    let quiet = Rc::new(RefCell::new(Vec::new()));
    let seen = quiet.clone();
    let sink: Sink = Rc::new(move |event| {
        if let Event::Notice(notice) = event {
            seen.borrow_mut().push(notice);
        }
    });
    let (locked, report) = Session::resume(&log).unwrap();
    let agent = Agent::resume_reported(
        test_client(),
        None,
        &dir,
        locked,
        report,
        Vec::new(),
        Settings::default(),
        Controls::default(),
        sink,
    )
    .unwrap();
    assert!(
        quiet.borrow().is_empty(),
        "resuming where the session ran stays silent: {:?}",
        quiet.borrow()
    );
    drop(agent);
}

#[tokio::test(flavor = "current_thread")]
async fn compaction_runs_before_steered_messages_are_pushed() {
    let url = stub_replies(vec![sse("kept summary", "stop")]).await;
    let mut agent = idle_agent("compact-first", Controls::default(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.base_url = url;
    agent.settings = Rc::new(Settings {
        compact_at: Some(crate::config::CompactAt::Tokens(100)),
        ..Settings::default()
    });
    agent.stats.context = 1_000;
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent
        .controls
        .steer
        .borrow_mut()
        .push_back(("meanwhile this".into(), Vec::new()));
    agent.before_request().await.unwrap();
    assert_eq!(agent.messages.len(), 5);
    assert!(
        agent.messages[1]["content"]
            .as_str()
            .unwrap()
            .contains("kept summary")
    );
    assert_eq!(
        agent.messages[2],
        json!({"role": "user", "content": "meanwhile this"})
    );
    assert_eq!(
        agent.messages[3]["content"],
        crate::agent::turn::STEERED,
        "the steered note follows the message, after the compaction"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn undo_note_reaches_the_next_prompt() {
    let url = stub_replies(vec![sse("done", "stop"), sse("done", "stop")]).await;
    let mut agent = idle_agent("undo-note", Controls::default(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.base_url = url;
    agent.note_for_next_prompt(
        "The user ran /undo: files were restored to how they were before \"fix it\". Changed back: a.txt, b.txt. Read files again before relying on what you saw."
            .to_string(),
    );
    let (text, _) = agent.run("hi", &[]).await.unwrap();
    assert_eq!(text, "done");
    let sent = agent.messages[0]["content"].as_str().unwrap();
    assert!(
        sent.contains("Changed back: a.txt, b.txt") && sent.ends_with("hi"),
        "{sent}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn session_end_runs_hooks_only_for_started_sessions() {
    let dir = crate::test_temp::TempDir::new("killi-session-end-hook");
    let marker = dir.join("marker");
    #[derive(serde::Deserialize)]
    struct Wrapper {
        hooks: crate::hooks::HooksConfig,
    }
    let command = if cfg!(windows) {
        format!("echo touched>\"{}\"", marker.display())
    } else {
        format!("touch '{}'", marker.display())
    };
    let hooks =
        toml::from_str::<Wrapper>(&format!("[[hooks.SessionEnd]]\ncommand = {command:?}\n",))
            .unwrap()
            .hooks;
    let mut agent = idle_agent("session-end", Controls::default(), Rc::new(|_| {}));
    agent.settings = Rc::new(Settings {
        hooks: Rc::new(hooks),
        ..Settings::default()
    });
    agent.session_end("completed").await;
    assert!(
        !marker.exists(),
        "an unstarted session runs no SessionEnd hooks"
    );
    agent.session_started = true;
    agent.session_end("completed").await;
    assert!(
        marker.exists(),
        "a started session runs its SessionEnd hooks"
    );
    let _ = std::fs::remove_file(&marker);
}

#[test]
fn a_task_agent_logs_in_the_session_folder_and_leaves_the_crash_log_alone() {
    let controls = Controls::default();
    let mut agent = idle_agent("task-agent", controls.clone(), Rc::new(|_| {}));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent.share();
    let task = task_agent(&controls.aside.borrow(), None, Rc::new(|_| {}), 1).unwrap();
    assert_eq!(
        task.session.log_path,
        agent.session.dir.join("task-1.jsonl"),
        "beside the session's subagent logs, so no list of sessions offers it"
    );
    assert_eq!(task.messages[0]["content"], "sys");
    assert_ne!(
        crash_log(),
        Some(task.session.log_path.clone()),
        "a crash belongs in the session's log, not in a task's"
    );
    let next = task_agent(&controls.aside.borrow(), None, Rc::new(|_| {}), 1).unwrap();
    assert!(next.session.log_path.ends_with("task-2.jsonl"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_resumed_session_ended_ultra_concise_hears_it_is_off_when_the_config_says_normal() {
    let dir = crate::test_temp::TempDir::new("killi-resume-mode");
    let log = dir.join("session.jsonl");
    let lines = [
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}).to_string(),
        json!({"type": "message", "message": {"role": "user", "content": "hi"}}).to_string(),
        json!({"type": "message", "message": {"role": "user", "content": verbosity::ON}})
            .to_string(),
    ];
    std::fs::write(&log, lines.join("\n") + "\n").unwrap();
    let (locked, report) = Session::resume(&log).unwrap();
    let mut agent = Agent::resume_reported(
        test_client(),
        None,
        &dir,
        locked,
        report,
        Vec::new(),
        Settings::default(),
        Controls::default(),
        Rc::new(|_| {}),
    )
    .unwrap();
    assert!(agent.concise_announced, "the log ended ultra-concise");
    agent.before_request().await.unwrap();
    assert_eq!(
        agent.messages[agent.messages.len() - 2]["content"].as_str(),
        Some(verbosity::OFF)
    );
}

#[tokio::test(flavor = "current_thread")]
async fn returning_to_the_primary_arms_the_backup_again() {
    let primary = rate_limited_stub(10, "slow down").await;
    let backup = answering_stub_times("from backup", 2).await;
    let mut agent = idle_agent("backup-rearm", Controls::default(), Rc::new(|_| {}));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent
        .push(json!({"role": "user", "content": "hi"}))
        .unwrap();
    agent.client = Rc::new(test_client_at("primary", &primary));
    agent.set_backup(test_client_at("backup", &backup));
    assert_eq!(agent.request(None).await.unwrap().text, "from backup");
    assert_eq!(agent.model_alias(), "backup");
    assert_eq!(agent.backup_alias(), None, "no backup while running on it");

    let primary = rate_limited_stub(10, "slow down").await;
    agent
        .switch_model(test_client_at("primary", &primary))
        .unwrap();
    assert_eq!(
        agent.backup_alias(),
        Some("backup"),
        "/model back to the primary arms the backup"
    );
    assert_eq!(agent.request(None).await.unwrap().text, "from backup");
    assert_eq!(
        agent.model_alias(),
        "backup",
        "the next failure switches again"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_failing_backup_does_not_switch_to_itself() {
    let backup = rate_limited_stub(10, "slow down").await;
    let notices = Rc::new(RefCell::new(Vec::new()));
    let seen = notices.clone();
    let sink: Sink = Rc::new(move |event| {
        if let Event::Notice(text) = event {
            seen.borrow_mut().push(text);
        }
    });
    let mut agent = idle_agent("backup-on-it", Controls::default(), sink);
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent
        .push(json!({"role": "user", "content": "hi"}))
        .unwrap();
    agent.client = Rc::new(test_client_at("backup", &backup));
    agent.set_backup(test_client_at("backup", &backup));
    let error = agent.request(None).await.unwrap_err();
    assert_eq!(
        error.downcast_ref::<ProviderError>().map(|p| p.kind),
        Some(ErrorKind::RateLimited)
    );
    assert_eq!(agent.model_alias(), "backup");
    assert!(
        !notices
            .borrow()
            .iter()
            .any(|n| n.contains("switched to its backup")),
        "a session already on its backup doesn't fall back to it again: {:?}",
        notices.borrow()
    );
}

#[test]
fn backup_changes_reach_side_questions_and_peer_tasks() {
    let mut agent = idle_agent("backup-share", Controls::default(), Rc::new(|_| {}));
    agent.set_backup(test_client_at("backup", ""));
    let alias = |agent: &Agent| {
        agent
            .controls
            .aside
            .borrow()
            .backup
            .as_ref()
            .map(|client| client.model.alias.clone())
    };
    assert_eq!(alias(&agent).as_deref(), Some("backup"));
    agent.clear_backup();
    assert_eq!(alias(&agent), None);
}

fn resume_messages(name: &str, messages: &[Value]) -> (crate::test_temp::TempDir, Agent) {
    resume_messages_to(name, messages, Rc::new(|_| {}), Settings::default())
}

fn resume_messages_to(
    name: &str,
    messages: &[Value],
    sink: Sink,
    settings: Settings,
) -> (crate::test_temp::TempDir, Agent) {
    let dir = crate::test_temp::TempDir::new(name);
    let log = dir.join("session.jsonl");
    let lines: Vec<String> = messages
        .iter()
        .map(|message| json!({"type": "message", "message": message}).to_string())
        .collect();
    std::fs::write(&log, lines.join("\n") + "\n").unwrap();
    let (locked, report) = Session::resume(&log).unwrap();
    let agent = Agent::resume_reported(
        test_client(),
        None,
        &dir,
        locked,
        report,
        Vec::new(),
        settings,
        Controls::default(),
        sink,
    )
    .unwrap();
    (dir, agent)
}

fn swarm_reminders(agent: &Agent) -> Vec<String> {
    agent
        .messages
        .iter()
        .filter_map(|message| message["content"].as_str())
        .filter(|text| text.starts_with(swarm::ON_HEAD))
        .map(str::to_string)
        .collect()
}

#[tokio::test(flavor = "current_thread")]
async fn a_resumed_session_keeps_the_swarm_mode_it_ended_in() {
    let settings = Settings {
        swarm_parallel: 8,
        ..Settings::default()
    };
    let (_dir, mut agent) = resume_messages_to(
        "killi-resume-swarm",
        &[
            json!({"role": "system", "content": "sys"}),
            json!({"role": "user", "content": swarm::on(8)}),
            json!({"role": "user", "content": "split it"}),
        ],
        Rc::new(|_| {}),
        settings,
    );
    assert!(agent.swarm_announced, "the log ended in swarm mode");
    agent.controls.swarm.set(true);
    agent.before_request().await.unwrap();
    assert_eq!(
        swarm_reminders(&agent).len(),
        1,
        "swarm mode isn't announced again on resume"
    );
    let (_dir, agent) = resume_messages(
        "killi-resume-swarm-off",
        &[
            json!({"role": "system", "content": "sys"}),
            json!({"role": "user", "content": swarm::on(8)}),
            json!({"role": "user", "content": swarm::OFF}),
        ],
    );
    assert!(!agent.swarm_announced, "the log ended out of swarm mode");
}

#[tokio::test(flavor = "current_thread")]
async fn the_swarm_reminder_names_the_cap_and_says_a_changed_one_again() {
    let mut agent = idle_agent("swarm-cap", Controls::default(), Rc::new(|_| {}));
    agent.controls.swarm.set(true);
    agent.swarm_parallel.set(32);
    agent.before_request().await.unwrap();
    let reminders = swarm_reminders(&agent);
    assert_eq!(reminders.len(), 1, "{reminders:?}");
    assert!(reminders[0].contains("32 run at once"), "{}", reminders[0]);

    agent.swarm_parallel.set(8);
    agent.before_request().await.unwrap();
    let reminders = swarm_reminders(&agent);
    assert_eq!(reminders.len(), 2, "{reminders:?}");
    assert!(reminders[1].contains("8 run at once"), "{}", reminders[1]);
}

#[tokio::test(flavor = "current_thread")]
async fn a_resumed_session_says_a_cap_the_log_did_not_name() {
    let (_dir, mut agent) = resume_messages(
        "killi-resume-swarm-cap",
        &[
            json!({"role": "system", "content": "sys"}),
            json!({"role": "user", "content": "split it"}),
        ],
    );
    agent.controls.swarm.set(true);
    agent.swarm_parallel.set(32);
    agent.before_request().await.unwrap();
    let reminders = swarm_reminders(&agent);
    assert_eq!(reminders.len(), 1, "{reminders:?}");
    assert!(reminders[0].contains("32 run at once"), "{}", reminders[0]);
}

#[test]
fn a_resumed_session_keeps_its_last_set_task_list() {
    let call = |id: &str, todos: Value| {
        json!({"role": "assistant", "tool_calls": [{"id": id, "type": "function", "function": {
            "name": "todo_write",
            "arguments": json!({"todos": todos}).to_string(),
        }}]})
    };
    let set = json!([
        {"content": "write the parser", "status": "completed"},
        {"content": "test it", "status": "in_progress"},
    ]);
    let mut writer = idle_agent("todos-writer", Controls::default(), Rc::new(|_| {}));
    let accepted = writer.todo_write(&json!({"todos": set}));
    let refused = writer.todo_write(&json!({"todos": [
        {"content": "a", "status": "in_progress"},
        {"content": "b", "status": "in_progress"},
    ]}));
    assert!(refused.is_error);
    let shown = Rc::new(RefCell::new(Vec::new()));
    let seen = shown.clone();
    let sink: Sink = Rc::new(move |event| {
        if let Event::Todos(todos) = event {
            seen.borrow_mut().push(todos);
        }
    });
    let (_dir, agent) = resume_messages_to(
        "killi-resume-todos",
        &[
            json!({"role": "system", "content": "sys"}),
            json!({"role": "user", "content": "build it"}),
            call("t1", set.clone()),
            json!({"role": "tool", "tool_call_id": "t1", "content": accepted.text}),
            call(
                "t2",
                json!([
                    {"content": "a", "status": "in_progress"},
                    {"content": "b", "status": "in_progress"},
                ]),
            ),
            json!({"role": "tool", "tool_call_id": "t2", "content": refused.text}),
        ],
        sink,
        Settings::default(),
    );
    let todos: Vec<(&str, &str)> = agent
        .todos
        .iter()
        .map(|t| (t.content.as_str(), t.status.as_str()))
        .collect();
    assert_eq!(
        todos,
        [
            ("write the parser", "completed"),
            ("test it", "in_progress")
        ],
        "the refused list never replaced the one the tool set"
    );
    assert_eq!(
        *shown.borrow(),
        std::slice::from_ref(&agent.todos),
        "the terminal's task panel shows the restored list"
    );
}
