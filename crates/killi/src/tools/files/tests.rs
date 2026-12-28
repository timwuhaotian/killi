use super::*;
use serde_json::json;
#[cfg(unix)]
use std::path::Path;
#[cfg(unix)]
use std::process::Command;

fn ctx(dir: &std::path::Path) -> Context {
    Context::new(dir.to_path_buf(), dir.join("spill"))
}

#[cfg(unix)]
#[test]
fn failed_overwrites_leave_original_intact() {
    use std::os::unix::process::CommandExt;

    if let Ok(root) = std::env::var("KILLI_WRITE_FAILURE_TEST") {
        let dir = Path::new(&root);
        let context = ctx(dir);
        for name in ["write", "edit"] {
            let out = if name == "write" {
                write(
                    &context,
                    &json!({"path": name, "content": "replacement content"}),
                )
            } else {
                super::super::edit::edit(
                    &context,
                    &json!({"path": name, "old_string": "original", "new_string": "replacement content"}),
                )
            };
            assert!(out.is_error, "{name}: {}", out.text);
        }
        return;
    }
    let dir = crate::test_temp::TempDir::new("killi-write-failure");
    for name in ["write", "edit"] {
        fs::write(dir.join(name), "original").unwrap();
    }
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([
        "--exact",
        "tools::files::tests::failed_overwrites_leave_original_intact",
        "--nocapture",
    ])
    .env("KILLI_WRITE_FAILURE_TEST", dir.path());
    unsafe {
        cmd.pre_exec(|| {
            let limit = libc::rlimit {
                rlim_cur: 4,
                rlim_max: 4,
            };
            if libc::setrlimit(libc::RLIMIT_FSIZE, &limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
            Ok(())
        });
    }
    let result = cmd.output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stdout)
    );
    for name in ["edit", "write"] {
        assert_eq!(fs::read(dir.join(name)).unwrap(), b"original", "{name}");
    }
}

#[cfg(unix)]
#[test]
fn writes_follow_symlinks_and_keep_permissions() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = crate::test_temp::TempDir::new("killi-write-link");
    let target = dir.join("target");
    fs::write(&target, "original").unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();
    symlink("target", dir.join("link")).unwrap();
    let out = write(&ctx(&dir), &json!({"path": "link", "content": "new"}));
    assert!(!out.is_error, "{}", out.text);
    assert!(dir.join("link").is_symlink());
    assert_eq!(fs::read(&target).unwrap(), b"new");
    assert_eq!(
        fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o640
    );
    let out = super::super::edit::edit(
        &ctx(&dir),
        &json!({"path": "link", "old_string": "new", "new_string": "edited"}),
    );
    assert!(!out.is_error, "{}", out.text);
    assert_eq!(fs::read(&target).unwrap(), b"edited");
    assert!(dir.join("link").is_symlink());
    assert_eq!(
        fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o640
    );
    symlink("missing", dir.join("dangling")).unwrap();
    let out = write(
        &ctx(&dir),
        &json!({"path": "dangling", "content": "created"}),
    );
    assert!(!out.is_error, "{}", out.text);
    assert!(dir.join("dangling").is_symlink());
    assert_eq!(fs::read(dir.join("missing")).unwrap(), b"created");
}

#[cfg(unix)]
#[test]
fn writes_reject_hard_links_and_extended_attributes() {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let dir = crate::test_temp::TempDir::new("killi-write-metadata");
    let context = ctx(&dir);
    let path = dir.join("file");
    fs::write(&path, "original").unwrap();
    fs::hard_link(&path, dir.join("other")).unwrap();
    let attempt = || write(&context, &json!({"path": "file", "content": "changed"}));
    assert!(attempt().is_error);
    let edit = || {
        super::super::edit::edit(
            &context,
            &json!({"path": "file", "old_string": "original", "new_string": "changed"}),
        )
    };
    assert!(edit().is_error);
    assert_eq!(fs::read(dir.join("other")).unwrap(), b"original");
    fs::remove_file(dir.join("other")).unwrap();
    let name = CString::new(if cfg!(target_os = "macos") {
        "org.killi.test"
    } else {
        "user.killi_test"
    })
    .unwrap();
    let path_c = CString::new(path.as_os_str().as_bytes()).unwrap();
    #[cfg(target_os = "macos")]
    let result = unsafe {
        libc::setxattr(
            path_c.as_ptr(),
            name.as_ptr(),
            b"value".as_ptr().cast(),
            5,
            0,
            0,
        )
    };
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::setxattr(
            path_c.as_ptr(),
            name.as_ptr(),
            b"value".as_ptr().cast(),
            5,
            0,
        )
    };
    assert_eq!(result, 0, "{}", std::io::Error::last_os_error());
    let out = attempt();
    assert!(out.is_error);
    assert!(out.text.contains(name.to_str().unwrap()), "{}", out.text);
    assert!(edit().is_error);
    assert_eq!(fs::read(&path).unwrap(), b"original");
}

#[cfg(unix)]
#[test]
fn new_files_obey_umask() {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::CommandExt;
    if let Ok(root) = std::env::var("KILLI_WRITE_UMASK_TEST") {
        let dir = Path::new(&root);
        let out = write(&ctx(dir), &json!({"path": "new", "content": "new"}));
        assert!(!out.is_error, "{}", out.text);
        assert_eq!(
            fs::metadata(dir.join("new")).unwrap().permissions().mode() & 0o777,
            0o640
        );
        return;
    }
    let dir = crate::test_temp::TempDir::new("killi-write-umask");
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", "tools::files::tests::new_files_obey_umask"])
        .env("KILLI_WRITE_UMASK_TEST", dir.path());
    unsafe {
        cmd.pre_exec(|| {
            libc::umask(0o137);
            Ok(())
        });
    }
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "{} {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[tokio::test(flavor = "current_thread")]
async fn read_numbers_lines_and_points_to_the_rest() {
    let dir = crate::test_temp::TempDir::new("killi-read");
    let body: String = (1..=5).map(|n| format!("line {n}\r\n")).collect();
    fs::write(dir.join("a.txt"), body).unwrap();
    let out = read(
        &ctx(&dir),
        &json!({"path": "a.txt", "offset": 2, "limit": 2}),
    )
    .await;
    assert_eq!(
        out.text,
        "2\tline 2\n3\tline 3\n[Showing lines 2-3 of 5. Use offset=4 to continue.]"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn read_span_reads_back_every_brief_read_writes() {
    let dir = crate::test_temp::TempDir::new("killi-read-span");
    fs::write(dir.join("a.txt"), "a\nb\nc\n").unwrap();
    fs::write(dir.join("one.txt"), "a\n").unwrap();
    let span = async |args: Value| read_span(&read(&ctx(&dir), &args).await.brief);
    assert_eq!(span(json!({"path": "a.txt"})).await, Some((1, 3)));
    assert_eq!(span(json!({"path": "one.txt"})).await, Some((1, 1)));
    assert_eq!(
        span(json!({"path": "a.txt", "offset": 2, "limit": 1})).await,
        Some((2, 2))
    );
    assert_eq!(
        span(json!({"path": "a.txt", "offset": 2})).await,
        Some((2, 3))
    );
    assert_eq!(span(json!({"path": "missing.txt"})).await, None);
}

#[tokio::test(flavor = "current_thread")]
async fn offset_and_limit_arrive_as_strings_too() {
    let dir = crate::test_temp::TempDir::new("killi-read-str");
    fs::write(dir.join("a.txt"), "a\nb\nc\n").unwrap();
    let out = read(
        &ctx(&dir),
        &json!({"path": "a.txt", "offset": "2", "limit": "1"}),
    )
    .await;
    assert_eq!(
        out.text,
        "2\tb\n[Showing lines 2-2 of 3. Use offset=3 to continue.]"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_file_too_large_to_read_whole_is_not_read() {
    let dir = crate::test_temp::TempDir::new("killi-bigread");
    let file = fs::File::create(dir.join("big.log")).unwrap();
    file.set_len(MAX_READ + 1).unwrap();
    let out = read(&ctx(&dir), &json!({"path": "big.log"})).await;
    assert!(
        out.is_error && out.text.contains("too large to read whole"),
        "{}",
        out.text
    );
    let image = fs::File::create(dir.join("big.png")).unwrap();
    image.set_len(MAX_READ + 1).unwrap();
    let out = read(&ctx(&dir), &json!({"path": "big.png"})).await;
    assert!(
        out.is_error && out.text.contains("too large to read whole"),
        "an image is not handed to a shrinker at any size: {}",
        out.text
    );
    fs::write(dir.join("ok.txt"), "a\nb\n").unwrap();
    assert_eq!(
        read(&ctx(&dir), &json!({"path": "ok.txt", "offset": 2}))
            .await
            .text,
        "2\tb\n"
    );
    assert!(
        read(&ctx(&dir), &json!({"path": "ok.txt", "offset": 3}))
            .await
            .is_error
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn read_opens_only_regular_files() {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let dir = crate::test_temp::TempDir::new("killi-read-files");
    let pipe = dir.join("pipe");
    let name = CString::new(pipe.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let out = read(&ctx(&dir), &json!({"path": "pipe"})).await;
    assert!(
        out.is_error && out.text.contains("not a regular file"),
        "{}",
        out.text
    );
    let out = read(&ctx(&dir), &json!({"path": "."})).await;
    assert!(
        out.is_error && out.text.contains("is a directory"),
        "{}",
        out.text
    );
}

#[test]
fn crlf_and_bom_round_trip() {
    let file = TextFile::decode("\u{feff}a\r\nb\r\n".as_bytes().to_vec());
    assert_eq!(file.text, "a\nb\n");
    assert_eq!(file.encode("a\nc\n"), "\u{feff}a\r\nc\r\n");
}
