use super::*;
use crate::agent::tests::{idle_agent, ok, recording_stub, sse, test_client_at};

fn billed(text: &str, prompt: u64) -> String {
    format!(
        "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{text}\"}},\"finish_reason\":\"stop\"}}]}}\n\ndata: {{\"choices\":[],\"usage\":{{\"prompt_tokens\":{prompt},\"completion_tokens\":5}}}}\n\ndata: [DONE]\n\n"
    )
}

fn billed_as(text: &str, prompt: u64, completion: u64, finish_reason: &str) -> String {
    format!(
        "data: {{\"choices\":[{{\"delta\":{{\"content\":\"{text}\"}},\"finish_reason\":\"{finish_reason}\"}}]}}\n\ndata: {{\"choices\":[],\"usage\":{{\"prompt_tokens\":{prompt},\"completion_tokens\":{completion}}}}}\n\ndata: [DONE]\n\n"
    )
}

fn responses_text(text: &str, prompt: u64, completion: u64) -> String {
    [
        json!({"type": "response.output_text.delta", "delta": text}),
        json!({"type": "response.completed", "response": {"usage": {"input_tokens": prompt, "output_tokens": completion}}}),
    ]
    .iter()
    .map(|event| format!("data: {event}\n\n"))
    .collect()
}

fn responses_tool_call(prompt: u64, completion: u64) -> String {
    [
        json!({"type": "response.output_item.added", "output_index": 0, "item": {"type": "function_call", "call_id": "c1", "name": "advisor", "arguments": ""}}),
        json!({"type": "response.function_call_arguments.delta", "output_index": 0, "delta": "{}"}),
        json!({"type": "response.completed", "response": {"usage": {"input_tokens": prompt, "output_tokens": completion}}}),
    ]
    .iter()
    .map(|event| format!("data: {event}\n\n"))
    .collect()
}

fn responses_truncated(prompt: u64, completion: u64) -> String {
    format!(
        "data: {}\n\n",
        json!({"type": "response.incomplete", "response": {"incomplete_details": {"reason": "max_output_tokens"}, "usage": {"input_tokens": prompt, "output_tokens": completion}}})
    )
}

fn advisor_call(id: &str) -> String {
    format!(
        "data: {{\"choices\":[{{\"delta\":{{\"tool_calls\":[{{\"index\":0,\"id\":\"{id}\",\"function\":{{\"name\":\"advisor\",\"arguments\":\"{{}}\"}}}}]}}}}]}}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"tool_calls\"}}]}}\n\ndata: [DONE]\n\n"
    )
}

fn advised_agent(name: &str, main: &str, advisor: Option<&str>) -> Agent {
    let mut agent = idle_agent(name, Controls::default(), Rc::new(|_| {}));
    Rc::get_mut(&mut agent.client).unwrap().model.base_url = main.to_string();
    agent.tools = Rc::new(vec![tools::advisor_definition()]);
    if let Some(url) = advisor {
        agent.set_advisor(test_client_at("strong", url));
    }
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent
}

fn tool_results(agent: &Agent) -> Vec<&str> {
    agent
        .messages
        .iter()
        .filter(|m| m["role"] == "tool")
        .filter_map(|m| m["content"].as_str())
        .collect()
}

fn log_types(agent: &Agent) -> Vec<String> {
    std::fs::read_to_string(&agent.session.log_path)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|entry| entry["type"].as_str().map(String::from))
        .collect()
}

pub(crate) fn log_stages(agent: &Agent) -> Vec<Value> {
    std::fs::read_to_string(&agent.session.log_path)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|entry| entry["type"] == "advisor")
        .map(|entry| entry["stage"].clone())
        .collect()
}

#[test]
fn an_advisor_entry_logs_cached_as_null_when_no_cache_count_came() {
    let mut agent = idle_agent("advisor-cached-null", Controls::default(), Rc::new(|_| {}));
    let logged = |agent: &Agent| {
        std::fs::read_to_string(&agent.session.log_path)
            .unwrap()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|entry| entry["type"] == "advisor")
            .map(|entry| entry["cached"].clone())
            .collect::<Vec<_>>()
    };
    let unreported = Usage {
        prompt: 1_000,
        ..Usage::default()
    };
    let reported = Usage {
        prompt: 1_000,
        cached: 900,
        cache_reported: true,
        ..Usage::default()
    };
    agent.account_advisor(
        Stage::Plan,
        "strong",
        Some(&unreported),
        Duration::ZERO,
        None,
    );
    agent.account_advisor(
        Stage::Review,
        "strong",
        None,
        Duration::ZERO,
        Some("HTTP 429 rate limit"),
    );
    agent.account_advisor(Stage::Tool, "strong", Some(&reported), Duration::ZERO, None);
    assert_eq!(
        logged(&agent),
        [Value::Null, Value::Null, json!(900)],
        "no usage and no cache field are both null; a count is the number"
    );
    assert_eq!(
        log_stages(&agent),
        [json!("plan"), json!("review"), json!("tool")],
        "each entry names what asked the advisor"
    );
}

pub(crate) fn log_advisor_entries(agent: &Agent) -> Vec<Value> {
    std::fs::read_to_string(&agent.session.log_path)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|entry| entry["type"] == "advisor")
        .collect()
}

fn log_message_payloads(agent: &Agent) -> Vec<Value> {
    std::fs::read_to_string(&agent.session.log_path)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|entry| entry["type"] == "message")
        .map(|entry| entry["message"].clone())
        .collect()
}

#[test]
fn an_advisor_entry_logs_the_failure_reason_redacted_and_only_on_failure() {
    let mut agent = idle_agent("advisor-reasons", Controls::default(), Rc::new(|_| {}));
    agent.account_advisor(Stage::Plan, "strong", None, Duration::ZERO, None);
    agent.account_advisor(
        Stage::Review,
        "strong",
        None,
        Duration::ZERO,
        Some("HTTP 401: invalid\ntoken Bearer abc123SECRET, api_key=sk-test-123456, access_token=tok-99, APIKEY=kk-1"),
    );
    agent.account_advisor(
        Stage::Tool,
        "strong",
        None,
        Duration::ZERO,
        Some(&"x".repeat(600)),
    );
    let entries = log_advisor_entries(&agent);
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0]["is_error"], json!(false));
    assert!(entries[0].get("error").is_none());
    let reason = entries[1]["error"].as_str().unwrap();
    for secret in ["abc123SECRET", "sk-test-123456", "tok-99", "kk-1"] {
        assert!(!reason.contains(secret), "{secret} leaked in {reason}");
    }
    assert_eq!(reason.matches("[redacted]").count(), 4, "{reason}");
    assert!(!reason.contains('\n'), "{reason}");
    assert_eq!(entries[1]["is_error"], json!(true));
    let long = entries[2]["error"].as_str().unwrap();
    assert_eq!(long.len(), 500);
    assert_eq!(entries[2]["is_error"], json!(true));
}

#[test]
fn advisor_log_reason_redacts_repeated_bearer_url_and_json_secrets_in_one_pass() {
    let input = concat!(
        "Bearer tok-first-111, Bearer tok-second-222 and bearer tok-third-333; ",
        "https://gw.test/cb?api_key=URLKEY-111&ok=1&api_key=URLKEY-222&access_token=URLTOK-333&apikey=URLKEY-444 ",
        "{\"api_key\":\"JSON-111\",\"nested\":{\"apikey\": \"JSON-222\",\"access_token\":\"JSON-333\"},\"api_key\": \"JSON-444\"} ",
        "api_keys_count=4"
    );
    let cleaned = advisor_log_reason(input);
    for secret in [
        "tok-first-111",
        "tok-second-222",
        "tok-third-333",
        "URLKEY-111",
        "URLKEY-222",
        "URLTOK-333",
        "URLKEY-444",
        "JSON-111",
        "JSON-222",
        "JSON-333",
        "JSON-444",
    ] {
        assert!(!cleaned.contains(secret), "{secret} leaked in {cleaned}");
    }
    assert_eq!(cleaned.matches("[redacted]").count(), 11, "{cleaned}");
    assert!(
        cleaned.contains("ok=1") && cleaned.contains("api_keys_count=4"),
        "{cleaned}"
    );

    let empty = advisor_log_reason("bearer  api_key= api_key: \"\" Bearer real-tok-1");
    assert!(
        empty.contains("api_key: \"\"") && !empty.contains("real-tok-1"),
        "{empty}"
    );

    let outer_json = r#"{"error":{"message":"body {\"access_token\":\"JSONTOK-EEE555\",\"access_token\":\"JSONTOK-FFF666\"} and {\"api_key\":\"ESC-KEY-1\"}"}}"#;
    let from_body = advisor_log_reason(outer_json);
    for secret in ["JSONTOK-EEE555", "JSONTOK-FFF666", "ESC-KEY-1"] {
        assert!(
            !from_body.contains(secret),
            "{secret} leaked in {from_body}"
        );
    }
    assert_eq!(from_body.matches("[redacted]").count(), 3, "{from_body}");

    let empty_esc = advisor_log_reason(r#"{\"a\":\"\",\"access_token\":\"REAL-TOK\"}"#);
    assert!(!empty_esc.contains("REAL-TOK"), "{empty_esc}");
}

#[test]
fn the_advisor_reads_the_history_with_its_own_call_marked_and_the_note_last() {
    let history = vec![
        json!({"role": "system", "content": "sys"}),
        json!({"role": "user", "content": "fix the bug"}),
        json!({"role": "assistant", "tool_calls": [
            {"id": "r", "type": "function", "function": {"name": "read", "arguments": "{}"}},
            {"id": "a", "type": "function", "function": {"name": "advisor", "arguments": "{}"}},
            {"id": "w", "type": "function", "function": {"name": "write", "arguments": "{}"}},
        ]}),
        json!({"role": "tool", "tool_call_id": "r", "content": "file text"}),
    ];
    let request = advisor_request(&history);
    assert_eq!(&request[..4], &history[..], "the history goes as sent");
    assert_eq!(request[4]["tool_call_id"], "a");
    assert_eq!(request[4]["content"], ASKING);
    assert_eq!(request[5]["tool_call_id"], "w");
    assert_eq!(request[5]["content"], NOT_RUN);
    assert_eq!(request[6], json!({"role": "user", "content": ADVISOR_NOTE}));
    assert_eq!(request.len(), 7);
}

#[test]
fn empty_advice_is_an_error_and_advice_is_attributed() {
    assert!(advice_output("strong", "  \n").is_error);
    let output = advice_output("strong", "Check the empty case.\nThen test.");
    assert!(!output.is_error);
    assert!(
        output.text.starts_with("Advice from strong"),
        "{}",
        output.text
    );
    assert!(output.text.ends_with("Check the empty case.\nThen test."));
    assert_eq!(output.brief, "strong · 2 lines");
    assert_eq!(
        output.display.as_deref(),
        Some("Check the empty case.\nThen test.")
    );
}

#[tokio::test(flavor = "current_thread")]
async fn advice_is_the_calls_result_and_the_advisor_is_billed_apart() {
    let (main, _) = recording_stub(vec![ok(&advisor_call("a1")), ok(&billed("Done.", 1200))]).await;
    let (strong, asked) = recording_stub(vec![ok(&billed("Check the empty case.", 90_000))]).await;
    let mut agent = advised_agent("advisor-happy", &main, Some(&strong));
    let (text, stop) = agent.run("fix it", &[]).await.unwrap();
    assert_eq!((text.as_str(), stop), ("Done.", Stop::Completed));
    let results = tool_results(&agent);
    assert_eq!(results.len(), 1);
    assert!(
        results[0].starts_with("Advice from strong"),
        "{}",
        results[0]
    );
    assert!(
        results[0].ends_with("Check the empty case."),
        "{}",
        results[0]
    );
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1, "one request to the advisor");
    let body: Value = serde_json::from_str(&asked[0]).unwrap();
    let messages = body["messages"].as_array().unwrap();
    assert_eq!(messages.last().unwrap()["content"], ADVISOR_NOTE);
    assert!(
        messages.iter().any(|m| m["content"]
            .as_str()
            .is_some_and(|text| text.ends_with("fix it"))),
        "the advisor reads the user's request: {messages:?}"
    );
    assert!(
        messages.iter().any(|m| m["content"] == ASKING),
        "its own call has a result in its copy: {messages:?}"
    );
    assert!(
        !agent.messages.iter().any(|m| m["content"] == ADVISOR_NOTE),
        "the note never reaches the session's history"
    );
    let types = log_types(&agent);
    assert_eq!(
        types.iter().filter(|t| *t == "advisor").count(),
        1,
        "{types:?}"
    );
    assert_eq!(log_stages(&agent), ["tool"], "the tool's entry says so");
    assert_eq!(
        types.iter().filter(|t| *t == "usage").count(),
        2,
        "only the main model's requests are `usage`, which a resume reads context from: {types:?}"
    );
    assert_eq!(
        agent.stats.context, 1200,
        "the advisor's prompt is not this session's context"
    );
    assert_eq!(
        agent.stats.usage.prompt, 91_200,
        "its tokens still count in the totals"
    );
    let report = crate::session::load_reported(&agent.session.log_path).unwrap();
    assert_eq!(report.skipped, 0);
    assert_eq!(
        report.loaded.context, 1200,
        "a resume reads the session's own context"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_failing_or_truncated_advisor_is_an_error_result_and_the_turn_goes_on() {
    let refused = "HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\nconnection: close\r\n\r\n{\"error\":{\"message\":\"model overloaded\"}}".to_string();

    let (strong, _) = recording_stub(vec![
        refused.clone(),
        refused,
        ok(&billed_as("", 700, 33, "length")),
    ])
    .await;
    let (main, _) = recording_stub(vec![
        ok(&advisor_call("a1")),
        ok(&advisor_call("a2")),
        ok(&sse("Done anyway.", "stop")),
    ])
    .await;
    let mut agent = advised_agent("advisor-fails", &main, Some(&strong));
    let (text, stop) = agent.run("fix it", &[]).await.unwrap();
    assert_eq!((text.as_str(), stop), ("Done anyway.", Stop::Completed));
    let results = tool_results(&agent);
    assert!(
        results[0].contains("couldn't answer") && results[0].contains("model overloaded"),
        "{}",
        results[0]
    );
    assert!(
        results[1].contains("couldn't answer") && results[1].contains("output limit"),
        "{}",
        results[1]
    );
    assert_eq!(
        agent.stats.usage.completion, 33,
        "the truncated advisor reply was still billed"
    );
    let types = log_types(&agent);
    assert_eq!(
        types.iter().filter(|t| *t == "advisor").count(),
        2,
        "{types:?}"
    );
    let entries = log_advisor_entries(&agent);
    assert!(
        entries[0]["error"]
            .as_str()
            .unwrap()
            .contains("model overloaded"),
        "{}",
        entries[0]
    );
    assert!(
        entries[1]["error"]
            .as_str()
            .unwrap()
            .contains("output limit"),
        "{}",
        entries[1]
    );
    assert_eq!(
        Value::Array(log_message_payloads(&agent)),
        Value::Array((*agent.messages).clone())
    );
    let report = crate::session::load_reported(&agent.session.log_path).unwrap();
    assert_eq!(report.skipped, 0);
}

#[tokio::test(flavor = "current_thread")]
async fn chatgpt_responses_advice_is_text_only_and_billed_even_when_invalid() {
    let (strong, asked) = recording_stub(vec![
        ok(&responses_text("Check the empty case.", 90_000, 5)),
        ok(&responses_tool_call(80_000, 33)),
        ok(&responses_truncated(70_000, 33)),
    ])
    .await;
    let mut agent = advised_agent("advisor-responses", "http://127.0.0.1:1", Some(&strong));
    Rc::get_mut(agent.advisor.as_mut().unwrap())
        .unwrap()
        .model
        .protocol = crate::config::Protocol::Responses;

    let normal = agent.consult_advisor().await;
    assert!(!normal.is_error && normal.text.ends_with("Check the empty case."));
    let tool_only = agent.consult_advisor().await;
    assert!(
        tool_only.is_error
            && tool_only.text.contains("tool call instead of text")
            && tool_only.text.contains("33 output tokens"),
        "{}",
        tool_only.text
    );
    let truncated = agent.consult_advisor().await;
    assert!(
        truncated.is_error
            && truncated.text.contains("output limit")
            && truncated.text.contains("33 output tokens"),
        "{}",
        truncated.text
    );

    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 3);
    for body in asked.iter() {
        let body: Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["tool_choice"], "none");
        assert!(body["input"].is_array());
    }
    let entries: Vec<Value> = std::fs::read_to_string(&agent.session.log_path)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|entry| entry["type"] == "advisor")
        .collect();
    assert_eq!(entries.len(), 3);
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry["prompt"].clone())
            .collect::<Vec<_>>(),
        [json!(90_000), json!(80_000), json!(70_000)]
    );
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry["completion"].clone())
            .collect::<Vec<_>>(),
        [json!(5), json!(33), json!(33)]
    );
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry["is_error"].clone())
            .collect::<Vec<_>>(),
        [json!(false), json!(true), json!(true)]
    );
    assert!(entries[0].get("error").is_none(), "{}", entries[0]);
    assert!(
        entries[1]["error"]
            .as_str()
            .unwrap()
            .contains("tool call instead of text")
    );
    assert!(
        entries[2]["error"]
            .as_str()
            .unwrap()
            .contains("output limit")
    );
    assert_eq!(agent.stats.usage.prompt, 240_000);
    assert_eq!(agent.stats.usage.completion, 71);
}

#[tokio::test(flavor = "current_thread")]
async fn a_tool_only_advisor_answer_is_not_retried() {
    let (strong, asked) = recording_stub(vec![ok(&advisor_call("unexpected"))]).await;
    let (main, _) = recording_stub(vec![ok(&advisor_call("a1")), ok(&sse("Done.", "stop"))]).await;
    let mut agent = advised_agent("advisor-retry-empty", &main, Some(&strong));
    let (text, _) = agent.run("fix it", &[]).await.unwrap();
    assert_eq!(text, "Done.");
    assert_eq!(asked.lock().unwrap().len(), 1);
    for body in asked.lock().unwrap().iter() {
        let body: Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["tool_choice"], "none");
    }
    let result = &tool_results(&agent)[0];
    assert!(
        result.contains("couldn't answer") && result.contains("tool call instead of text"),
        "{result}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn advice_that_changes_is_never_blocked_as_a_repeat() {
    let (strong, asked) = recording_stub(vec![
        ok(&sse("First advice.", "stop")),
        ok(&sse("Second advice.", "stop")),
        ok(&sse("Third advice.", "stop")),
    ])
    .await;
    let (main, _) = recording_stub(vec![
        ok(&advisor_call("a1")),
        ok(&advisor_call("a2")),
        ok(&advisor_call("a3")),
        ok(&sse("Done.", "stop")),
    ])
    .await;
    let mut agent = advised_agent("advisor-repeat", &main, Some(&strong));
    agent.run("fix it", &[]).await.unwrap();
    assert_eq!(
        asked.lock().unwrap().len(),
        3,
        "every call reached the advisor"
    );
    let results = tool_results(&agent);
    assert!(results[2].ends_with("Third advice."), "{results:?}");
    assert!(
        !agent.messages.iter().any(|m| m["content"]
            .as_str()
            .is_some_and(|text| text.contains("exact advisor call"))),
        "advice that changed is not a repetition"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn without_an_advisor_or_below_the_main_session_the_call_says_so() {
    let mut agent = advised_agent("advisor-none", "http://127.0.0.1:1", None);
    let output = agent.consult_advisor().await;
    assert!(
        output.is_error && output.text.contains("/advisor"),
        "{}",
        output.text
    );
    agent.set_advisor(test_client_at("strong", "http://127.0.0.1:1"));
    agent.depth = 1;
    let output = agent.consult_advisor().await;
    assert!(
        output.is_error && output.text.contains("main session"),
        "{}",
        output.text
    );
    agent.depth = 0;
    agent.clear_advisor();
    assert!(
        agent
            .consult_advisor()
            .await
            .text
            .contains("No advisor is available")
    );
    assert!(
        agent.has_advisor_tool(),
        "turning it off keeps the session's tools as they are"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_conversation_larger_than_the_advisors_window_is_not_sent() {
    let mut agent = advised_agent("advisor-window", "http://127.0.0.1:1", None);
    let mut advisor = test_client_at("strong", "http://127.0.0.1:1");
    advisor.model.context_window = Some(1000);
    agent.set_advisor(advisor);
    agent.stats.context = 5000;
    let output = agent.consult_advisor().await;
    assert!(
        output.is_error && output.text.contains("context window"),
        "{}",
        output.text
    );
}
