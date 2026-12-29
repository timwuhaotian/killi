use super::*;
use crate::agent::tests::{idle_agent, ok, recording_stub, sse, test_client_at};

mod output;

fn billed(text: &str, prompt: u64) -> String {
    format!(
        "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{text}\"}},\"finish_reason\":\"stop\"}}]}}\n\ndata: {{\"choices\":[],\"usage\":{{\"prompt_tokens\":{prompt},\"completion_tokens\":5}}}}\n\ndata: [DONE]\n\n"
    )
}

fn notes() -> (Sink, Rc<RefCell<Vec<String>>>) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sink: Sink = {
        let seen = seen.clone();
        Rc::new(move |event| {
            if let Event::Notice(text) = event
                && text.contains("orchestrator")
            {
                seen.borrow_mut().push(text);
            }
        })
    };
    (sink, seen)
}

fn call(id: &str, name: &str) -> String {
    format!(
        "data: {{\"choices\":[{{\"delta\":{{\"tool_calls\":[{{\"index\":0,\"id\":\"{id}\",\"function\":{{\"name\":\"{name}\",\"arguments\":\"{{}}\"}}}}]}}}}]}}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"tool_calls\"}}]}}\n\ndata: [DONE]\n\n"
    )
}

fn orchestrated(name: &str, main: &str, advisor: Option<&str>, sink: Sink) -> Agent {
    let mut agent = idle_agent(name, Controls::default(), sink);
    Rc::get_mut(&mut agent.client).unwrap().model.base_url = main.to_string();
    agent.tools = Rc::new(vec![tools::advisor_definition()]);
    agent.settings = Rc::new(Settings {
        orchestrator: true,
        ..Settings::default()
    });
    if let Some(url) = advisor {
        agent.set_advisor(test_client_at("strong", url));
    }
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent
}

fn log_types(agent: &Agent) -> Vec<String> {
    std::fs::read_to_string(&agent.session.log_path)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|entry| entry["type"].as_str().map(String::from))
        .collect()
}

fn log_stages(agent: &Agent) -> Vec<Value> {
    advisor::tests::log_stages(agent)
}

fn reminders(agent: &Agent) -> Vec<String> {
    agent
        .messages
        .iter()
        .filter(|m| m["role"] == "user")
        .filter_map(|m| m["content"].as_str())
        .filter(|text| text.contains("From the orchestrator (strong)"))
        .map(String::from)
        .collect()
}

#[test]
fn only_a_bare_done_counts_as_done() {
    assert!(done("DONE"));
    assert!(done(" done. \n"));
    assert!(done("Done!"));
    assert!(!done("Done means finished, but first run the tests."));
    assert!(!done("The work is done."));
    assert!(!done("DONE\nCorrect the test result first."));
}

#[tokio::test(flavor = "current_thread")]
async fn the_orchestrator_plans_the_turn_and_a_done_review_ends_it() {
    let (main, sent) = recording_stub(vec![
        ok(&sse("Finished the work.", "stop")),
        ok(&sse("Finished the work.", "stop")),
        ok(&sse("Finished the work.", "stop")),
    ])
    .await;
    let (strong, asked) = recording_stub(vec![
        ok(&billed("Read the file, then fix it.", 90_000)),
        ok(&billed("DONE", 50)),
        ok(&billed("DONE", 50)),
    ])
    .await;
    let (sink, seen) = notes();
    let mut agent = orchestrated("orchestrator-happy", &main, Some(&strong), sink);
    let (text, stop) = agent.run("fix it", &[]).await.unwrap();
    assert_eq!(
        (text.as_str(), stop),
        ("Finished the work.", Stop::Completed)
    );
    assert_eq!(
        reminders(&agent).len(),
        1,
        "the plan reached the main model and the review ended the turn: {:?}",
        agent.messages
    );
    assert!(reminders(&agent)[0].contains("Read the file, then fix it."));
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "one plan and one review");
    let first: Value = serde_json::from_str(&asked[0]).unwrap();
    let second: Value = serde_json::from_str(&asked[1]).unwrap();
    assert_eq!(
        first["messages"].as_array().unwrap().last().unwrap()["content"],
        PLAN_NOTE
    );
    assert_eq!(
        second["messages"].as_array().unwrap().last().unwrap()["content"],
        REVIEW_NOTE
    );
    assert_eq!(first["tools"].as_array().map(Vec::len), Some(1));
    assert_eq!(second["tools"].as_array().map(Vec::len), Some(1));
    assert_eq!(first["tool_choice"], "none");
    assert_eq!(second["tool_choice"], "none");
    let sent = sent.lock().unwrap();
    assert!(
        sent.iter()
            .any(|body| body.contains("Read the file, then fix it.")),
        "the main model read the plan: {sent:?}"
    );
    let types = log_types(&agent);
    assert_eq!(
        types.iter().filter(|t| *t == "advisor").count(),
        2,
        "{types:?}"
    );
    assert_eq!(
        log_stages(&agent),
        [json!("plan"), json!("review")],
        "the log tells the plan from the review"
    );
    for entry in advisor::tests::log_advisor_entries(&agent) {
        assert_eq!(entry["is_error"], json!(false));
        assert!(entry.get("error").is_none(), "{entry}");
    }
    assert!(seen.borrow().is_empty(), "{:?}", seen.borrow());
}

#[tokio::test(flavor = "current_thread")]
async fn a_review_that_is_not_done_keeps_the_turn_going_up_to_the_cap() {
    let (main, _) = recording_stub(vec![
        ok(&sse("Working.", "stop")),
        ok(&sse("Working.", "stop")),
        ok(&sse("Working.", "stop")),
        ok(&sse("Working.", "stop")),
        ok(&sse("Working.", "stop")),
        ok(&sse("Working.", "stop")),
    ])
    .await;
    let (strong, asked) = recording_stub(vec![
        ok(&billed("Start with the tests.", 10)),
        ok(&billed("Next: run the suite.", 10)),
        ok(&billed("Next: read the diff.", 10)),
        ok(&billed("Next: clean up.", 10)),
        ok(&billed("Next: stop.", 10)),
    ])
    .await;
    let (sink, _) = notes();
    let mut agent = orchestrated("orchestrator-cap", &main, Some(&strong), sink);
    let (_, stop) = agent.run("fix it", &[]).await.unwrap();
    assert_eq!(stop, Stop::Completed);
    assert_eq!(
        asked.lock().unwrap().len(),
        1 + MAX_REVIEWS as usize,
        "one plan and no more reviews than the cap"
    );
    let notes = reminders(&agent);
    assert_eq!(notes.len(), 1 + MAX_REVIEWS as usize, "{notes:?}");
    assert!(notes[1].contains("Next: run the suite."));
    assert!(notes[3].contains("Next: clean up."));
}

#[tokio::test(flavor = "current_thread")]
async fn a_failing_orchestrator_is_dropped_for_the_session_and_the_turn_goes_on() {
    let refused = "HTTP/1.1 402 Payment Required\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n{\"error\":{\"message\":\"insufficient credit\"}}".to_string();
    let (strong, asked) = recording_stub(vec![refused]).await;
    let (main, _) = recording_stub(vec![
        ok(&sse("Done anyway.", "stop")),
        ok(&sse("Done anyway.", "stop")),
        ok(&sse("Done anyway.", "stop")),
    ])
    .await;
    let (sink, seen) = notes();
    let mut agent = orchestrated("orchestrator-fails", &main, Some(&strong), sink);
    let (text, stop) = agent.run("fix it", &[]).await.unwrap();
    assert_eq!((text.as_str(), stop), ("Done anyway.", Stop::Completed));
    assert_eq!(
        asked.lock().unwrap().len(),
        1,
        "the session never asks the orchestrator again"
    );
    assert!(agent.advisor.is_none());
    assert!(reminders(&agent).is_empty());
    let seen = seen.borrow();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(
        seen[0].contains("orchestrator (strong) is unavailable") && seen[0].contains("/advisor"),
        "{seen:?}"
    );
    let types = log_types(&agent);
    assert_eq!(
        types.iter().filter(|t| *t == "advisor").count(),
        1,
        "{types:?}"
    );
    let entries = advisor::tests::log_advisor_entries(&agent);
    assert_eq!(entries[0]["is_error"], json!(true));
    assert_eq!(entries[0]["stage"], json!("plan"));
    assert!(
        entries[0]["error"]
            .as_str()
            .unwrap()
            .contains("insufficient credit"),
        "{}",
        entries[0]
    );
    let logged_messages: Vec<Value> = std::fs::read_to_string(&agent.session.log_path)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|entry| entry["type"] == "message")
        .map(|entry| entry["message"].clone())
        .collect();
    assert_eq!(
        Value::Array(logged_messages),
        Value::Array((*agent.messages).clone())
    );
    let report = crate::session::load_reported(&agent.session.log_path).unwrap();
    assert_eq!(report.skipped, 0);
}

#[tokio::test(flavor = "current_thread")]
async fn without_an_advisor_nothing_is_asked_and_the_turn_is_the_main_models() {
    let (main, _) = recording_stub(vec![
        ok(&sse("All done.", "stop")),
        ok(&sse("All done.", "stop")),
    ])
    .await;
    let (sink, seen) = notes();
    let mut agent = orchestrated("orchestrator-none", &main, None, sink);
    let (text, stop) = agent.run("fix it", &[]).await.unwrap();
    assert_eq!((text.as_str(), stop), ("All done.", Stop::Completed));
    assert!(reminders(&agent).is_empty());
    assert!(seen.borrow().is_empty(), "{:?}", seen.borrow());
}

#[tokio::test(flavor = "current_thread")]
async fn a_child_a_peer_task_and_a_disabled_setting_never_orchestrate() {
    let (sink, _) = notes();
    let mut agent = orchestrated("orchestrator-depth", "http://127.0.0.1:1", None, sink);
    agent.set_advisor(test_client_at("strong", "http://127.0.0.1:1"));
    agent.depth = 1;
    assert!(agent.orchestrate(Stage::Plan).await.is_none());
    agent.depth = 0;
    agent.settings = Rc::new(Settings {
        peer_task: true,
        orchestrator: true,
        ..Settings::default()
    });
    assert!(agent.orchestrate(Stage::Plan).await.is_none());
    agent.settings = Rc::new(Settings {
        orchestrator: false,
        ..Settings::default()
    });
    assert!(agent.orchestrate(Stage::Plan).await.is_none());
    assert!(agent.advisor.is_some(), "none of these spent the advisor");
}

#[tokio::test(flavor = "current_thread")]
async fn a_conversation_past_the_window_drops_the_orchestrator_and_a_spent_budget_only_skips() {
    let (sink, seen) = notes();
    let mut agent = orchestrated("orchestrator-window", "http://127.0.0.1:1", None, sink);
    let mut advisor = test_client_at("strong", "http://127.0.0.1:1");
    advisor.model.context_window = Some(1_000);
    agent.set_advisor(advisor);
    agent.stats.context = 5_000;
    assert!(agent.orchestrate(Stage::Plan).await.is_none());
    assert!(agent.advisor.is_none());
    assert!(
        seen.borrow()[0].contains("context window"),
        "{:?}",
        seen.borrow()
    );

    let (sink, seen) = notes();
    let mut agent = orchestrated("orchestrator-budget", "http://127.0.0.1:1", None, sink);
    agent.set_advisor(test_client_at("strong", "http://127.0.0.1:1"));
    agent.budget = Some(budget::Budget::new(budget::BudgetLimits {
        requests: Some(0),
        ..budget::BudgetLimits::default()
    }));
    assert!(agent.orchestrate(Stage::Plan).await.is_none());
    assert!(
        agent.advisor.is_some(),
        "a per-turn refusal outlives no turn: the next turn has a fresh budget"
    );
    assert!(seen.borrow().is_empty(), "{:?}", seen.borrow());
}

#[tokio::test(flavor = "current_thread")]
async fn an_advisor_without_image_input_skips_a_plan_over_a_new_image() {
    let (strong, asked) = recording_stub(vec![]).await;
    let (sink, seen) = notes();
    let mut agent = orchestrated(
        "orchestrator-image",
        "http://127.0.0.1:1",
        Some(&strong),
        sink,
    );
    agent
        .push(json!({"role": "user", "content": [
            {"type": "text", "text": "see"},
            {"type": "image_url", "image_url": {"url": "data:image/png;base64,AA=="}},
        ]}))
        .unwrap();
    assert!(agent.orchestrate(Stage::Plan).await.is_none());
    assert!(
        agent.advisor.is_some(),
        "an image the advisor can't read is no reason to drop it"
    );
    assert!(asked.lock().unwrap().is_empty());
    assert!(seen.borrow().is_empty(), "{:?}", seen.borrow());
}

#[tokio::test(flavor = "current_thread")]
async fn an_advisor_with_tool_use_reads_the_tool_history_with_the_sessions_tools() {
    let (main, _) = recording_stub(vec![
        ok(&call("c1", "read")),
        ok(&sse("Finished the work.", "stop")),
        ok(&sse("Finished the work.", "stop")),
    ])
    .await;
    let (strong, asked) = recording_stub(vec![
        ok(&billed("Read the file, then fix it.", 10)),
        ok(&billed("DONE", 10)),
    ])
    .await;
    let (sink, seen) = notes();
    let mut agent = orchestrated("orchestrator-tools", &main, Some(&strong), sink);
    agent.run("fix it", &[]).await.unwrap();
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "one plan and one review");
    let review: Value = serde_json::from_str(&asked[1]).unwrap();
    assert_eq!(
        review["tools"].as_array().map(Vec::len),
        Some(1),
        "the history carries tool calls, so the tools go along: providers such as Anthropic reject one without the other"
    );
    let messages = review["messages"].as_array().unwrap();
    assert!(messages.iter().any(|m| m["role"] == "tool"), "{messages:?}");
    assert!(seen.borrow().is_empty(), "{:?}", seen.borrow());
}

#[tokio::test(flavor = "current_thread")]
async fn esc_while_the_orchestrator_plans_still_takes_the_prompt_back() {
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let strong = format!("http://{}", silent.local_addr().unwrap());
    let (sink, _) = notes();
    let original = sink.clone();
    let mut agent = orchestrated(
        "orchestrator-retract",
        "http://127.0.0.1:1",
        Some(&strong),
        sink,
    );
    tokio::select! {
        _ = agent.run("fix it", &[]) => panic!("the orchestrator never answers"),
        () = tokio::time::sleep(Duration::from_millis(200)) => {}
    }
    assert!(
        agent.retract().unwrap(),
        "no token came yet, so the prompt goes back"
    );
    assert!(Rc::ptr_eq(&agent.sink, &original));
    assert!(!agent.messages.iter().any(|m| m["content"] == "fix it"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_tool_only_orchestrator_answer_is_reported_and_dropped() {
    let tool_only = "data: {\"type\":\"response.output_item.added\",\"output_index\":0,\"item\":{\"type\":\"function_call\",\"call_id\":\"c1\",\"name\":\"advisor\",\"arguments\":\"\"}}\n\ndata: {\"type\":\"response.function_call_arguments.delta\",\"output_index\":0,\"delta\":\"{}\"}\n\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":90000,\"output_tokens\":33}}}\n\n";
    let (strong, asked) = recording_stub(vec![ok(tool_only)]).await;
    let (sink, seen) = notes();
    let mut agent = orchestrated(
        "orchestrator-retry-empty",
        "http://127.0.0.1:1",
        Some(&strong),
        sink,
    );
    Rc::get_mut(agent.advisor.as_mut().unwrap())
        .unwrap()
        .model
        .protocol = crate::config::Protocol::Responses;
    assert!(agent.orchestrate(Stage::Plan).await.is_none());
    assert!(agent.advisor.is_none());
    assert_eq!(asked.lock().unwrap().len(), 1);
    let body: Value = serde_json::from_str(&asked.lock().unwrap()[0]).unwrap();
    assert_eq!(body["tool_choice"], "none");
    assert_eq!(agent.stats.usage.prompt, 90_000);
    assert_eq!(agent.stats.usage.completion, 33);
    let entries: Vec<Value> = std::fs::read_to_string(&agent.session.log_path)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|entry| entry["type"] == "advisor")
        .collect();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["prompt"], 90_000);
    assert_eq!(entries[0]["completion"], 33);
    assert_eq!(entries[0]["is_error"], true);
    assert!(
        entries[0]["error"]
            .as_str()
            .unwrap()
            .contains("tool call instead of text"),
        "{}",
        entries[0]
    );
    assert!(
        seen.borrow()
            .iter()
            .any(|note| note.contains("tool call instead of text")),
        "{:?}",
        seen.borrow()
    );
}

#[tokio::test(flavor = "current_thread")]
async fn advice_reaches_the_ui_for_a_plan_and_an_unfinished_review_but_not_for_done() {
    let (main, _) = recording_stub(vec![
        ok(&sse("Working.", "stop")),
        ok(&sse("Working.", "stop")),
        ok(&sse("Working.", "stop")),
        ok(&sse("Working.", "stop")),
    ])
    .await;
    let (strong, _) = recording_stub(vec![
        ok(&billed("Read the file.", 10)),
        ok(&billed("Next: run the suite.", 10)),
        ok(&billed("DONE", 10)),
        ok(&billed("DONE", 10)),
    ])
    .await;
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sink: Sink = {
        let seen = seen.clone();
        Rc::new(move |event| {
            if let Event::Advice {
                stage, alias, text, ..
            } = event
            {
                seen.borrow_mut().push(format!("{stage}:{alias}:{text}"));
            }
        })
    };
    let mut agent = orchestrated("orchestrator-advice", &main, Some(&strong), sink);
    let (_, stop) = agent.run("fix it", &[]).await.unwrap();
    assert_eq!(stop, Stop::Completed);
    assert_eq!(
        seen.borrow().clone(),
        [
            "Plan:strong:Read the file.".to_string(),
            "Review:strong:Next: run the suite.".to_string()
        ]
    );
}
