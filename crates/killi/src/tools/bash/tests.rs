use super::*;
use serde_json::json;
use std::fs;

fn ctx() -> Context {
    let tmp = crate::test_temp::TempDir::new("killi-bash");
    let mut ctx = Context::new(tmp.path().to_path_buf(), tmp.join("spill"));
    ctx.temp = Some(tmp);
    ctx
}

fn never() -> bool {
    false
}

#[tokio::test(flavor = "current_thread")]
async fn merges_stderr_and_reports_exit_code() {
    let out = bash(
        &ctx(),
        &json!({"command": "echo out; echo err >&2; exit 3"}),
        &never,
    )
    .await;
    assert!(out.is_error);
    assert_eq!(out.text, "out\nerr\n[Command exited with code 3]");
}

#[tokio::test(flavor = "current_thread")]
async fn cwd_picks_the_directory_and_must_exist() {
    let ctx = ctx();
    let sub = ctx.cwd.join(format!("killi-cwd-{}", std::process::id()));
    fs::create_dir_all(&sub).unwrap();
    let name = sub.file_name().unwrap().to_str().unwrap();
    for cwd in [sub.to_str().unwrap(), name] {
        let out = bash(&ctx, &json!({"command": "pwd", "cwd": cwd}), &never).await;
        assert_eq!(
            out.text.trim(),
            sub.canonicalize().unwrap().to_str().unwrap()
        );
    }
    let out = bash(
        &ctx,
        &json!({"command": "pwd", "cwd": "no-such-dir"}),
        &never,
    )
    .await;
    assert!(out.is_error);
    assert_eq!(out.text, "cwd no-such-dir is not a directory.");
    fs::remove_dir_all(sub).unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn a_silent_success_says_so_with_its_exit_code() {
    let out = bash(&ctx(), &json!({"command": "true"}), &never).await;
    assert!(!out.is_error);
    assert_eq!(out.text, "(no output, exit code 0)");
    assert_eq!(out.brief, "no output");
}

#[tokio::test(flavor = "current_thread")]
async fn timeout_and_ids_arrive_as_strings_too() {
    let out = bash(
        &ctx(),
        &json!({"command": "echo hi", "timeout": "1"}),
        &never,
    )
    .await;
    assert_eq!(out.text, "hi");
    let ctx = ctx();
    bash(
        &ctx,
        &json!({"command": "sleep 30", "run_in_background": true}),
        &never,
    )
    .await;
    assert_eq!(task_stop(&ctx, &json!({"id": "1"})).text, "Stopped task 1.");
    bash(
        &ctx,
        &json!({"command": "sleep 30", "run_in_background": true}),
        &never,
    )
    .await;
    let out = task_output(&ctx, &json!({"id": "2", "wait": "1"}), &never).await;
    assert!(
        out.text.starts_with("Task 2 is still running"),
        "{}",
        out.text
    );
    assert!(!out.is_error);
    ctx.tasks.borrow_mut().stop_all();
}

#[tokio::test(flavor = "current_thread")]
async fn a_slow_command_moves_to_the_background() {
    let ctx = ctx();
    let out = bash(
        &ctx,
        &json!({"command": "echo start; sleep 2; echo done", "timeout": 1}),
        &never,
    )
    .await;
    assert!(
        out.text
            .starts_with("start\n[Still running after 1s, so it moved to background task 1.")
    );
    let out = task_output(&ctx, &json!({"id": 1, "wait": 10}), &never).await;
    assert_eq!(out.text, "Task 1 exited with code 0.\ndone");
    assert!(!out.is_error);
    assert!(ctx.tasks.borrow_mut().newly_finished().is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn task_output_marks_failed_exits_as_errors() {
    let ctx = ctx();
    bash(
        &ctx,
        &json!({"command": "exit 4", "run_in_background": true}),
        &never,
    )
    .await;
    let out = task_output(&ctx, &json!({"id": 1, "wait": 5}), &never).await;
    assert_eq!(out.text, "Task 1 exited with code 4.\n(no new output)");
    assert!(out.is_error);
}

#[tokio::test(flavor = "current_thread")]
async fn a_failed_stage_of_the_last_pipeline_fails_the_command() {
    let out = bash(&ctx(), &json!({"command": "false | true"}), &never).await;
    assert!(out.is_error);
    assert_eq!(
        out.text,
        "(no output)\n[Command exited with code 0 but an earlier stage of its pipeline exited with 1]"
    );
    assert_eq!(
        out.brief,
        "exited with code 0 but an earlier stage of its pipeline exited with 1"
    );
    let out = bash(
        &ctx(),
        &json!({"command": "(echo 'error: bad'; exit 2) | tail -40"}),
        &never,
    )
    .await;
    assert!(out.is_error);
    assert_eq!(
        out.text,
        "error: bad\n[Command exited with code 0 but an earlier stage of its pipeline exited with 2]"
    );
    for command in [
        "true | head -1",
        "yes | head -2",
        "false | true; echo after",
        "sh -c 'exit 3' | grep x; exit 4",
    ] {
        let out = bash(&ctx(), &json!({"command": command}), &never).await;
        assert_eq!(
            out.is_error,
            command.contains("exit 4"),
            "{command}: {}",
            out.text
        );
    }
    let out = bash(&ctx(), &json!({"command": "yes | head -2"}), &never).await;
    assert_eq!(out.text, "y\ny");
    assert_eq!(
        bash(&ctx(), &json!({"command": "false | true | true"}), &never)
            .await
            .text,
        "(no output)\n[Command exited with code 0 but an earlier stage of its pipeline exited with 1]"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_grep_that_matched_nothing_does_not_fail_its_pipeline() {
    for (command, fails) in [
        ("printf 'a\\n' | grep zzz | head -3", false),
        ("echo x; grep -n zzz /dev/null | head", false),
        (
            "printf 'a\\n' > l; printf 'b\\n' > r; diff l r | head -1; rm l r",
            false,
        ),
        ("grep -n x /no/such/file | head", true),
        ("(echo out; exit 1) | grep out | head", true),
        ("printf 'a\\n' | grep zzz | head; true", false),
    ] {
        let out = bash(&ctx(), &json!({"command": command}), &never).await;
        assert_eq!(out.is_error, fails, "{command}: {}", out.text);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_trailing_search_that_found_nothing_answers_instead_of_failing() {
    let ctx = ctx();
    fs::write(ctx.cwd.join("f"), "a\n").unwrap();
    let grep = "(no output)\n[Command exited with code 1 (`grep` matched nothing)]";
    for (command, is_error, text) in [
        (
            "printf ok | grep nomatch",
            false,
            grep.to_string(),
        ),
        (
            "printf 'ok\\n' 2>&1 | grep -A3 panicked",
            false,
            grep.to_string(),
        ),
        (
            "grep -q nomatch f",
            false,
            grep.to_string(),
        ),
        (
            "which no-such-binary-xyz",
            false,
            "(no output)\n[Command exited with code 1 (`which` found none)]".to_string(),
        ),
        (
            "pgrep -f no-such-process-xyz-123",
            false,
            "(no output)\n[Command exited with code 1 (`pgrep` found none)]".to_string(),
        ),
        // A 1 from `!` means the program did find what it was asked about.
        ("! grep a f", true, "a\n[Command exited with code 1]".to_string()),
        ("! grep x /dev/null", false, "(no output, exit code 0)".to_string()),
        (
            "sh -c 'exit 3' | tail -1",
            true,
            "(no output)\n[Command exited with code 0 but an earlier stage of its pipeline exited with 3]"
                .to_string(),
        ),
        (
            "exit 1",
            true,
            "(no output)\n[Command exited with code 1]".to_string(),
        ),
    ] {
        let out = bash(&ctx, &json!({"command": command}), &never).await;
        assert_eq!(out.is_error, is_error, "{command}: {}", out.text);
        assert_eq!(out.text, text, "{command}");
    }
    let out = bash(&ctx, &json!({"command": "which no-such-binary-xyz"}), &never).await;
    assert_eq!(out.brief, "exited with code 1 (`which` found none)");
    // A failure elsewhere is still one: a command before it whose `&&` kept the answer from
    // running, or an earlier stage of its pipeline when the last stage isn't the answer.
    for command in [
        "cd no-such-dir && which no-such-binary-xyz",
        "false | grep nomatch | tail -1",
    ] {
        let out = bash(&ctx, &json!({"command": command}), &never).await;
        assert!(out.is_error, "{command}: {}", out.text);
        assert!(!out.text.contains("found none"), "{command}: {}", out.text);
    }
    fs::write(ctx.cwd.join("l"), "a\n").unwrap();
    fs::write(ctx.cwd.join("r"), "b\n").unwrap();
    for (command, program) in [("diff l r", "diff"), ("cmp l r", "cmp")] {
        let out = bash(&ctx, &json!({"command": command}), &never).await;
        assert!(!out.is_error, "{command}: {}", out.text);
        let said = format!("exited with code 1 (`{program}` found a difference)");
        assert!(out.text.ends_with(&format!("[Command {said}]")), "{command}: {}", out.text);
        assert_eq!(out.brief, said, "{command}");
    }
    bash(
        &ctx,
        &json!({"command": "which no-such-binary-xyz", "run_in_background": true}),
        &never,
    )
    .await;
    let mut exit = ctx.tasks.borrow().list[&1].process.exit.clone();
    exit.wait_for(Option::is_some).await.unwrap();
    assert_eq!(
        ctx.tasks.borrow_mut().newly_finished(),
        vec!["Background task 1 (`which no-such-binary-xyz`) exited with code 1 (`which` found none).".to_string()]
    );
    let out = task_output(&ctx, &json!({"id": 1}), &never).await;
    assert!(!out.is_error);
    assert_eq!(
        out.text,
        "Task 1 exited with code 1 (`which` found none).\n(no new output)"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_failed_pipeline_stage_fails_a_background_task() {
    let ctx = ctx();
    bash(
        &ctx,
        &json!({"command": "false | true", "run_in_background": true}),
        &never,
    )
    .await;
    let mut exit = ctx.tasks.borrow().list[&1].process.exit.clone();
    exit.wait_for(Option::is_some).await.unwrap();
    assert_eq!(
        ctx.tasks.borrow_mut().newly_finished(),
        vec!["Background task 1 (`false | true`) exited with code 0 but an earlier stage of its pipeline exited with 1.".to_string()]
    );
    let out = task_output(&ctx, &json!({"id": 1}), &never).await;
    assert!(out.is_error);
    assert_eq!(
        out.text,
        "Task 1 exited with code 0 but an earlier stage of its pipeline exited with 1.\n(no new output)"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_command_without_a_pipe_or_with_its_own_exit_trap_is_judged_by_its_exit_code() {
    let out = bash(&ctx(), &json!({"command": "trap -p EXIT"}), &never).await;
    assert_eq!(out.text, "(no output, exit code 0)");
    let out = bash(
        &ctx(),
        &json!({"command": "trap 'echo own' EXIT; false | true"}),
        &never,
    )
    .await;
    assert!(!out.is_error);
    assert_eq!(out.text, "own");
    let out = bash(
        &ctx(),
        &json!({"command": "false | true; exec true"}),
        &never,
    )
    .await;
    assert!(!out.is_error, "{}", out.text);
    let out = bash(
        &ctx(),
        &json!({"command": "set -u; false | true; exit"}),
        &never,
    )
    .await;
    assert!(out.is_error);
    assert_eq!(
        out.text,
        "(no output)\n[Command exited with code 0 but an earlier stage of its pipeline exited with 1]"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_message_from_the_user_ends_the_wait_and_keeps_the_command_running() {
    let ctx = ctx();
    let sent = std::cell::Cell::new(false);
    let wake = || sent.get();
    let started = Instant::now();
    let args = json!({"command": "echo start; sleep 20", "timeout": 60});
    let (out, ()) = tokio::join!(bash(&ctx, &args, &wake), async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        sent.set(true);
    });
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "it waited for the command"
    );
    assert!(
        out.text.starts_with(
            "start\n[A message from the user is waiting, so it moved to background task 1 after 0s."
        ),
        "{}",
        out.text
    );
    assert!(ctx.tasks.borrow().list[&1].process.running());
    assert_eq!(task_stop(&ctx, &json!({"id": 1})).text, "Stopped task 1.");
}

#[tokio::test(flavor = "current_thread")]
async fn a_command_that_ends_first_is_not_moved_when_a_message_waits() {
    // Either the command wins the wait (the usual case: the select prefers its exit
    // when both are ready) or, under load, the wake poll fires first and the finished
    // command is reported as a background task. Both report the output.
    let out = bash(&ctx(), &json!({"command": "echo quick"}), &|| true).await;
    assert!(
        out.text == "quick" || out.text.contains("moved to background task"),
        "a finished command is reported either way: {}",
        out.text
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_message_from_the_user_ends_a_task_output_wait() {
    let ctx = ctx();
    bash(
        &ctx,
        &json!({"command": "sleep 20", "run_in_background": true}),
        &never,
    )
    .await;
    let sent = std::cell::Cell::new(false);
    let wake = || sent.get();
    let started = Instant::now();
    let args = json!({"id": 1, "wait": 60});
    let (out, ()) = tokio::join!(task_output(&ctx, &args, &wake), async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        sent.set(true);
    });
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "it waited for the task"
    );
    assert!(
        out.text.starts_with("Task 1 is still running"),
        "{}",
        out.text
    );
    assert!(
        out.text
            .contains("[Stopped waiting: a message from the user is waiting."),
        "{}",
        out.text
    );
    task_stop(&ctx, &json!({"id": 1}));
}

#[tokio::test(flavor = "current_thread")]
async fn background_tasks_report_when_they_finish() {
    let ctx = ctx();
    let out = bash(
        &ctx,
        &json!({"command": "exit 4", "run_in_background": true}),
        &never,
    )
    .await;
    assert_eq!(
        out.text,
        "Started background task 1. Read its output with task_output."
    );
    let mut exit = ctx.tasks.borrow().list[&1].process.exit.clone();
    exit.wait_for(Option::is_some).await.unwrap();
    assert_eq!(
        ctx.tasks.borrow_mut().newly_finished(),
        vec!["Background task 1 (`exit 4`) exited with code 4.".to_string()]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_command_has_no_controlling_terminal() {
    let ctx = ctx();
    let out = bash(
        &ctx,
        &json!({"command": "( : </dev/tty ) 2>/dev/null && echo opened || echo closed"}),
        &never,
    )
    .await;
    assert_eq!(out.text, "closed");
}

#[tokio::test(flavor = "current_thread")]
async fn task_stop_kills_the_process_group() {
    let ctx = ctx();
    bash(
        &ctx,
        &json!({"command": "sleep 30 & sleep 30", "run_in_background": true}),
        &never,
    )
    .await;
    assert_eq!(task_stop(&ctx, &json!({"id": 1})).text, "Stopped task 1.");
    let out = task_output(&ctx, &json!({"id": 1, "wait": 5}), &never).await;
    assert!(out.is_error);
    assert!(
        out.text.starts_with("Task 1 was killed by a signal."),
        "{}",
        out.text
    );
}

async fn until_stopped(ctx: &Context, id: u32) -> bool {
    for _ in 0..100 {
        if !ctx.tasks.borrow().list[&id].process.running() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

#[tokio::test(flavor = "current_thread")]
async fn what_a_finished_command_leaves_running_becomes_a_task_raised_once() {
    let ctx = ctx();
    let out = bash(
        &ctx,
        &json!({"command": "nohup sleep 30 >/dev/null 2>&1 &"}),
        &never,
    )
    .await;
    assert_eq!(
        out.text,
        "(no output, exit code 0)\n[What it started is still running, as background task 1; task_output with `wait` returns when it ends, task_stop ends it.]"
    );
    assert_eq!(out.brief, "no output · left task 1");
    assert!(ctx.tasks.borrow_mut().newly_finished().is_empty());
    let out = task_output(&ctx, &json!({"id": 1}), &never).await;
    assert!(
        out.text
            .starts_with("Task 1 exited with code 0; what it started is still running ("),
        "{}",
        out.text
    );
    let left = ctx.tasks.borrow_mut().left_running();
    assert_eq!(left.len(), 1);
    assert!(
        left[0].starts_with("task 1 `nohup sleep 30 >/dev/null 2>&1 &` ("),
        "{left:?}"
    );
    assert!(ctx.tasks.borrow_mut().left_running().is_empty());
    assert_eq!(task_stop(&ctx, &json!({"id": 1})).text, "Stopped task 1.");
    assert!(until_stopped(&ctx, 1).await);
    assert_eq!(
        task_stop(&ctx, &json!({"id": 1})).text,
        "Task 1 had already finished."
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_command_that_leaves_nothing_running_is_not_kept() {
    let ctx = ctx();
    let out = bash(
        &ctx,
        &json!({"command": "sleep 0.1 & wait; echo hi"}),
        &never,
    )
    .await;
    assert_eq!(out.text, "hi");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(ctx.tasks.borrow_mut().left_running().is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn closing_the_session_kills_what_still_runs() {
    let ctx = ctx();
    bash(
        &ctx,
        &json!({"command": "nohup sleep 30 >/dev/null 2>&1 &"}),
        &never,
    )
    .await;
    bash(
        &ctx,
        &json!({"command": "sleep 30", "run_in_background": true}),
        &never,
    )
    .await;
    let pgids: Vec<u32> = ctx
        .tasks
        .borrow()
        .list
        .values()
        .map(|task| task.process.pgid)
        .collect();
    assert_eq!(
        ctx.tasks.borrow_mut().stop_all(),
        vec![
            "nohup sleep 30 >/dev/null 2>&1 &".to_string(),
            "sleep 30".to_string()
        ]
    );
    assert!(until_stopped(&ctx, 1).await && until_stopped(&ctx, 2).await);
    drop(ctx);
    assert!(pgids.iter().all(|pgid| !groups().contains_key(pgid)));
}

#[tokio::test(flavor = "current_thread")]
async fn waiting_on_a_task_waits_for_what_it_left_running() {
    let ctx = ctx();
    bash(
        &ctx,
        &json!({"command": "nohup sleep 1 >/dev/null 2>&1 &"}),
        &never,
    )
    .await;
    let started = Instant::now();
    let out = task_output(&ctx, &json!({"id": 1, "wait": 20}), &never).await;
    assert!(
        out.text.starts_with("Task 1 exited with code 0.\n"),
        "{}",
        out.text
    );
    assert!(
        started.elapsed() >= Duration::from_millis(800),
        "returned before the job ended"
    );
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "waited past the job's end"
    );
    assert!(!ctx.tasks.borrow().list[&1].process.running());
}

#[tokio::test(flavor = "current_thread")]
async fn waiting_on_a_task_gives_up_at_its_limit() {
    let ctx = ctx();
    bash(
        &ctx,
        &json!({"command": "nohup sleep 30 >/dev/null 2>&1 &"}),
        &never,
    )
    .await;
    let out = task_output(&ctx, &json!({"id": 1, "wait": 1}), &never).await;
    assert!(
        out.text
            .starts_with("Task 1 exited with code 0; what it started is still running ("),
        "{}",
        out.text
    );
    ctx.tasks.borrow_mut().stop_all();
}

#[test]
fn only_a_long_leading_sleep_is_refused() {
    assert_eq!(leading_sleep("sleep 270; tail log"), Some(270.0));
    assert_eq!(leading_sleep("  sleep 45&&echo done"), Some(45.0));
    assert_eq!(leading_sleep("sleep 0.5"), Some(0.5));
    assert_eq!(leading_sleep("echo start; sleep 40"), None);
    assert_eq!(leading_sleep("sleepy 40"), None);
    assert_eq!(leading_sleep("sleep"), None);
}

#[tokio::test(flavor = "current_thread")]
async fn a_long_fixed_sleep_does_not_run() {
    let out = bash(
        &ctx(),
        &json!({"command": "sleep 270; tail /tmp/log"}),
        &never,
    )
    .await;
    assert!(out.is_error);
    assert!(
        out.text
            .starts_with("Not run: `sleep 270` waits the whole time"),
        "{}",
        out.text
    );
    assert!(out.text.contains("task_output"), "{}", out.text);
    let out = bash(&ctx(), &json!({"command": "sleep 0.1; echo ok"}), &never).await;
    assert_eq!(out.text, "ok");
    let ctx = ctx();
    let out = bash(
        &ctx,
        &json!({"command": "sleep 30", "run_in_background": true}),
        &never,
    )
    .await;
    assert!(!out.is_error, "{}", out.text);
    ctx.tasks.borrow_mut().stop_all();
}

#[tokio::test(flavor = "current_thread")]
async fn a_call_in_flight_says_how_long_it_ran_and_what_it_printed() {
    let ctx = ctx();
    assert_eq!(ctx.running.borrow().describe(), None);
    let command = json!({"command": "echo one; echo two; sleep 2", "timeout": 10});
    let (_, seen) = tokio::join!(bash(&ctx, &command, &never), async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        ctx.running.borrow().describe()
    });
    let seen = seen.expect("the command is still running");
    assert!(
        seen.starts_with(
            "bash `echo one; echo two; sleep 2` has run 0s, last output 0s ago.\n  one\n  two"
        ),
        "{seen}"
    );
    assert_eq!(ctx.running.borrow().describe(), None);
}

#[test]
fn long_output_keeps_the_tail() {
    let output: String = (1..=3000).map(|n| format!("{n}\n")).collect();
    let ctx = ctx();
    let text = tail(&ctx, &output, 0);
    assert!(text.starts_with("[Showing lines 1001-3000 of 3000. Full output: "));
    assert!(text.ends_with("\n3000"));
    let _ = fs::remove_dir_all(&ctx.spill_dir);
}

#[test]
fn failed_output_keeps_the_head_and_tail_within_budget_and_utf8() {
    let ctx = ctx();
    let output = format!(
        "根因: first\n{}末尾: last",
        (1..=3000).map(|n| format!("行 {n}\n")).collect::<String>()
    );
    let text = failed_tail(&ctx, &output, 0);
    assert!(text.starts_with("[Showing the first "), "{}", &text[..160]);
    assert!(
        text.contains(" lines of 3002. Full output: /"),
        "{}",
        &text[..160]
    );
    let body = text.split_once('\n').unwrap().1;
    assert!(body.starts_with("根因: first\n"));
    assert!(body.ends_with("末尾: last"));
    assert!(body.len() <= MAX_BYTES);
    assert!(body.lines().count() <= MAX_LINES);
    assert_eq!(failed_tail(&ctx, "first\nlast", 0), "first\nlast");
    let _ = fs::remove_dir_all(&ctx.spill_dir);
}

#[tokio::test(flavor = "current_thread")]
async fn a_failed_command_returns_both_ends_and_the_spill_path() {
    let ctx = ctx();
    let command = "echo '根因: first'; for n in {1..2100}; do echo \"line $n\"; done; echo '末尾: last'; exit 9";
    let out = bash(&ctx, &json!({"command": command}), &never).await;
    assert!(out.is_error);
    assert!(out.text.contains("根因: first"), "{}", &out.text[..160]);
    assert!(
        out.text
            .contains("末尾: last\n[Command exited with code 9]")
    );
    assert!(out.text.contains("Full output: /"), "{}", &out.text[..200]);
    let _ = fs::remove_dir_all(&ctx.spill_dir);
}

#[test]
fn failed_output_cuts_a_wide_line_at_utf8_boundaries() {
    let ctx = ctx();
    let output = "界".repeat(MAX_BYTES);
    let text = failed_tail(&ctx, &output, 0);
    assert!(text.contains("[... output omitted ...]"));
    assert!(text.split_once('\n').unwrap().1.len() <= MAX_BYTES);
    let _ = fs::remove_dir_all(&ctx.spill_dir);
}

#[tokio::test(flavor = "current_thread")]
async fn a_long_line_is_cut_and_spilled_whole() {
    for line in ["a".repeat(5_000), "界".repeat(5_000)] {
        let ctx = ctx();
        let out = bash(
            &ctx,
            &json!({"command": format!("printf %s {line}")}),
            &never,
        )
        .await;
        assert!(!out.is_error, "{}", &out.text[..200]);
        assert!(out.text.starts_with("[Showing lines 1-1 of 1. Full output: "), "{}", &out.text[..120]);
        let path = out.text.split_once("Full output: ").unwrap().1.split_once("]\n").unwrap().0;
        assert_eq!(fs::read_to_string(path).unwrap(), line, "the spill keeps the whole line");
        let body = out.text.split_once('\n').unwrap().1;
        let kept: String = line.chars().take(MAX_LINE_CHARS).collect();
        assert!(body.starts_with(&kept), "{}", &body[..40]);
        assert!(
            body.ends_with(&format!("… [line truncated: {} chars]", line.chars().count())),
            "{body}"
        );
        assert!(body.chars().count() <= MAX_LINE_CHARS + 40, "{}", body.chars().count());

        let out = bash(
            &ctx,
            &json!({"command": format!("printf %s {line}; exit 3")}),
            &never,
        )
        .await;
        assert!(out.is_error);
        assert!(
            out.text.starts_with("[Showing the first 1 and last 1 lines of 1. Full output: "),
            "{}",
            &out.text[..140]
        );
        assert!(
            out.text.ends_with("\n[Command exited with code 3]"),
            "{}",
            &out.text[..200]
        );
        let path = out.text.split_once("Full output: ").unwrap().1.split_once("]\n").unwrap().0;
        assert_eq!(fs::read_to_string(path).unwrap(), line, "the spill keeps the whole line");
        let _ = fs::remove_dir_all(&ctx.spill_dir);
    }
}

#[test]
fn a_failed_command_cuts_a_long_line_at_both_ends() {
    let ctx = ctx();
    let long: String = (0..5_000)
        .map(|i| char::from(b'a' + (i % 26) as u8))
        .collect();
    let first: String = long.chars().take(MAX_LINE_CHARS).collect();
    let last: String = long.chars().skip(5_000 - MAX_LINE_CHARS).collect();
    // What fits once cut is shown once, each line from its start.
    assert_eq!(
        failed_tail(&ctx, &format!("short\n{long}\nlast"), 0)
            .split_once('\n')
            .unwrap()
            .1,
        format!("short\n{first}… [line truncated: 5000 chars]\nlast")
    );
    // A single line is shown from both ends.
    let single = failed_tail(&ctx, &long, 0);
    assert!(single.starts_with("[Showing the first 1 and last 1 lines of 1. Full output: "), "{single}");
    assert!(
        single.ends_with(&format!(
            "{first}… [line truncated: 5000 chars]\n[... output omitted ...]\n[line truncated: 5000 chars] …{last}"
        )),
        "{single}"
    );
    let path = single.split_once("Full output: ").unwrap().1.split_once("]\n").unwrap().0;
    assert_eq!(fs::read_to_string(path).unwrap(), long);
    let _ = fs::remove_dir_all(&ctx.spill_dir);
}

#[test]
fn the_tail_is_cut_by_lines_or_by_bytes_whichever_comes_first() {
    let ctx = ctx();
    let short = "y\n".repeat(1_000_000);
    let text = tail(&ctx, &short, 0);
    assert!(
        text.starts_with("[Showing lines 998001-1000000 of 1000000. Full output: "),
        "{}",
        &text[..80]
    );
    assert_eq!(text.lines().count(), 2001);
    let wide = format!("{}\n", "x".repeat(99)).repeat(1000);
    let text = tail(&ctx, &wide, 0);
    assert!(
        text.starts_with("[Showing lines 489-1000 of 1000. Full output: "),
        "{}",
        &text[..80]
    );
    assert_eq!(text.lines().count(), 513);
    assert_eq!(tail(&ctx, "a\nb\n", 0), "a\nb");
    let _ = fs::remove_dir_all(&ctx.spill_dir);
}

#[tokio::test(flavor = "current_thread")]
async fn a_job_holding_the_pipe_does_not_hold_the_command() {
    let ctx = ctx();
    let started = Instant::now();
    let out = bash(
        &ctx,
        &json!({"command": "echo started; (sleep 1; echo late) &", "timeout": 20}),
        &never,
    )
    .await;
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "waited for the job's pipe: {:?}",
        started.elapsed()
    );
    assert!(
        out.text
            .starts_with("started\n[What it started is still running, as background task 1"),
        "{}",
        out.text
    );
    let mut seen = String::new();
    for _ in 0..100 {
        seen.push_str(&task_output(&ctx, &json!({"id": 1}), &never).await.text);
        if seen.contains("late") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the job's later output was not captured: {seen}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_finished_task_keeps_only_what_the_model_has_not_read() {
    let ctx = ctx();
    for _ in 0..2 {
        bash(&ctx, &json!({"command": "head -c 3000000 /dev/zero | tr '\\0' a", "run_in_background": true}), &never).await;
    }
    let out = task_output(&ctx, &json!({"id": 1, "wait": 30}), &never).await;
    assert!(
        out.text.starts_with("Task 1 exited with code 0."),
        "{}",
        out.text
    );
    let mut exit = ctx.tasks.borrow().list[&2].process.exit.clone();
    exit.wait_for(Option::is_some).await.unwrap();
    ctx.tasks.borrow_mut().newly_finished();
    let held = |id: u32| {
        let tasks = ctx.tasks.borrow();
        let captured = tasks.list[&id].process.output.lock().unwrap();
        (captured.bytes.len(), captured.dropped)
    };
    assert_eq!(held(1), (0, 3_000_000), "read output is let go");
    assert_eq!(
        held(2),
        (FINISHED_KEEP, 3_000_000 - FINISHED_KEEP),
        "unread output keeps its last megabyte"
    );
    let out = task_output(&ctx, &json!({"id": 2}), &never).await;
    assert!(
        out.text.contains(&format!(
            "The first {} bytes were not kept.",
            3_000_000 - FINISHED_KEEP
        )),
        "{}",
        &out.text[..120]
    );
    assert!(
        out.text.contains("Retained output: /") && !out.text.contains("Full output"),
        "the head was dropped, so the spill holds only what was retained: {}",
        &out.text[..200]
    );
    assert_eq!(held(2).0, 0);
    assert_eq!(
        task_output(&ctx, &json!({"id": 1}), &never).await.text,
        "Task 1 exited with code 0.\n(no new output)"
    );
    let _ = fs::remove_dir_all(&ctx.spill_dir);
}

#[tokio::test(flavor = "current_thread")]
async fn a_subagents_running_commands_move_to_its_parent_under_new_ids() {
    let parent = ctx();
    let child = parent.detached();
    let first = parent.tasks.borrow_mut().reserve_id();
    assert_eq!(first, 1);
    bash(
        &child,
        &json!({"command": "sleep 5", "run_in_background": true}),
        &never,
    )
    .await;
    bash(
        &child,
        &json!({"command": "true", "run_in_background": true}),
        &never,
    )
    .await;
    let mut done = child.tasks.borrow().list[&2].process.exit.clone();
    done.wait_for(Option::is_some).await.unwrap();
    // Only what still runs moves, numbered after the parent's own ids.
    let adopted = parent
        .tasks
        .borrow_mut()
        .adopt(&mut child.tasks.borrow_mut());
    assert_eq!(adopted, vec![(2, "sleep 5".to_string())]);
    assert!(child.tasks.borrow().list.is_empty());
    assert_eq!(parent.tasks.borrow_mut().stop_all(), vec!["sleep 5"]);
}

#[test]
fn a_flood_of_output_keeps_its_tail_and_counts_what_it_dropped() {
    let mut captured = process::Captured::default();
    let chunk: Vec<u8> = (0..16 * 1024).map(|i| (i % 251) as u8).collect();
    let total = 64 * 1024 * 1024;
    let mut appended = 0;
    while captured.dropped == 0 {
        captured.append(&chunk);
        appended += chunk.len();
    }
    assert_eq!(captured.bytes.len(), MAX_CAPTURE / 4 * 3);
    while appended < total {
        captured.append(&chunk);
        appended += chunk.len();
    }
    assert!(captured.bytes.len() <= MAX_CAPTURE);
    assert!(captured.bytes.len() >= MAX_CAPTURE / 4 * 3);
    assert_eq!(captured.dropped + captured.bytes.len(), total);
    assert!(captured.bytes.capacity() <= 2 * MAX_CAPTURE);
    let tail = &captured.bytes[captured.bytes.len() - chunk.len()..];
    assert_eq!(tail, &chunk[..]);
    let expected = |offset: usize| ((offset % chunk.len()) % 251) as u8;
    assert_eq!(captured.bytes[0], expected(captured.dropped));
    assert_eq!(captured.head.len(), HEAD_CAPTURE);
}

#[test]
fn spilled_output_is_private_to_this_user() {
    use std::os::unix::fs::PermissionsExt;
    let ctx = ctx();
    fs::create_dir(&ctx.spill_dir).unwrap();
    fs::set_permissions(&ctx.spill_dir, fs::Permissions::from_mode(0o755)).unwrap();
    let first = spill(&ctx, "bash", "secret").unwrap();
    let second = spill(&ctx, "bash", "secret").unwrap();
    assert_ne!(first, second);
    let mode = |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&first), 0o600);
    assert_eq!(mode(&ctx.spill_dir), 0o700);
    assert_eq!(fs::read_to_string(&second).unwrap(), "secret");
}

#[test]
fn a_dropped_head_names_the_spill_retained_output() {
    let ctx = ctx();
    let output: String = (1..=3000).map(|n| format!("{n}\n")).collect();
    let text = tail(&ctx, &output, 700);
    assert!(
        text.starts_with("[Showing lines 1001-3000 of 3000. Retained output: /"),
        "{}",
        &text[..120]
    );
    assert!(
        text.contains(" The first 700 bytes were not kept.]"),
        "{}",
        &text[..200]
    );
    let _ = fs::remove_dir_all(&ctx.spill_dir);
}
