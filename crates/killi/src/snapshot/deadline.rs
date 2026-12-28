use std::io::{ErrorKind, Read, Write};
#[cfg(unix)]
use std::os::fd::AsRawFd;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

const PIPE_GRACE: Duration = Duration::from_secs(2);

#[cfg(unix)]
const DRAIN_POLL_MS: libc::c_int = 50;

#[derive(Debug)]
pub(super) struct TimedOut(Duration);

impl std::fmt::Display for TimedOut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "it ran past {} s and was stopped", self.0.as_secs())
    }
}

impl std::error::Error for TimedOut {}

#[derive(Debug)]
pub(super) struct Canceled;

impl std::fmt::Display for Canceled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("it was given up on and stopped")
    }
}

impl std::error::Error for Canceled {}

pub(super) fn stopped(error: &anyhow::Error) -> bool {
    error.is::<TimedOut>() || error.is::<Canceled>()
}

pub(super) fn output(
    command: &mut Command,
    input: Option<Vec<u8>>,
    limit: Duration,
    cancel: &AtomicBool,
) -> Result<Output> {
    if cancel.load(Ordering::Relaxed) {
        return Err(Canceled.into());
    }
    #[cfg(unix)]
    let command = command.process_group(0);
    #[cfg(windows)]
    let command = command.creation_flags(0x0800_0000);
    let mut child = command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("could not run git")?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        std::thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
    }
    let given_up = GiveUp(Arc::new(AtomicBool::new(false)));
    let stdout = drain(child.stdout.take(), given_up.0.clone());
    let stderr = drain(child.stderr.take(), given_up.0.clone());
    let start = Instant::now();
    let mut pause = Duration::from_millis(1);
    let status = loop {
        if let Some(status) = child.try_wait().context("could not wait for git")? {
            break status;
        }
        let elapsed = start.elapsed();
        let canceled = cancel.load(Ordering::Relaxed);
        if canceled || elapsed >= limit {
            #[cfg(unix)]
            kill_unix_group(child.id());
            #[cfg(windows)]
            kill_windows_tree(child.id());
            let _ = child.wait();
            return Err(if canceled {
                Canceled.into()
            } else {
                TimedOut(limit).into()
            });
        }
        std::thread::sleep(pause.min(limit - elapsed));
        pause = (pause * 2).min(Duration::from_millis(20));
    };
    let (Ok(stdout), Ok(stderr)) = (
        stdout.recv_timeout(PIPE_GRACE),
        stderr.recv_timeout(PIPE_GRACE),
    ) else {
        bail!("git exited, but something it started still holds its output open");
    };
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

#[cfg(unix)]
fn kill_unix_group(pid: u32) {
    unsafe { libc::killpg(pid as libc::pid_t, libc::SIGKILL) };
}

#[cfg(windows)]
fn kill_windows_tree(pid: u32) {
    let system = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("System32")
        .join("taskkill.exe");
    let _ = Command::new(system)
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .creation_flags(0x0800_0000)
        .output();
}

struct GiveUp(Arc<AtomicBool>);

impl Drop for GiveUp {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[cfg(unix)]
fn drain(
    pipe: Option<impl Read + AsRawFd + Send + 'static>,
    given_up: Arc<AtomicBool>,
) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        if let Some(mut pipe) = pipe {
            let mut buffer = vec![0; 64 * 1024];
            while !given_up.load(Ordering::Relaxed) {
                let mut ready = libc::pollfd {
                    fd: pipe.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                // SAFETY: one pollfd for a descriptor this thread owns, for the length given.
                match unsafe { libc::poll(&mut ready, 1, DRAIN_POLL_MS) } {
                    0 => continue,
                    n if n < 0 => {
                        if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted {
                            continue;
                        }
                        break;
                    }
                    _ => {}
                }
                match pipe.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(n) => out.extend_from_slice(&buffer[..n]),
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        }
        let _ = tx.send(out);
    });
    rx
}

#[cfg(windows)]
fn drain(
    pipe: Option<impl Read + Send + 'static>,
    given_up: Arc<AtomicBool>,
) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        if let Some(mut pipe) = pipe {
            let mut buffer = vec![0; 64 * 1024];
            while !given_up.load(Ordering::Relaxed) {
                match pipe.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(n) => out.extend_from_slice(&buffer[..n]),
                    Err(e) if e.kind() == ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
        }
        let _ = tx.send(out);
    });
    rx
}
