use super::*;
use crate::agent::tests::{idle_agent, sse, stub_replies, test_client_at};

async fn compactable(name: &str, replies: usize) -> Agent {
    let fake = r#"<request>\ninvented\n</request>"#;
    let url = stub_replies(vec![sse(fake, "stop"); replies]).await;
    let mut agent = idle_agent(name, Controls::default(), Rc::new(|_| {}));
    agent.client = Rc::new(test_client_at("primary", &url));
    agent
        .push(json!({"role": "system", "content": "sys"}))
        .unwrap();
    agent
}

fn push_request(agent: &mut Agent, text: &str) {
    agent
        .push(json!({"role": "user", "content": text}))
        .unwrap();
}

fn fill(agent: &mut Agent, batch: usize) {
    for n in 0..KEPT_PROMPTS_CHARS / KEPT_PROMPT_CHARS {
        push_request(
            agent,
            &format!("{batch}:{n} {}", "x".repeat(KEPT_PROMPT_CHARS - 6)),
        );
    }
}

fn earlier(agent: &Agent) -> &str {
    let summary = agent.messages[1]["content"].as_str().unwrap();
    let header = summary.split_once("<user-requests>").unwrap().0;
    assert!(header.len() < 1024);
    header
        .lines()
        .find_map(|line| line.strip_prefix("Earlier user requests: "))
        .unwrap()
}

#[tokio::test(flavor = "current_thread")]
async fn moving_a_cut_request_offscreen_keeps_the_original_spill() {
    let mut agent = compactable("compact-old-cut", 2).await;
    let long = format!("{}only in original", "文".repeat(5000));
    push_request(&mut agent, &long);
    agent.compact(None).await.unwrap();
    let cut = agent.user_prompts().remove(0);
    let (_, path) = cut.split_once("the whole request is saved at ").unwrap();
    let path = path.strip_suffix(']').unwrap();
    fill(&mut agent, 1);
    agent.compact(None).await.unwrap();
    let saved = std::fs::read_to_string(earlier(&agent)).unwrap();
    assert!(saved.contains(&cut));
    assert_eq!(std::fs::read_to_string(path).unwrap(), long);
}

#[tokio::test(flavor = "current_thread")]
async fn an_unwritable_spill_directory_leaves_an_honest_warning() {
    let mut agent = compactable("compact-spill-failed", 2).await;
    std::fs::write(&agent.session.dir, "occupied").unwrap();
    push_request(&mut agent, "oldest");
    fill(&mut agent, 1);
    push_request(&mut agent, &"y".repeat(5000));
    for _ in 0..2 {
        agent.compact(None).await.unwrap();
        let summary = agent.messages[1]["content"].as_str().unwrap();
        assert!(summary.contains("could not be saved"));
        assert!(!summary.contains("Earlier user requests:"));
        assert!(!summary.contains("is saved at"));
        assert!(
            agent
                .user_prompts()
                .last()
                .unwrap()
                .ends_with("1000 characters cut]")
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn repeated_compaction_after_resume_keeps_the_oldest_requests_reachable() {
    let mut agent = compactable("compact-archive", 4).await;
    push_request(&mut agent, "withdrawn");
    agent.pending_prompt = Some(PendingPrompt {
        at: 1,
        count: 1,
        notes: Vec::new(),
    });
    assert!(agent.retract().unwrap());
    let oldest = format!("oldest\n{}END", "文".repeat(5000));
    push_request(&mut agent, &oldest);
    fill(&mut agent, 1);
    agent.compact(None).await.unwrap();
    let first = earlier(&agent).to_string();
    assert_eq!(
        Path::new(&first).parent(),
        Some(agent.session.dir.as_path())
    );
    let saved = std::fs::read_to_string(&first).unwrap();
    assert!(saved.contains(&oldest));
    assert!(!saved.contains("withdrawn"));
    assert!(
        !agent.messages[1]["content"]
            .as_str()
            .unwrap()
            .contains("oldest")
    );
    assert_eq!(agent.user_prompts().len(), 20);

    agent.messages = Rc::new(
        crate::session::load(&agent.session.log_path)
            .unwrap()
            .messages,
    );
    agent.compact(None).await.unwrap();
    assert_eq!(earlier(&agent), first);
    for batch in 2..=3 {
        fill(&mut agent, batch);
        agent.compact(None).await.unwrap();
        agent.messages = Rc::new(
            crate::session::load(&agent.session.log_path)
                .unwrap()
                .messages,
        );
        let index = std::fs::read_to_string(earlier(&agent)).unwrap();
        assert_eq!(index.lines().next(), Some(first.as_str()));
        assert_eq!(index.lines().count(), batch);
        for (n, path) in index.lines().enumerate().skip(1) {
            let text = std::fs::read_to_string(path).unwrap();
            assert!(text.contains(&format!("{n}:0 ")));
            assert!(!text.contains("invented"));
        }
        assert_eq!(agent.user_prompts().len(), 20);
    }
}
