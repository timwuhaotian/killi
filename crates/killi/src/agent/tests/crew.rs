use super::*;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

async fn concurrent_stub(hold: Duration) -> (String, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let live = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let peak_out = peak.clone();
    let live_out = live.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let live = live.clone();
            let peak = peak.clone();
            tokio::spawn(async move {
                live.fetch_add(1, Ordering::SeqCst);
                peak.fetch_max(live.load(Ordering::SeqCst), Ordering::SeqCst);
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    if buffer.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                    match socket.read(&mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => buffer.extend_from_slice(&chunk[..n]),
                    }
                }
                tokio::time::sleep(hold).await;
                let body = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{}",
                    sse("done Status: ready", "stop")
                );
                let _ = socket.write_all(body.as_bytes()).await;
                let _ = socket.shutdown().await;
                live.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
    (url, peak_out, live_out)
}

#[tokio::test(flavor = "current_thread")]
async fn an_interrupted_swarm_resumes_only_unfinished_members_in_the_background() {
    let tool = |name: &str, args: Value| {
        let chunk = json!({"choices": [{"delta": {"tool_calls": [{
            "index": 0, "id": "call", "type": "function",
            "function": {"name": name, "arguments": args.to_string()}
        }]}, "finish_reason": "tool_calls"}]});
        ok(&format!("data: {chunk}\n\ndata: [DONE]\n\n"))
    };
    let (url, seen) = recording_stub(vec![
        tool(
            "agent_swarm",
            json!({"description": "review", "prompt_template": "Review {{item}}", "items": ["alpha", "beta", "gamma"]}),
        ),
        ok(&sse("alpha findings\\nStatus: ready", "stop")),
        tool(
            "todo_write",
            json!({"todos": [{"content": "beta checkpoint", "status": "in_progress"}]}),
        ),
        ok(&sse("discarded reply", "stop")),
        ok(&sse("beta findings\\nStatus: ready", "stop")),
        ok(&sse("gamma findings\\nStatus: ready", "stop")),
    ])
    .await;
    let controls = Controls {
        interactive: true,
        ..Controls::default()
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    controls.background.borrow_mut().attach(tx);
    let mut agent = idle_agent("swarm-resume", controls.clone(), Rc::new(|_| {}));
    agent.swarm_parallel.set(1);
    agent.client = Rc::new(test_client_at("primary", &url));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    tokio::select! {
        biased;
        () = async {
            while seen.lock().unwrap().len() < 4 {
                tokio::task::yield_now().await;
            }
        } => {}
        _ = agent.run("review the files", &[]) => panic!("swarm finished before interruption"),
        () = tokio::time::sleep(Duration::from_secs(5)) => panic!("beta never reached its checkpoint"),
    }
    agent.recover().unwrap();
    assert!(agent.has_paused_swarm());
    assert!(rx.try_recv().is_err());
    let id = agent.resume_swarm().unwrap();
    assert!(!agent.has_paused_swarm());
    assert!(agent.resume_swarm().is_err());
    assert_eq!(rx.try_recv().unwrap().await, id);
    assert!(rx.try_recv().is_err());
    let requests = seen.lock().unwrap();
    assert_eq!(requests.len(), 6);
    assert!(requests[4].contains("beta checkpoint"));
    assert_eq!(requests[4].matches("Review beta").count(), 1);
    assert!(requests[5].contains("Review gamma"));
    assert!(requests[4..].iter().all(|r| !r.contains("Review alpha")));
    let background = controls.background.borrow();
    let (report, failed) = background.tasks[&id].report.as_ref().unwrap();
    assert!(!failed, "{report}");
    for item in ["alpha", "beta", "gamma"] {
        assert!(report.contains(&format!("{item} findings")), "{report}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_swarm_runs_swarm_parallel_members_at_once() {
    let (url, peak, live_out) = concurrent_stub(Duration::from_millis(300)).await;
    let mut agent = idle_agent("swarm-parallel", Controls::default(), Rc::new(|_| {}));
    agent.swarm_parallel.set(32);
    agent.client = Rc::new(test_client_at("primary", &url));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    let items: Vec<String> = (1..=12).map(|n| n.to_string()).collect();
    let call = ToolCall {
        extra_content: None,
        id: "s1".into(),
        name: "agent_swarm".into(),
        arguments: json!({"prompt_template": "Do {{item}}.", "items": items}).to_string(),
    };
    let output = agent.run_swarm("s1", &call).await;
    assert!(!output.is_error, "{}", output.text);
    assert_eq!(live_out.load(Ordering::SeqCst), 0, "every member ended");
    assert!(
        peak.load(Ordering::SeqCst) >= 10,
        "expected ~12 at once, got {}",
        peak.load(Ordering::SeqCst)
    );
}
