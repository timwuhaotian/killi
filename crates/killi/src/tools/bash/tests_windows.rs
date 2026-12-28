use super::*;
use serde_json::json;
use std::fs;

fn ctx() -> Context {
    let tmp = crate::test_temp::TempDir::new("killi-bash-windows");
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
        &json!({"command": "echo out& echo err 1>&2& exit 3"}),
        &never,
    )
    .await;
    assert!(out.is_error);
    assert!(out.text.contains("out"), "{}", out.text);
    assert!(out.text.contains("err"), "{}", out.text);
    assert!(
        out.text.contains("[Command exited with code 3]"),
        "{}",
        out.text
    );
}

#[tokio::test(flavor = "current_thread")]
async fn cwd_picks_the_directory_and_must_exist() {
    let ctx = ctx();
    let sub = ctx.cwd.join(format!("killi-cwd-{}", std::process::id()));
    fs::create_dir_all(&sub).unwrap();
    let out = bash(&ctx, &json!({"command": "cd", "cwd": sub}), &never).await;
    assert!(!out.is_error, "{}", out.text);
    let expected = sub.canonicalize().unwrap();
    let actual = std::path::Path::new(out.text.trim())
        .canonicalize()
        .unwrap();
    assert_eq!(actual, expected, "{}", out.text);
    let out = bash(
        &ctx,
        &json!({"command": "cd", "cwd": "no-such-dir"}),
        &never,
    )
    .await;
    assert!(out.is_error);
    assert_eq!(out.text, "cwd no-such-dir is not a directory.");
}

#[tokio::test(flavor = "current_thread")]
async fn a_silent_success_says_so_with_its_exit_code() {
    let out = bash(&ctx(), &json!({"command": "exit /b 0"}), &never).await;
    assert!(!out.is_error);
    assert_eq!(out.text, "(no output, exit code 0)");
    assert_eq!(out.brief, "no output");
}

#[tokio::test(flavor = "current_thread")]
async fn a_background_command_can_be_stopped() {
    let ctx = ctx();
    bash(
        &ctx,
        &json!({"command": "ping -n 30 127.0.0.1 >nul", "run_in_background": true}),
        &never,
    )
    .await;
    assert_eq!(task_stop(&ctx, &json!({"id": "1"})).text, "Stopped task 1.");
}
