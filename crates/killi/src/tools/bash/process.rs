use super::*;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::sync::watch;

pub(super) struct Process {
    pub(super) pgid: u32,
    pub(super) output: Arc<Mutex<Captured>>,
    pub(super) exit: watch::Receiver<Option<Exit>>,
}

#[derive(Default)]
pub(super) struct Captured {
    pub(super) bytes: Vec<u8>,
    pub(super) head: Vec<u8>,

    pub(super) dropped: usize,

    pub(super) last: Option<Instant>,
}

impl Captured {
    pub(super) fn append(&mut self, chunk: &[u8]) {
        let head = HEAD_CAPTURE
            .saturating_sub(self.head.len())
            .min(chunk.len());
        self.head.extend_from_slice(&chunk[..head]);
        self.bytes.extend_from_slice(chunk);
        self.last = Some(Instant::now());
        if self.bytes.len() > MAX_CAPTURE {
            self.trim(MAX_CAPTURE / 4 * 3);
        }
    }

    pub(super) fn trim(&mut self, keep: usize) {
        if let Some(excess) = self.bytes.len().checked_sub(keep).filter(|&n| n > 0) {
            self.bytes.drain(..excess);
            self.dropped += excess;
        }
        if self.bytes.capacity() > 2 * self.bytes.len().max(keep) {
            self.bytes.shrink_to_fit();
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Exit {
    Code(i32),

    Pipeline(i32),

    Answer(&'static str),
    Signal,
}

static GROUPS: Mutex<BTreeMap<u32, watch::Receiver<Option<Exit>>>> = Mutex::new(BTreeMap::new());

pub(super) fn groups() -> MutexGuard<'static, BTreeMap<u32, watch::Receiver<Option<Exit>>>> {
    GROUPS.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(unix)]
fn group_running(pgid: u32, leader_reaped: bool) -> bool {
    let pgid = pgid as libc::pid_t;
    // SAFETY: signal 0 sends nothing; it only checks that the group or process exists.
    let group = pgid > 0 && unsafe { libc::killpg(pgid, 0) } == 0;
    group && !(leader_reaped && unsafe { libc::kill(pgid, 0) } == 0)
}

#[cfg(windows)]
fn group_running(pgid: u32, leader_reaped: bool) -> bool {
    crate::broker::windows_group_running(pgid).unwrap_or(!leader_reaped)
}

pub(crate) use crate::broker::kill_tree;

pub fn kill_all() {
    for (&pgid, exit) in groups().iter() {
        if group_running(pgid, exit.borrow().is_some()) {
            kill_tree(pgid);
        }
    }
}

pub struct Tracked {
    pgid: u32,
}

pub fn track(pgid: u32) -> Tracked {
    let (_, exit) = watch::channel(None);
    groups().insert(pgid, exit);
    Tracked { pgid }
}

impl Drop for Tracked {
    fn drop(&mut self) {
        groups().remove(&self.pgid);
    }
}

impl Exit {
    pub(super) fn describe(self) -> String {
        match self {
            Exit::Code(code) => format!("exited with code {code}"),
            Exit::Pipeline(code) => format!(
                "exited with code 0 but an earlier stage of its pipeline exited with {code}"
            ),
            Exit::Answer(program) => {
                format!("exited with code 1 ({})", super::pipeline::answer(program))
            }
            Exit::Signal => "was killed by a signal".into(),
        }
    }

    pub(super) fn failed(self) -> bool {
        !matches!(self, Exit::Code(0) | Exit::Answer(_))
    }
}

#[cfg(unix)]
fn status_file() -> Option<PathBuf> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let path = std::env::temp_dir().join(format!(
        "killi-pipestatus-{}-{nanos}-{n}",
        std::process::id()
    ));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .ok()
        .map(|_| path)
}

#[cfg(unix)]
fn quoted(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('$', "\\$")
        .replace('`', "\\`")
}

fn shell_exit(code: Option<i32>, path: Option<&Path>, command: &str) -> Exit {
    let stages = super::pipeline::last_stages(command);
    let statuses = path
        .and_then(|path| {
            let statuses = std::fs::read_to_string(path).ok();
            let _ = std::fs::remove_file(path);
            statuses
        })
        .and_then(|statuses| {
            statuses
                .split_whitespace()
                .map(|code| code.parse::<i32>().ok())
                .collect::<Option<Vec<_>>>()
        });

    let named = statuses
        .as_deref()
        .filter(|codes| codes.len() == stages.len())
        .map(|_| stages.as_slice());
    let codes = statuses.or_else(|| {
        (stages.len() == 1 && super::pipeline::one_pipeline(command))
            .then(|| code.map(|code| vec![code]))
            .flatten()
    });
    let hidden = codes
        .as_deref()
        .and_then(|codes| super::pipeline::hidden_failure(named, codes));
    match (code, hidden) {
        (Some(0), Some(code)) => Exit::Pipeline(code),
        (Some(1), None) => codes
            .as_deref()
            .and_then(|codes| super::pipeline::last_answer(&stages, codes))
            .map_or(Exit::Code(1), Exit::Answer),
        (Some(code), _) => Exit::Code(code),
        (None, _) => Exit::Signal,
    }
}

pub trait OwnSession {
    fn own_session(&mut self) -> &mut Self;
}

#[cfg(unix)]
fn setsid() -> std::io::Result<()> {
    // SAFETY: setsid takes no arguments and is async-signal-safe, as `pre_exec` requires.
    if unsafe { libc::setsid() } == -1 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

impl OwnSession for Command {
    fn own_session(&mut self) -> &mut Self {
        #[cfg(unix)]
        {
            // SAFETY: the closure only calls setsid.
            unsafe { self.pre_exec(setsid) }
        }
        #[cfg(not(unix))]
        self
    }
}

impl OwnSession for std::process::Command {
    fn own_session(&mut self) -> &mut Self {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // SAFETY: the closure only calls setsid.
            unsafe { self.pre_exec(setsid) }
        }
        #[cfg(not(unix))]
        self
    }
}

const READ_ONLY_GIT: [(&str, &str); 2] = [
    ("safe.bareRepository", "explicit"),
    ("core.fsmonitor", "false"),
];

const MAX_INHERITED_GIT_CONFIG: usize = 1_000;

fn read_only_git_env(count: Option<&str>) -> Vec<(String, String)> {
    let (first, total) = count
        .and_then(|n| n.trim().parse::<usize>().ok())
        .filter(|n| *n <= MAX_INHERITED_GIT_CONFIG)
        .and_then(|n| Some((n, n.checked_add(READ_ONLY_GIT.len())?)))
        .unwrap_or((0, READ_ONLY_GIT.len()));
    let mut env = vec![("GIT_CONFIG_COUNT".to_string(), total.to_string())];
    for (n, (key, value)) in READ_ONLY_GIT.iter().enumerate() {
        env.push((format!("GIT_CONFIG_KEY_{}", first + n), key.to_string()));
        env.push((format!("GIT_CONFIG_VALUE_{}", first + n), value.to_string()));
    }
    env
}

impl Process {
    pub(super) fn spawn(dir: &Path, command: &str, _read_only: bool) -> std::io::Result<Self> {
        #[cfg(unix)]
        let status_file = if command.contains('|') {
            status_file()
        } else {
            None
        };
        #[cfg(windows)]
        let status_file: Option<PathBuf> = None;
        #[cfg(unix)]
        let script = match &status_file {
            Some(path) => format!(
                "exec 2>&1\ntrap 'echo \"${{PIPESTATUS[@]}}\" >\"{}\"' EXIT\n{command}",
                quoted(path)
            ),
            None => format!("exec 2>&1\n{command}"),
        };
        #[cfg(windows)]
        let script = format!("@echo off\r\n{command}");
        let git = if _read_only {
            read_only_git_env(std::env::var("GIT_CONFIG_COUNT").ok().as_deref())
        } else {
            Vec::new()
        };
        #[cfg(unix)]
        let mut shell = Command::new("/bin/bash");
        #[cfg(unix)]
        let shell = shell.envs(git);
        #[cfg(windows)]
        let mut shell = Command::new(crate::broker::system_command("cmd.exe"));
        #[cfg(windows)]
        let shell = shell.envs(git);
        #[cfg(windows)]
        let shell = shell.args(["/D", "/S", "/C"]);
        #[cfg(unix)]
        let spawned = shell.arg("-c").arg(script);
        #[cfg(windows)]
        let spawned = shell.raw_arg(format!("\"{script}\""));
        #[cfg(windows)]
        spawned.creation_flags(0x0000_0004);
        let spawned = spawned
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr({
                #[cfg(unix)]
                {
                    Stdio::null()
                }
                #[cfg(windows)]
                {
                    Stdio::piped()
                }
            })
            .env("NO_COLOR", "1")
            .env("TERM", "dumb")
            .env("PAGER", "cat")
            .env("GIT_PAGER", "cat")
            .env(crate::live::PID_VAR, std::process::id().to_string())
            .own_session();
        let spawned = spawned.spawn();
        let mut child = match spawned {
            Ok(child) => child,
            Err(error) => {
                if let Some(path) = &status_file {
                    let _ = std::fs::remove_file(path);
                }
                return Err(error);
            }
        };
        let pgid = child.id().unwrap_or_default();
        #[cfg(windows)]
        crate::broker::register_child(&child)?;
        let mut stdout = child.stdout.take().expect("stdout is piped");
        #[cfg(windows)]
        let stderr = child.stderr.take().expect("stderr is piped");
        let output = Arc::new(Mutex::new(Captured::default()));
        let (tx, exit) = watch::channel(None);
        let sink = output.clone();
        #[cfg(windows)]
        let stderr_sink = sink.clone();
        #[cfg(windows)]
        let mut stderr_task = tokio::spawn(async move {
            let mut stderr = stderr;
            let mut buf = [0u8; 16 * 1024];
            while let Ok(n) = stderr.read(&mut buf).await {
                if n == 0 {
                    break;
                }
                stderr_sink.lock().expect("output lock").append(&buf[..n]);
            }
        });
        let command = command.to_string();

        tokio::spawn(async move {
            let mut buf = [0u8; 16 * 1024];
            let mut reading = true;
            let mut ended = false;
            while reading || !ended {
                tokio::select! {
                    n = stdout.read(&mut buf), if reading => match n {
                        Ok(0) | Err(_) => reading = false,
                        Ok(n) => sink.lock().expect("output lock").append(&buf[..n]),
                    },
                    status = child.wait(), if !ended => {
                        ended = true;


                        while reading {
                            match tokio::time::timeout(DRAIN, stdout.read(&mut buf)).await {
                                Ok(Ok(n)) if n > 0 => sink.lock().expect("output lock").append(&buf[..n]),
                                Ok(_) => reading = false,
                                Err(_) => break,
                            }
                        }
                        #[cfg(windows)]
                        {
                            let _ = tokio::time::timeout(DRAIN, &mut stderr_task).await;
                            stderr_task.abort();
                        }
                        let _ = tx.send(Some(shell_exit(
                            status.ok().and_then(|s| s.code()),
                            status_file.as_deref(),
                            &command,
                        )));
                    }
                }
            }
        });
        groups().insert(pgid, exit.clone());
        Ok(Self { pgid, output, exit })
    }

    pub(super) fn exit(&self) -> Option<Exit> {
        *self.exit.borrow()
    }

    pub(super) fn running(&self) -> bool {
        group_running(self.pgid, self.exit().is_some())
    }

    pub(super) async fn wait(&mut self, limit: Duration) -> Option<Exit> {
        let _ = tokio::time::timeout(limit, self.exit.wait_for(Option::is_some)).await;
        self.exit()
    }

    pub(super) fn kill(&self) {
        if !self.running() {
            return;
        }
        let pgid = self.pgid;
        kill_tree(pgid);
        let exit = self.exit.clone();
        std::thread::spawn(move || {
            for _ in 0..20 {
                std::thread::sleep(Duration::from_millis(50));
                if !group_running(pgid, exit.borrow().is_some()) {
                    return;
                }
                kill_tree(pgid);
            }
        });
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.kill();
        groups().remove(&self.pgid);
    }
}

pub(super) async fn wait_for_group(
    pgid: u32,
    mut exit: watch::Receiver<Option<Exit>>,
    limit: Duration,
) {
    let deadline = Instant::now() + limit;
    let _ = tokio::time::timeout(limit, exit.wait_for(Option::is_some)).await;
    while exit.borrow().is_some() && group_running(pgid, true) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::read_only_git_env;

    #[test]
    fn read_only_git_config_follows_the_entries_already_set() {
        let pairs = |count| {
            read_only_git_env(count)
                .into_iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            pairs(None),
            [
                "GIT_CONFIG_COUNT=2",
                "GIT_CONFIG_KEY_0=safe.bareRepository",
                "GIT_CONFIG_VALUE_0=explicit",
                "GIT_CONFIG_KEY_1=core.fsmonitor",
                "GIT_CONFIG_VALUE_1=false",
            ]
        );
        assert_eq!(
            pairs(Some("3")),
            [
                "GIT_CONFIG_COUNT=5",
                "GIT_CONFIG_KEY_3=safe.bareRepository",
                "GIT_CONFIG_VALUE_3=explicit",
                "GIT_CONFIG_KEY_4=core.fsmonitor",
                "GIT_CONFIG_VALUE_4=false",
            ]
        );
        let alone = pairs(None);
        for bogus in [
            "x",
            "-1",
            "",
            "18446744073709551615",
            "99999999999999999999",
            "1001",
        ] {
            assert_eq!(pairs(Some(bogus)), alone, "GIT_CONFIG_COUNT={bogus:?}");
        }
        assert_eq!(pairs(Some(" 1000 "))[0], "GIT_CONFIG_COUNT=1002");
    }
}
