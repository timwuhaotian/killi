use super::*;

fn capture() -> (Sink, Rc<RefCell<String>>) {
    let printed = Rc::new(RefCell::new(String::new()));
    let output = printed.clone();
    let sink: Sink = Rc::new(move |event| {
        if let Event::Text(text) = event {
            output.borrow_mut().push_str(&text);
        }
    });
    (sink, printed)
}

#[tokio::test(flavor = "current_thread")]
async fn a_rejected_answer_is_replaced_in_both_one_shot_outputs_but_not_in_history() {
    let (main, sent) = recording_stub(vec![
        ok(&sse("Tests passed.", "stop")),
        ok(&sse("All checks ", "length")),
        ok(&sse("were green.", "stop")),
        ok(&sse("Tests failed. ", "length")),
        ok(&sse("One assertion failed.", "stop")),
    ])
    .await;
    let (strong, asked) = recording_stub(vec![
        ok(&billed("Report the test outcome.", 10)),
        ok(&billed("The log shows a failure. Correct the report.", 10)),
        ok(&billed("DONE", 10)),
    ])
    .await;
    let (sink, printed) = capture();
    let mut agent = orchestrated("review-replace", &main, Some(&strong), sink);
    let (text, stop) = agent.run("summarize the test log", &[]).await.unwrap();
    assert_eq!(stop, Stop::Completed);
    assert_eq!(text, "Tests failed. One assertion failed.");
    assert_eq!(printed.borrow().as_str(), text);
    assert_eq!(asked.lock().unwrap().len(), 3);
    let request: Value = serde_json::from_str(&sent.lock().unwrap()[3]).unwrap();
    let messages = request["messages"].as_array().unwrap();
    assert!(
        messages.last().unwrap()["content"]
            .as_str()
            .unwrap()
            .contains("complete corrected answer")
    );
    let logged = crate::session::load(&agent.session.log_path).unwrap();
    let replies: Vec<_> = logged
        .messages
        .iter()
        .filter(|m| m["role"] == "assistant")
        .map(|m| m["content"].as_str().unwrap())
        .collect();
    assert_eq!(
        replies,
        [
            "Tests passed.",
            "All checks ",
            "were green.",
            "Tests failed. ",
            "One assertion failed."
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_short_correction_after_a_split_draft_goes_straight_to_review() {
    let (main, sent) = recording_stub(vec![
        ok(&sse("Tests ", "length")),
        ok(&sse("passed.", "stop")),
        ok(&sse("Tests failed.", "stop")),
        ok(&sse("See above.", "stop")),
    ])
    .await;
    let (strong, asked) = recording_stub(vec![
        ok(&billed("Report the result.", 10)),
        ok(&billed("Correct the result.", 10)),
        ok(&billed("DONE", 10)),
    ])
    .await;
    let (sink, printed) = capture();
    let mut agent = orchestrated("review-short", &main, Some(&strong), sink);
    let (text, stop) = agent.run("report", &[]).await.unwrap();
    assert_eq!((text.as_str(), stop), ("Tests failed.", Stop::Completed));
    assert_eq!(printed.borrow().as_str(), text);
    assert_eq!(sent.lock().unwrap().len(), 3);
    assert_eq!(asked.lock().unwrap().len(), 3);
}

#[tokio::test(flavor = "current_thread")]
async fn a_done_review_keeps_the_report_before_task_bookkeeping() {
    let report = "Two findings. ".repeat(16);
    let done = json!({"todos":[{"content":"review", "status":"completed"}]});
    let update = json!({"choices":[{"delta":{"tool_calls":[{
        "index":0,"id":"t","function":{"name":"todo_write","arguments":done.to_string()}
    }]},"finish_reason":"tool_calls"}]});
    let (main, _) = recording_stub(vec![
        ok(&sse(&report, "stop")),
        ok(&format!("data: {update}\n\ndata: [DONE]\n\n")),
        ok(&sse("List closed.", "stop")),
    ])
    .await;
    let (strong, _) = recording_stub(vec![
        ok(&billed("Report the findings.", 10)),
        ok(&billed("DONE", 10)),
    ])
    .await;
    let (sink, printed) = capture();
    let mut agent = orchestrated("review-tasks", &main, Some(&strong), sink);
    let open = json!({"todos":[{"content":"review","status":"in_progress"}]});
    assert!(!agent.todo_write(&open).is_error);
    let (text, stop) = agent.run("review", &[]).await.unwrap();
    assert_eq!(stop, Stop::Completed);
    assert_eq!(agent.todos[0].status, "completed");
    assert_eq!(text, format!("{}\n\nList closed.", report.trim()));
    assert_eq!(printed.borrow().as_str(), text);
}
