#[test]
fn prune_keeps_the_newest_and_the_current_session_and_removes_the_rest_with_their_folders() {
    let root = std::env::temp_dir().join(format!("killi-prune-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (a, b) = (root.join("-p-one"), root.join("-p-two"));
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    let logs = [
        a.join("1-1.jsonl"),
        a.join("2-2.jsonl"),
        b.join("3-3.jsonl"),
        b.join("4-4.jsonl"),
    ];
    for (i, log) in logs.iter().enumerate() {
        fs::write(log, "x".repeat(100)).unwrap();
        let when = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000 + i as u64 * 60);
        File::options()
            .write(true)
            .open(log)
            .unwrap()
            .set_modified(when)
            .unwrap();
    }
    fs::create_dir_all(a.join("1-1")).unwrap();
    fs::write(a.join("1-1/agent-1.jsonl"), "y".repeat(50)).unwrap();
    let newest: Vec<PathBuf> = list_all_in(&root).into_iter().map(|(p, _)| p).collect();
    assert_eq!(
        newest,
        [
            logs[3].clone(),
            logs[2].clone(),
            logs[1].clone(),
            logs[0].clone()
        ]
    );

    let pruned = prune_in(&root, 1, &logs[1]).unwrap();
    assert_eq!(
        pruned,
        Pruned {
            sessions: 2,
            bytes: 250
        }
    );
    assert!(
        logs[3].exists() && logs[1].exists(),
        "the newest and the current stay"
    );
    assert!(!logs[0].exists() && !logs[2].exists() && !a.join("1-1").exists());
    assert!(a.exists() && b.exists());
    assert_eq!(prune_in(&root, 0, &logs[1]).unwrap().sessions, 1);
    assert!(!b.exists(), "a project folder left empty goes too");
    fs::remove_dir_all(root).unwrap();
}

use super::*;
use serde_json::json;

#[test]
fn prune_cancellation_stops_before_the_next_session() {
    let root = std::env::temp_dir().join(format!("killi-prune-cancel-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let project = root.join("-p");
    fs::create_dir_all(&project).unwrap();
    let logs = [
        project.join("1-1.jsonl"),
        project.join("2-2.jsonl"),
        project.join("3-3.jsonl"),
    ];
    for log in &logs {
        fs::write(log, "x").unwrap();
    }
    let old: Vec<PathBuf> = list_all_in(&root)
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    assert_eq!(old.len(), 3);
    let checks = std::cell::Cell::new(0);
    let cancelled = || {
        checks.set(checks.get() + 1);
        checks.get() >= 3
    };
    let pruned = prune_in_cancellable(&root, 0, Path::new("nowhere"), &cancelled).unwrap();
    assert_eq!(pruned.sessions, 1);
    assert_eq!(pruned.bytes, 1);
    assert!(!old[0].exists());
    assert!(old[1].exists() && old[2].exists());
    fs::remove_dir_all(root).unwrap();
}

fn loaded(messages: Vec<Value>) -> Loaded {
    Loaded {
        messages,
        tools: HashMap::new(),
        swarms: HashMap::new(),
        agents: HashMap::new(),
        context: 0,
        floor: 0,
        version: None,
        choice: Choice::default(),
        worker_override: false,
        goal: None,
        todos: None,
        recap: None,
        background: Default::default(),
        last_task: 0,
    }
}

#[test]
fn a_resumed_session_shows_prompts_text_and_tool_calls_in_order() {
    let mut log = loaded(vec![
        json!({"role": "system", "content": "sys"}),
        json!({"role": "user", "content": "<system-reminder>note</system-reminder>\n\nfix it"}),
        json!({"role": "assistant", "content": "Looking.", "tool_calls": [
            {"id": "c1", "type": "function", "function": {"name": "bash", "arguments": "{\"command\":\"cd /w && ls\"}"}},
            {"id": "c2", "type": "function", "function": {"name": "read", "arguments": "{\"path\":\"/w/a.rs\"}"}},
        ]}),
        json!({"role": "tool", "tool_call_id": "c1", "content": "a\nb\n[Command exited with code 2]"}),
        json!({"role": "tool", "tool_call_id": "c2", "content": "1\tfn main() {}"}),
        json!({"role": "user", "content": "<system-reminder>only a reminder</system-reminder>"}),
        json!({"role": "assistant", "content": "Done."}),
    ]);
    log.tools.insert(
        "c2".into(),
        ToolEnd {
            is_error: false,
            brief: "1 line".into(),
        },
    );
    let shown = replay(&log, Path::new("/w"), 10);
    assert_eq!(
        shown,
        [
            Replayed::Prompt("fix it".into()),
            Replayed::Text("Looking.".into()),
            Replayed::Tool {
                name: "bash".into(),
                summary: "bash ls".into(),
                output: "a\nb\n[Command exited with code 2]".into(),
                is_error: true,
                brief: "Command exited with code 2".into()
            },
            Replayed::Tool {
                name: "read".into(),
                summary: "read a.rs".into(),
                output: "1\tfn main() {}".into(),
                is_error: false,
                brief: "1 line".into()
            },
            Replayed::Text("Done.".into()),
        ]
    );
}

#[test]
fn a_replay_keeps_a_read_tools_name_for_its_icon() {
    let mut log = loaded(vec![
        json!({"role": "assistant", "content": "", "tool_calls": [
            {"id": "c1", "type": "function", "function": {"name": "read", "arguments": "{\"path\":\"/w/a.rs\"}"}},
        ]}),
        json!({"role": "tool", "tool_call_id": "c1", "content": "1\tfn main() {}"}),
    ]);
    log.tools.insert(
        "c1".into(),
        ToolEnd {
            is_error: false,
            brief: "1 line".into(),
        },
    );
    let shown = replay(&log, Path::new("/w"), 10);
    assert_eq!(
        shown,
        [Replayed::Tool {
            name: "read".into(),
            summary: "read a.rs".into(),
            output: "1\tfn main() {}".into(),
            is_error: false,
            brief: "1 line".into(),
        }]
    );
}

#[test]
fn a_replay_keeps_the_last_prompts_and_counts_the_rest() {
    let mut messages = vec![json!({"role": "system", "content": "sys"})];
    for n in 1..=4 {
        messages.push(json!({"role": "user", "content": format!("prompt {n}")}));
        messages.push(json!({"role": "assistant", "content": format!("answer {n}")}));
    }
    let shown = replay(&loaded(messages), Path::new("/w"), 2);
    assert_eq!(
        shown[0],
        Replayed::Note("2 earlier prompts not shown.".into())
    );
    assert_eq!(shown[1], Replayed::Prompt("prompt 3".into()));
    assert_eq!(shown.len(), 5);
}

#[test]
fn prompts_come_back_without_reminders() {
    assert_eq!(
        strip_reminders("<system-reminder>a</system-reminder>\n\nfix it"),
        Some("fix it")
    );
    assert_eq!(
        strip_reminders("<system-reminder>Plan mode is on.</system-reminder>"),
        None
    );
    let compacted = format!(
        "{COMPACTED_MARK} to save space.</system-reminder>\n\n<user-requests>\n<request>\none\n</request>\n<request>\ntwo\n</request>\n</user-requests>"
    );
    let messages = vec![
        json!({"role": "user", "content": compacted}),
        json!({"role": "user", "content": "three"}),
    ];
    assert_eq!(user_prompts(&messages), ["one", "two", "three"]);
}

#[test]
fn a_skill_run_comes_back_as_the_command_that_started_it() {
    let skill = "Use the pr-review skill for this.\n\n<skill name=\"pr-review\" folder=\"/s/pr-review\">\n---\nname: pr-review\n---\nReview it.\n</skill>";
    let files = "<system-reminder>The files the user named with @, as they are now:\n\n<file path=\"a.rs\">\nfn a() {}\n</file></system-reminder>";
    let messages = vec![
        json!({"role": "system", "content": "sys"}),
        json!({"role": "user", "content": format!("<system-reminder>Plan mode is on.</system-reminder>\n\n{skill}\n\nreview 42")}),
        json!({"role": "user", "content": format!("{skill}\n\nFollow the skill.")}),
        json!({"role": "user", "content": format!("{skill}\n\nlook at @a.rs\n\n{files}")}),
        json!({"role": "user", "content": format!("explain @a.rs\n\n{files}")}),
    ];
    let shown = [
        "/pr-review review 42",
        "/pr-review",
        "/pr-review look at @a.rs",
        "explain @a.rs",
    ];
    assert_eq!(user_prompts(&messages), shown);
    assert_eq!(
        replay(&loaded(messages), Path::new("/w"), 8),
        shown.map(|p| Replayed::Prompt(p.into()))
    );

    let cut = format!(
        "{COMPACTED_MARK} to save space.</system-reminder>\n\n<user-requests>\n<request>\nexplain @a.rs\n\n{}\n[… 900 characters cut]\n</request>\n<request>\n{}\n[… 900 characters cut]\n</request>\n</user-requests>",
        &files[..60],
        &skill[..60]
    );
    assert_eq!(
        user_prompts(&[json!({"role": "user", "content": cut})]),
        ["explain @a.rs", "/pr-review"]
    );
}

#[test]
fn load_restarts_at_a_compaction() {
    let dir = std::env::temp_dir().join(format!("killi-session-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("1-1.jsonl");
    let lines = [
        json!({"type": "session", "model": "m/x"}),
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
        json!({"type": "message", "message": {"role": "user", "content": "first"}}),
        json!({"type": "compaction", "messages": [{"role": "system", "content": "sys"}, {"role": "user", "content": "summary"}]}),
        json!({"type": "message", "message": {"role": "user", "content": "next"}}),
    ];
    fs::write(
        &path,
        lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
    )
    .unwrap();
    let loaded = load(&path).unwrap();
    assert_eq!(
        loaded.choice,
        Choice {
            model: Some("m/x".into()),
            effort: None
        }
    );
    let contents: Vec<_> = loaded
        .messages
        .iter()
        .map(|m| m["content"].as_str().unwrap())
        .collect();
    assert_eq!(contents, ["sys", "summary", "next"]);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scan_prompts_matches_a_full_load_without_parsing_tool_results() {
    let dir = std::env::temp_dir().join(format!("killi-scan-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("1-1.jsonl");
    let big = "x".repeat(200_000);
    let decoy = r#"{"role":"user","content":"not a message"}"#;
    let lines = [
        json!({"type": "session", "model": "user"}),
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
        json!({"type": "message", "message": {"role": "user", "content": "<system-reminder>note</system-reminder>\n\nfix it"}}),
        json!({"type": "message", "message": {"role": "assistant", "content": "on it", "tool_calls": [{"id": "c1", "type": "function", "function": {"name": "read", "arguments": "{}"}}]}}),
        json!({"type": "message", "message": {"role": "tool", "tool_call_id": "c1", "content": format!("{big} {decoy} compaction")}}),
        json!({"type": "usage", "prompt": 900}),
        json!({"type": "message", "message": {"role": "user", "content": "<system-reminder>only a reminder</system-reminder>"}}),
        json!({"type": "compaction", "messages": [{"role": "system", "content": "sys"}, {"role": "user", "content": "before"}]}),
        json!({"type": "message", "message": {"role": "user", "content": "after\nmore"}}),
    ];
    fs::write(
        &path,
        lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
    )
    .unwrap();
    let loaded = load(&path).unwrap();
    let prompts = user_prompts(&loaded.messages);
    assert_eq!(prompts, ["before", "after\nmore"]);
    assert_eq!(
        scan_prompts(&path),
        Some(("before".to_string(), "after".to_string(), 2))
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn scan_prompts_skips_logs_a_load_would_refuse_or_find_empty() {
    let dir = std::env::temp_dir().join(format!("killi-scan-skip-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, lines: Vec<Value>| {
        let path = dir.join(name);
        fs::write(
            &path,
            lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
        )
        .unwrap();
        path
    };
    let no_system = write(
        "a.jsonl",
        vec![json!({"type": "message", "message": {"role": "user", "content": "hi"}})],
    );
    assert!(load(&no_system).is_err());
    assert_eq!(scan_prompts(&no_system), None);
    let assistant_first = write(
        "b.jsonl",
        vec![
            json!({"type": "message", "message": {"role": "assistant", "content": "hi"}}),
            json!({"type": "message", "message": {"role": "user", "content": "yo"}}),
        ],
    );
    assert!(load(&assistant_first).is_err());
    assert_eq!(scan_prompts(&assistant_first), None);
    let reminders_only = write(
        "c.jsonl",
        vec![
            json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
            json!({"type": "message", "message": {"role": "user", "content": "<system-reminder>only a reminder</system-reminder>"}}),
        ],
    );
    assert!(load(&reminders_only).is_ok());
    assert_eq!(scan_prompts(&reminders_only), None);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn child_logs_skip_existing_names() {
    let root = std::env::temp_dir().join(format!("killi-child-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let parent = Session::open_new(root.join("1-1.jsonl")).unwrap();
    fs::create_dir_all(&parent.dir).unwrap();
    fs::write(parent.dir.join("agent-1.jsonl"), "taken").unwrap();
    let (first, used) = parent.child(1).unwrap();
    assert_eq!(used, 2);
    assert!(first.log_path.ends_with("agent-2.jsonl"));
    let (_, reused) = parent.child(1).unwrap();
    assert_eq!(reused, 3, "agent-2 now exists too");
    drop(first);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_folder_past_a_hundred_child_logs_still_gets_the_next_name() {
    let root = std::env::temp_dir().join(format!("killi-child-many-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let parent = Session::open_new(root.join("1-1.jsonl")).unwrap();
    fs::create_dir_all(&parent.dir).unwrap();
    for n in 1..=101 {
        fs::write(parent.dir.join(format!("agent-{n}.jsonl")), "taken").unwrap();
    }
    assert_eq!(parent.child_logs(), 101);
    let (child, used) = parent.child(1).unwrap();
    assert_eq!(used, 102, "the scan goes on past agent-100");
    assert!(child.log_path.ends_with("agent-102.jsonl"));
    let (_, next) = parent.child(used + 1).unwrap();
    assert_eq!(next, 103);
    drop(child);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn child_logs_counts_only_agent_logs() {
    let root = std::env::temp_dir().join(format!("killi-child-count-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let session = Session::open_new(root.join("1-1.jsonl")).unwrap();
    assert_eq!(session.child_logs(), 0, "no folder yet");
    fs::create_dir_all(&session.dir).unwrap();
    for name in [
        "agent-1.jsonl",
        "agent-2.jsonl",
        "agent-x.jsonl",
        "agent-3.txt",
        "task-1.jsonl",
        "result-1.txt",
    ] {
        fs::write(session.dir.join(name), "").unwrap();
    }
    assert_eq!(session.child_logs(), 2);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn discarding_removes_the_log_and_only_an_empty_folder() {
    let root = std::env::temp_dir().join(format!("killi-discard-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let empty = Session::open_new(root.join("1-1.jsonl")).unwrap();
    empty.discard();
    assert!(!root.join("1-1.jsonl").exists());
    let kept = Session::open_new(root.join("2-2.jsonl")).unwrap();
    fs::create_dir_all(&kept.dir).unwrap();
    fs::write(kept.dir.join("result-1.txt"), "saved output").unwrap();
    kept.discard();
    assert!(!root.join("2-2.jsonl").exists());
    assert!(kept.dir.join("result-1.txt").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_log_open_in_one_session_cannot_be_opened_again() {
    let dir = std::env::temp_dir().join(format!("killi-lock-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("1-1.jsonl");
    let mut one = Session::open_new(path.clone()).unwrap();
    one.record(&json!({"type": "message", "message": {"role": "system", "content": "sys"}}))
        .unwrap();

    assert!(is_locked(&path), "the log is locked while its session runs");
    match Session::open(&path) {
        Ok(_) => panic!("a log held by one session opened again"),
        Err(e) => assert!(e.to_string().starts_with("session is in use"), "{e:#}"),
    }
    drop(one);
    crate::test_temp::await_unlocked(&path);
    assert!(Session::open(&path).is_ok());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_lock_held_for_a_moment_does_not_read_as_a_running_session() {
    let dir = crate::test_temp::TempDir::new("killi-lock-moment");
    let path = dir.join("1-1.jsonl");
    fs::write(&path, "x\n").unwrap();

    #[cfg(windows)]
    let asking = Session::open(&path).unwrap();
    #[cfg(unix)]
    let asking = {
        let asking = File::open(&path).unwrap();
        asking.try_lock_shared().unwrap();
        asking
    };
    let asked = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(40));
        drop(asking);
    });
    let opened = Session::open(&path);
    asked.join().unwrap();
    assert!(opened.is_ok(), "{:#}", opened.err().unwrap());
}

#[test]
fn two_killis_asking_whether_a_log_is_locked_do_not_read_each_other_as_a_session() {
    let dir = crate::test_temp::TempDir::new("killi-lock-asked");
    let path = dir.join("1-1.jsonl");
    fs::write(&path, "x\n").unwrap();
    #[cfg(windows)]
    {
        let held = Session::open(&path).unwrap();
        assert!(is_locked(&path));
        drop(held);
        assert!(!is_locked(&path));
    }
    #[cfg(unix)]
    {
        let asking = {
            let asking = File::open(&path).unwrap();
            asking.try_lock_shared().unwrap();
            asking
        };
        assert!(!is_locked(&path));
        drop(asking);
        let held = Session::open(&path).unwrap();
        assert!(is_locked(&path));
        drop(held);
    }
}

#[test]
fn a_log_deleted_while_its_lock_was_waited_for_is_refused() {
    let dir = crate::test_temp::TempDir::new("killi-lock-deleted");
    let path = dir.join("1-1.jsonl");
    fs::write(&path, "x\n").unwrap();
    let file = File::open(&path).unwrap();
    fs::remove_file(&path).unwrap();
    let refused = lock(&file, &path).err().unwrap();
    assert!(
        refused.to_string().starts_with("session is gone"),
        "{refused:#}"
    );
}

#[test]
fn resume_locks_before_loading_and_holds_the_lock_until_dropped() {
    let dir = crate::test_temp::TempDir::new("killi-resume-lock");
    let path = dir.join("session.jsonl");
    fs::write(
        &path,
        format!(
            "{}\n",
            json!({"type": "message", "message": {"role": "system", "content": "sys"}})
        ),
    )
    .unwrap();
    let held = Session::open(&path).unwrap();
    assert!(
        Session::resume(&path)
            .err()
            .unwrap()
            .to_string()
            .starts_with("session is in use")
    );
    drop(held);
    crate::test_temp::await_unlocked(&path);
    let (session, report) = Session::resume(&path).unwrap();
    assert_eq!(report.loaded.messages.len(), 1);
    assert!(Session::open(&path).is_err());
    drop(session);
    crate::test_temp::await_unlocked(&path);
    assert!(Session::open(&path).is_ok());
}

#[test]
fn a_second_session_in_the_same_second_takes_the_next_name() {
    let root = std::env::temp_dir().join(format!("killi-names-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    let one = Session::create_in(&root).unwrap();
    let two = Session::create_in(&root).unwrap();
    assert_ne!(
        one.log_path, two.log_path,
        "the same second and pid don't share a log"
    );

    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let taken = root.join(format!("{secs}-{}.jsonl", std::process::id()));
    fs::write(&taken, "x").unwrap();
    let three = Session::create_in(&root).unwrap();
    assert_ne!(three.log_path, taken, "a name already used is skipped");
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn load_keeps_how_tools_ended_and_how_full_the_context_was() {
    let dir = std::env::temp_dir().join(format!("killi-ends-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("1-1.jsonl");
    let lines = [
        json!({"type": "session", "model": "m/x", "ts": 1}),
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
        json!({"type": "usage", "prompt": 900, "cached": 0, "completion": 5}),
        json!({"type": "message", "message": {"role": "tool", "tool_call_id": "c1", "content": "boom"}, "tool": {"is_error": true, "brief": "exit 1", "ms": 40}}),
        json!({"type": "usage", "prompt": 1200, "cached": 900, "completion": 7}),
    ];
    fs::write(
        &path,
        lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
    )
    .unwrap();
    let loaded = load(&path).unwrap();
    assert_eq!(loaded.context, 1200);
    assert_eq!(
        loaded.tools["c1"],
        ToolEnd {
            is_error: true,
            brief: "exit 1".into()
        }
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_entry_is_one_stamped_line() {
    let entry =
        json!({"type": "message", "message": {"role": "user", "content": "a \"quoted\"\nline"}});
    let line = stamped(&entry, 7);
    assert!(
        line.ends_with("}\n") && line.matches('\n').count() == 1,
        "{line}"
    );
    let back: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(back["ts"], 7);
    assert_eq!(back["message"], entry["message"]);
    assert_eq!(
        serde_json::from_str::<Value>(&stamped(&json!({}), 3)).unwrap(),
        json!({"ts": 3})
    );
    assert_eq!(stamped(&json!("not an object"), 3), "\"not an object\"\n");
}

#[test]
fn recorded_entries_load_back() {
    let dir = std::env::temp_dir().join(format!("killi-record-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let mut session = Session::open_new(dir.join("1-1.jsonl")).unwrap();
    session
        .record(&json!({"type": "message", "message": {"role": "system", "content": "sys"}}))
        .unwrap();
    session
        .record(&json!({"type": "message", "message": {"role": "user", "content": "hi\nthere"}}))
        .unwrap();
    let loaded = load(&session.log_path).unwrap();
    let contents: Vec<_> = loaded
        .messages
        .iter()
        .map(|m| m["content"].as_str().unwrap())
        .collect();
    assert_eq!(contents, ["sys", "hi\nthere"]);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_silent_result_from_an_old_log_reads_as_no_output() {
    assert_eq!(guess_end("(no output)"), (false, "no output".into()));
    assert_eq!(
        guess_end("a\nb\n[Command exited with code 2]"),
        (true, "Command exited with code 2".into())
    );
    assert_eq!(guess_end("one line"), (false, String::new()));
}

#[test]
fn a_switch_in_the_log_is_what_a_resume_runs_on() {
    let dir = std::env::temp_dir().join(format!("killi-switch-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("1-1.jsonl");
    let lines = [
        json!({"type": "session", "model": "m/x", "effort": "high"}),
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
        json!({"type": "model", "model": "m/y", "effort": "medium"}),
        json!({"type": "model", "model": "m/y", "effort": "low"}),
    ];
    fs::write(
        &path,
        lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
    )
    .unwrap();
    assert_eq!(
        load(&path).unwrap().choice,
        Choice {
            model: Some("m/y".into()),
            effort: Some("low".into())
        }
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_logs_starting_version_and_last_floor_are_what_a_resume_reads() {
    let dir = std::env::temp_dir().join(format!("killi-version-floor-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("1-1.jsonl");
    let lines = [
        json!({"type": "session", "id": "1-1", "version": "0.4.0", "model": "m/x"}),
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
    ];
    fs::write(
        &path,
        lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
    )
    .unwrap();
    let report = load_reported(&path).unwrap();
    assert_eq!(report.loaded.version.as_deref(), Some("0.4.0"));
    assert_eq!(report.loaded.floor, 0, "no compaction left a floor");

    let lines = [
        json!({"type": "compaction", "cause": {"context": 9}, "floor": 12_345, "messages": [
            {"role": "system", "content": "sys"},
            {"role": "user", "content": "summary"},
        ]}),
        json!({"type": "compaction", "cause": {"retracted": 2}, "messages": [
            {"role": "system", "content": "sys"},
            {"role": "user", "content": "summary"},
        ]}),
    ];
    fs::write(
        &path,
        lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
    )
    .unwrap();
    let report = load_reported(&path).unwrap();
    assert_eq!(report.loaded.floor, 12_345);
    assert_eq!(
        report.loaded.version, None,
        "a log without a session entry resumes without a version to compare"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn old_backup_records_still_load() {
    let dir = std::env::temp_dir().join(format!("killi-backup-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("1-1.jsonl");
    let lines = [
        json!({"type": "session", "model": "m/x"}),
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
        json!({"type": "backup", "model": "m/z"}),
    ];
    fs::write(
        &path,
        lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
    )
    .unwrap();
    let report = load_reported(&path).unwrap();
    assert_eq!(
        report.loaded.choice.model.as_deref(),
        Some("m/x"),
        "the records around it still load"
    );
    assert_eq!(report.skipped, 0);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_recap_entry_is_what_a_resume_shows_again() {
    let dir = std::env::temp_dir().join(format!("killi-recap-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("1-1.jsonl");
    let lines = [
        json!({"type": "session", "model": "m/x"}),
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
        json!({"type": "recap", "text": "first"}),
        json!({"type": "compaction", "messages": [{"role": "system", "content": "sys"}]}),
        json!({"type": "recap", "text": "second"}),
    ];
    fs::write(
        &path,
        lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
    )
    .unwrap();
    assert_eq!(
        load(&path).unwrap().recap.as_deref(),
        Some("second"),
        "the last recap wins, across a compaction"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_goal_entry_is_what_a_resume_keeps() {
    let dir = std::env::temp_dir().join(format!("killi-goal-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("1-1.jsonl");
    let lines = [
        json!({"type": "session", "model": "m/x"}),
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
        json!({"type": "goal", "goal": "first"}),
        json!({"type": "goal", "goal": "second"}),
    ];
    fs::write(
        &path,
        lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
    )
    .unwrap();
    let loaded = load(&path).unwrap().goal.expect("the last set goal wins");
    assert_eq!(loaded.as_ref(), "second");
    assert_eq!(loaded.status, crate::goal::GoalStatus::Working);
    assert_eq!(loaded.deadline_ms, None);
    let cleared = [
        json!({"type": "session", "model": "m/x"}),
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
        json!({"type": "goal", "goal": "second"}),
        json!({"type": "goal"}),
    ];
    fs::write(
        &path,
        cleared.iter().map(|l| format!("{l}\n")).collect::<String>(),
    )
    .unwrap();
    assert_eq!(load(&path).unwrap().goal, None, "clearing the goal wins");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_full_goal_snapshot_restores_its_state_deadline_and_reason() {
    let dir = std::env::temp_dir().join(format!("killi-goal-state-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("1-1.jsonl");
    let lines = [
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
        json!({"type": "goal", "goal": "old"}),
        json!({
            "type": "goal",
            "goal": "ship v2",
            "status": "blocked",
            "deadline_ms": 1_800_000,
            "reason": "waiting for credentials"
        }),
    ];
    fs::write(
        &path,
        lines
            .iter()
            .map(|line| format!("{line}\n"))
            .collect::<String>(),
    )
    .unwrap();
    let goal = load(&path).unwrap().goal.expect("a full snapshot");
    assert_eq!(goal.text, "ship v2");
    assert_eq!(goal.status, crate::goal::GoalStatus::Blocked);
    assert_eq!(goal.deadline_ms, Some(1_800_000));
    assert_eq!(goal.reason.as_deref(), Some("waiting for credentials"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_saved_choice_reads_back_and_a_missing_one_is_empty() {
    let path = std::env::temp_dir().join(format!("killi-choice-{}.json", std::process::id()));
    assert_eq!(read_choice(&path), Choice::default());
    let choice = Choice {
        model: Some("m/y".into()),
        effort: Some("low".into()),
    };
    write_choice(&path, &choice).unwrap();
    assert_eq!(read_choice(&path), choice);
    fs::write(&path, "not json").unwrap();
    assert_eq!(read_choice(&path), Choice::default());
    fs::remove_file(path).unwrap();
}

#[test]
fn prune_skips_a_locked_log_and_a_live_listed_one() {
    let root = std::env::temp_dir().join(format!("killi-prune-live-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let project = root.join("proj");
    fs::create_dir_all(&project).unwrap();
    let logs = [
        project.join("1-1.jsonl"),
        project.join("2-2.jsonl"),
        project.join("3-3.jsonl"),
    ];
    for (i, log) in logs.iter().enumerate() {
        fs::write(log, "x".repeat(50)).unwrap();
        let when = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000 + i as u64 * 60);
        File::options()
            .write(true)
            .open(log)
            .unwrap()
            .set_modified(when)
            .unwrap();
    }
    let held = Session::open(&logs[0]).unwrap();
    let live: HashSet<PathBuf> = [logs[2].clone()].into_iter().collect();
    assert!(
        !deletable(&logs[0], Path::new("nowhere"), &live),
        "a locked log stays"
    );
    assert!(
        !deletable(&logs[2], Path::new("nowhere"), &live),
        "a live-listed log stays"
    );
    assert!(deletable(&logs[1], Path::new("nowhere"), &live));
    assert!(
        !deletable(&logs[1], &logs[1], &HashSet::new()),
        "the current session stays"
    );
    let pruned = prune_in(&root, 0, Path::new("nowhere")).unwrap();
    assert!(
        logs[0].exists(),
        "a log locked by a running session is skipped"
    );
    assert!(!logs[1].exists() && !logs[2].exists());
    assert_eq!(pruned.sessions, 2);
    drop(held);
    crate::test_temp::await_unlocked(&logs[0]);
    assert_eq!(
        prune_in(&root, 0, Path::new("nowhere")).unwrap().sessions,
        1
    );
    assert!(
        !logs[0].exists(),
        "an unlocked log prunes once its session ends"
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn prune_deletes_a_log_only_while_holding_its_lock() {
    let root = std::env::temp_dir().join(format!("killi-prune-lock-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("proj/1-1")).unwrap();
    let log = root.join("proj/1-1.jsonl");
    fs::write(&log, "x".repeat(50)).unwrap();
    fs::write(root.join("proj/1-1/spill.txt"), "y".repeat(10)).unwrap();
    let nowhere = Path::new("nowhere");
    let resumed = Session::open(&log).unwrap();
    assert_eq!(
        super::prune::remove_unlocked(&log, nowhere, &HashSet::new()).unwrap(),
        None,
        "a session that resumed the log after the list was taken keeps it"
    );
    assert!(log.exists() && root.join("proj/1-1/spill.txt").exists());
    drop(resumed);
    crate::test_temp::await_unlocked(&log);
    let live: HashSet<PathBuf> = [log.clone()].into_iter().collect();
    assert_eq!(
        super::prune::remove_unlocked(&log, nowhere, &live).unwrap(),
        None
    );
    assert_eq!(
        super::prune::remove_unlocked(&log, &log, &HashSet::new()).unwrap(),
        None
    );
    let freed = super::prune::remove_unlocked(&log, nowhere, &HashSet::new()).unwrap();
    assert!(freed.is_some_and(|bytes| bytes >= 60), "{freed:?}");
    assert!(!log.exists() && !root.join("proj/1-1").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn opening_a_torn_log_starts_the_next_record_on_its_own_line() {
    let dir = std::env::temp_dir().join(format!("killi-torn-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("1-1.jsonl");
    fs::write(
        &path,
        format!(
            "{}\n{}",
            json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
            "{\"type\":\"messa"
        ),
    )
    .unwrap();
    let mut session = Session::open(&path).unwrap();
    session
        .record(&json!({"type": "message", "message": {"role": "user", "content": "next"}}))
        .unwrap();
    drop(session);
    let report = load_reported(&path).unwrap();
    let contents: Vec<_> = report
        .loaded
        .messages
        .iter()
        .map(|m| m["content"].as_str().unwrap())
        .collect();
    assert_eq!((contents, report.skipped), (vec!["sys", "next"], 1));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn load_skips_an_undecodable_line_and_reports_how_many() {
    let dir = std::env::temp_dir().join(format!("killi-badline-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("1-1.jsonl");
    let mut bytes = format!(
        "{}\n",
        json!({"type": "message", "message": {"role": "system", "content": "sys"}})
    )
    .into_bytes();
    bytes.extend_from_slice(b"\xff\xfe not utf-8\n");
    bytes.extend_from_slice(
        format!(
            "{}\n",
            json!({"type": "message", "message": {"role": "user", "content": "hi"}})
        )
        .as_bytes(),
    );
    fs::write(&path, &bytes).unwrap();
    let report = load_reported(&path).unwrap();
    let contents: Vec<_> = report
        .loaded
        .messages
        .iter()
        .map(|m| m["content"].as_str().unwrap())
        .collect();
    assert_eq!((contents, report.skipped), (vec!["sys", "hi"], 1));
    assert_eq!(
        load(&path).unwrap().messages.len(),
        2,
        "load keeps its shape for existing callers"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn load_repairs_a_mid_history_tool_call_that_never_returned() {
    let dir = std::env::temp_dir().join(format!("killi-repair-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("1-1.jsonl");
    let call = |id: &str| json!({"id": id, "type": "function", "function": {"name": "read", "arguments": "{}"}});
    let lines = [
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
        json!({"type": "message", "message": {"role": "user", "content": "do it"}}),
        json!({"type": "message", "message": {"role": "assistant", "content": "on it", "tool_calls": [call("c1")]}}),
        json!({"type": "message", "message": {"role": "user", "content": "keep going"}}),
        json!({"type": "message", "message": {"role": "assistant", "content": "later", "tool_calls": [call("c2")]}}),
    ];
    fs::write(
        &path,
        lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
    )
    .unwrap();
    let report = load_reported(&path).unwrap();
    assert_eq!(
        report.repaired, 1,
        "only the mid-history call is repaired, not the trailing pending one"
    );
    let messages = &report.loaded.messages;
    assert_eq!(messages.len(), 6);
    assert_eq!(messages[3]["tool_call_id"], "c1");
    assert_eq!(messages[3]["role"], "tool");
    assert!(
        messages[3]["content"]
            .as_str()
            .is_some_and(|c| !c.is_empty())
    );
    assert_eq!(messages[5]["tool_calls"][0]["id"], "c2");
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn new_logs_and_folders_are_private_to_this_user() {
    use std::os::unix::fs::PermissionsExt;
    let root = std::env::temp_dir().join(format!("killi-perms-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    let session = Session::create_in(&root).unwrap();
    assert_eq!(session.log_path.parent(), Some(root.as_path()));
    assert_eq!(
        session.log_path.metadata().unwrap().permissions().mode() & 0o777,
        0o600
    );
    let (child, _) = session.child(0).unwrap();
    assert_eq!(
        session.dir.metadata().unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        child.log_path.metadata().unwrap().permissions().mode() & 0o777,
        0o600
    );
    drop(child);
    drop(session);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn load_keeps_only_unanswered_agent_results_across_compaction() {
    let lines = [
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
        json!({"type": "message", "message": {"role": "assistant", "tool_calls": [{"id": "old"}]}}),
        json!({"type": "agent_result", "id": "old", "text": "stale", "is_error": false}),
        json!({"type": "compaction", "messages": [{"role": "system", "content": "sys"}]}),
        json!({"type": "message", "message": {"role": "assistant", "tool_calls": [{"id": "old"}, {"id": "done"}, {"id": "pending"}]}}),
        json!({"type": "agent_result", "id": "done", "text": "answered", "is_error": false}),
        json!({"type": "message", "message": {"role": "tool", "tool_call_id": "done", "content": "answered"}}),
        json!({"type": "agent_result", "id": "pending", "text": "failed report", "is_error": true}),
        json!({"type": "agent_result", "id": "unknown", "text": "ignored", "is_error": false}),
    ];
    let bytes = lines
        .iter()
        .map(|line| format!("{line}\n"))
        .collect::<String>();
    let report = load::load_bytes(Path::new("test.jsonl"), bytes.as_bytes()).unwrap();
    assert_eq!(report.repaired, 0);
    assert_eq!(report.loaded.agents.len(), 1);
    assert_eq!(
        report.loaded.agents["pending"],
        ("failed report".to_string(), true)
    );
}

#[test]
fn load_keeps_only_the_dangling_swarm_with_its_finished_members() {
    let dir = std::env::temp_dir().join(format!("killi-swarmload-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("1-1.jsonl");
    let lines = [
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
        json!({"type": "message", "message": {"role": "assistant", "tool_calls": [{"id": "done"}]}}),
        json!({"type": "swarm", "id": "done", "items": ["a"], "logs": [""]}),
        json!({"type": "swarm_result", "id": "done", "index": 0, "is_error": false, "text": "old"}),
        json!({"type": "message", "message": {"role": "tool", "tool_call_id": "done", "content": "old"}}),
        json!({"type": "message", "message": {"role": "assistant", "tool_calls": [{"id": "s1"}]}}),
        json!({"type": "swarm", "id": "s1", "items": ["a", "b"], "logs": ["agent-1.jsonl", "agent-2.jsonl"]}),
        json!({"type": "swarm_result", "id": "s1", "index": 1, "is_error": true, "text": "broke"}),
        json!({"type": "swarm_result", "id": "s1", "index": 9, "is_error": false, "text": "out of range"}),
    ];
    fs::write(
        &path,
        lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
    )
    .unwrap();
    let report = load_reported(&path).unwrap();
    assert!(!report.loaded.swarms.contains_key("done"));
    let swarm = &report.loaded.swarms["s1"];
    assert_eq!(swarm.items, vec!["a", "b"]);
    assert_eq!(swarm.logs, vec!["agent-1.jsonl", "agent-2.jsonl"]);
    assert_eq!(swarm.results, vec![None, Some(("broke".to_string(), true))]);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn load_drops_a_swarm_whose_call_left_the_conversation() {
    let dir = std::env::temp_dir().join(format!("killi-swarmcompact-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("1-1.jsonl");
    let lines = [
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
        json!({"type": "message", "message": {"role": "assistant", "tool_calls": [{"id": "s1"}]}}),
        json!({"type": "swarm", "id": "s1", "items": ["a"], "logs": ["agent-1.jsonl"]}),
        json!({"type": "swarm_result", "id": "s1", "index": 0, "is_error": false, "text": "old"}),
        json!({"type": "compaction", "messages": [{"role": "system", "content": "sys"}]}),
    ];
    fs::write(
        &path,
        lines.iter().map(|l| format!("{l}\n")).collect::<String>(),
    )
    .unwrap();
    let report = load_reported(&path).unwrap();
    assert!(
        report.loaded.swarms.is_empty(),
        "its call is summarized away, so its reports must not graft onto a later call"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn background_work_stays_open_across_compactions_until_its_end() {
    let lines = [
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
        json!({"type": "bg_start", "id": 3, "label": "a", "items": [], "logs": ["agent-1.jsonl"], "sent": ["go"]}),
        json!({"type": "bg_start", "id": 5, "label": "b", "items": ["x", "y"], "logs": ["agent-2.jsonl", "agent-3.jsonl"], "sent": ["x", "y"]}),
        json!({"type": "compaction", "messages": [{"role": "system", "content": "sys"}]}),
        json!({"type": "bg_end", "id": 3}),
    ];
    let bytes = lines
        .iter()
        .map(|line| format!("{line}\n"))
        .collect::<String>();
    let report = load::load_bytes(Path::new("test.jsonl"), bytes.as_bytes()).unwrap();
    let open: Vec<u32> = report.loaded.background.keys().copied().collect();
    assert_eq!(open, [5]);
    let swarm = &report.loaded.background[&5];
    assert_eq!(swarm.items, ["x", "y"]);
    assert_eq!(swarm.logs, ["agent-2.jsonl", "agent-3.jsonl"]);
}

#[test]
fn a_log_names_its_highest_task_id() {
    let dir = crate::test_temp::TempDir::new("killi-last-task");
    let log = dir.join("1-1.jsonl");
    let entries = [
        json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
        json!({"type": "message", "message": {"role": "tool", "tool_call_id": "a", "content": "(no output) [A message from the user is waiting, so it moved to background task 7 after 0s.]"}}),
        json!({"type": "message", "message": {"role": "user", "content": "see background task 900"}}),
        json!({"type": "bg_start", "id": 3, "label": "a", "items": [], "logs": [], "sent": []}),
        json!({"type": "bg_end", "id": 3}),
    ];
    let text: String = entries.iter().map(|e| format!("{e}\n")).collect();
    std::fs::write(&log, text).unwrap();
    assert_eq!(load_reported(&log).unwrap().loaded.last_task, 7);
}

struct Torn<'a>(&'a File);

impl Write for Torn<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let half = buf.len() / 2;
        (&mut &*self.0).write_all(&buf[..half])?;
        Err(std::io::Error::other("disk full"))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_record_that_fails_partway_leaves_no_torn_line() {
    let dir = crate::test_temp::TempDir::new("killi-torn-record");
    let mut session = Session::create_in(dir.path()).unwrap();
    let message = |role: &str, content: &str| json!({"type": "message", "message": {"role": role, "content": content}});
    session.record(&message("system", "sys")).unwrap();
    session.record(&message("user", "first")).unwrap();
    let before = fs::metadata(&session.log_path).unwrap().len();
    let line = stamped(&message("user", "lost"), 1);
    let torn = append_line(
        &session.file,
        &mut Torn(&session.file),
        &session.log_path,
        line.as_bytes(),
        &mut session.torn,
    );
    assert!(torn.is_err() && !session.torn);
    assert_eq!(fs::metadata(&session.log_path).unwrap().len(), before);
    session.record(&message("user", "second")).unwrap();
    let report = load_reported(&session.log_path).unwrap();
    let contents: Vec<_> = report
        .loaded
        .messages
        .iter()
        .map(|m| m["content"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(contents, ["sys", "first", "second"]);
    assert_eq!(report.skipped, 0);
}

#[test]
fn a_torn_line_that_cannot_be_cut_off_ends_before_the_next_record() {
    let dir = crate::test_temp::TempDir::new("killi-torn-uncut");
    let mut session = Session::create_in(dir.path()).unwrap();
    let message = |role: &str, content: &str| json!({"type": "message", "message": {"role": role, "content": content}});
    session.record(&message("system", "sys")).unwrap();
    let read_only = File::open(&session.log_path).unwrap();
    #[cfg(windows)]
    let rollback = dir.join("missing");
    #[cfg(not(windows))]
    let rollback = &session.log_path;
    let line = stamped(&message("user", "lost"), 1);
    let torn = append_line(
        &read_only,
        &mut Torn(&session.file),
        rollback.as_path(),
        line.as_bytes(),
        &mut session.torn,
    );
    assert!(torn.is_err() && session.torn);
    session.record(&message("user", "second")).unwrap();
    assert!(!session.torn);
    session.record(&message("user", "third")).unwrap();
    let text = fs::read_to_string(&session.log_path).unwrap();
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 4, "{text}");
    assert_eq!(
        lines[1].as_bytes(),
        &line.as_bytes()[..line.len() / 2],
        "only the written half remains"
    );
    let contents: Vec<_> = [lines[0], lines[2], lines[3]]
        .into_iter()
        .map(|line| {
            serde_json::from_str::<Value>(line).unwrap()["message"]["content"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(contents, ["sys", "second", "third"]);
}

#[cfg(unix)]
#[test]
fn existing_session_folders_are_made_private() {
    let dir = crate::test_temp::TempDir::new("killi-private-dir");
    let root = dir.join("project");
    fs::create_dir(&root).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
    create_private_dir(&root).unwrap();
    assert_eq!(
        fs::metadata(&root).unwrap().permissions().mode() & 0o777,
        0o700
    );
    let nested = root.join("a/b");
    create_private_dir(&nested).unwrap();
    assert_eq!(
        fs::metadata(&nested).unwrap().permissions().mode() & 0o777,
        0o700
    );
}
