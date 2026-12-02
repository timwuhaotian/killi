//! The append-only session log: every message exactly as it was sent, so a resumed session
//! sends the same bytes again and its cached prefix still hits. One live session holds the
//! log's lock, so no two sessions ever write the same file.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::config::killi_home;

mod choice;
mod list;
mod load;
mod open;
mod prune;
mod replay;

pub use choice::{last_choice, save_choice};
pub use list::{Listed, list, list_all};
pub use load::{BgRecord, Choice, LoadReport, Loaded, load_reported};
pub use open::{cut_off_latest, named};
pub use prune::prune;
pub use replay::{COMPACTED_MARK, Replayed, replay, user_prompts};

use list::{list_all_in, scan_prompts};
use replay::text_prompts;

#[cfg(test)]
use choice::{read_choice, write_choice};
#[cfg(test)]
use prune::{deletable, prune_in};
#[cfg(test)]
use replay::{guess_end, strip_reminders};

pub struct Session {
    pub id: String,
    pub log_path: PathBuf,
    /// Holds files saved for this session: full outputs of truncated commands, subagent logs.
    pub dir: PathBuf,
    file: File,
    /// A failed write left part of a line that could not be cut off again, so the next record
    /// starts on a line of its own.
    torn: bool,
}

pub(crate) fn project_dir(cwd: &Path) -> PathBuf {
    killi_home()
        .join("sessions")
        .join(cwd.to_string_lossy().replace('/', "-"))
}

impl Session {
    pub fn create(cwd: &Path) -> Result<Self> {
        let root = project_dir(cwd);
        create_private_dir(&root)?;
        if let Some(sessions) = root.parent() {
            make_private(sessions);
        }
        Self::create_in(&root)
    }

    /// Names a log for this second and this process, taking the next name when the same second
    /// already saw one: `/new` twice in a row, or a pid handed out again.
    fn create_in(root: &Path) -> Result<Self> {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let stem = format!("{secs}-{}", std::process::id());
        for n in 1..=100 {
            let name = if n == 1 {
                stem.clone()
            } else {
                format!("{stem}-{n}")
            };
            match Self::open_new(root.join(format!("{name}.jsonl"))) {
                Ok(session) => return Ok(session),
                Err(err) if n < 100 && name_taken(&err) => continue,
                Err(err) => return Err(err),
            }
        }
        bail!("every log name for second {secs} is already taken")
    }

    /// A subagent's log, kept in its parent's session folder: the next free `agent-N.jsonl`
    /// from `n` on, so a resumed session whose children count restarted at 0 doesn't fail
    /// against the logs its earlier subagents left. Returns the log and the N it used.
    pub fn child(&self, n: usize) -> Result<(Self, usize)> {
        Self::numbered(&self.dir, "agent", n)
    }

    /// How many `agent-N.jsonl` logs this session's folder holds: a resumed session seeds its
    /// children count with it, so its next subagent's log is named past the ones earlier ones
    /// took instead of colliding with them first.
    pub fn child_logs(&self) -> usize {
        fs::read_dir(&self.dir)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter(|entry| is_child_log(&entry.file_name()))
                    .count()
            })
            .unwrap_or(0)
    }

    /// The log of a task another session sent, kept in `dir` — the folder of the session
    /// running it — as the next free `task-N.jsonl` from `n` on. It sits beside that session's
    /// subagent logs, not among the project's sessions: a task is not a conversation the user
    /// had, so `killi -c` and `/resume` never offer it.
    pub fn task(dir: &Path, n: usize) -> Result<Self> {
        Self::numbered(dir, "task", n).map(|(session, _)| session)
    }

    /// The next free `<stem>-N.jsonl` in `dir` from `n` on, and the N it used. A name already
    /// taken moves the scan to the next one, however many logs the folder holds: a resumed
    /// session seeds its children count low, so it can start among names in use.
    fn numbered(dir: &Path, stem: &str, n: usize) -> Result<(Self, usize)> {
        create_private_dir(dir)?;
        let mut used = n;
        loop {
            match Self::open_new(dir.join(format!("{stem}-{used}.jsonl"))) {
                Ok(session) => return Ok((session, used)),
                Err(err) if name_taken(&err) => used += 1,
                Err(err) => return Err(err),
            }
        }
    }

    fn open_new(log_path: PathBuf) -> Result<Self> {
        let file = OpenOptions::new()
            .create_new(true)
            .append(true)
            .mode(0o600)
            .open(&log_path)
            .with_context(|| format!("could not create {}", log_path.display()))?;
        Self::holding(log_path, file)
    }

    /// Reopens an existing log to append to it. A file that doesn't end with a newline — its
    /// last line torn by a crash — gets one first, so the next record isn't glued onto it.
    pub fn open(log_path: &Path) -> Result<Self> {
        let mut file = OpenOptions::new()
            .append(true)
            .read(true)
            .open(log_path)
            .with_context(|| format!("could not open {}", log_path.display()))?;
        lock(&file, log_path)?;
        if file.metadata()?.len() > 0 {
            file.seek(SeekFrom::End(-1))?;
            let mut last = [0u8];
            file.read_exact(&mut last)?;
            if last[0] != b'\n' {
                file.write_all(b"\n")
                    .with_context(|| format!("could not write {}", log_path.display()))?;
            }
        }
        Ok(Self::from_parts(log_path.to_path_buf(), file))
    }

    /// Locks the log before reading it and keeps that lock with the replayed history.
    pub fn resume(log_path: &Path) -> Result<(Self, LoadReport)> {
        let mut session = Self::open(log_path)?;
        session.file.seek(SeekFrom::Start(0))?;
        let mut bytes = Vec::new();
        session
            .file
            .read_to_end(&mut bytes)
            .with_context(|| format!("could not read {}", log_path.display()))?;
        let report = load::load_bytes(log_path, &bytes)?;
        Ok((session, report))
    }

    /// Takes the log's exclusive lock and holds it until the `Session` is dropped or the
    /// process ends: two sessions writing one log interleave their records, and the log can
    /// never be resumed again.
    fn holding(log_path: PathBuf, file: File) -> Result<Self> {
        lock(&file, &log_path)?;
        Ok(Self::from_parts(log_path, file))
    }

    fn from_parts(log_path: PathBuf, file: File) -> Self {
        let id = log_path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        Self {
            dir: log_path.with_extension(""),
            id,
            log_path,
            file,
            torn: false,
        }
    }

    /// A second handle on this log, for a record written where the session can't be borrowed:
    /// a request dropped before it settled. It shares the lock, so dropping it keeps the log
    /// held.
    pub fn try_clone(&self) -> Result<Self> {
        let file = self
            .file
            .try_clone()
            .with_context(|| format!("could not reopen {}", self.log_path.display()))?;
        Ok(Self::from_parts(self.log_path.clone(), file))
    }

    /// Deletes the log and its folder, for a session in which nothing happened. A folder that
    /// holds saved files is left alone.
    pub fn discard(&self) {
        let _ = fs::remove_file(&self.log_path);
        let _ = fs::remove_dir(&self.dir);
    }

    /// Appends an entry, stamped with the time in milliseconds (`ts`), so a log shows when
    /// things happened. The stamp sits beside the entry's data and is never sent to a model.
    /// The line is built first and written once: formatting straight into the file costs a
    /// `write` per JSON fragment.
    pub fn record(&mut self, entry: &Value) -> Result<()> {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let line = stamped(entry, u64::try_from(ts).unwrap_or(u64::MAX));
        append_line(&self.file, &mut &self.file, line.as_bytes(), &mut self.torn)
            .with_context(|| format!("could not write {}", self.log_path.display()))
    }
}

/// How a tool call ended, as the log kept it beside the result.
#[derive(Debug, Default, PartialEq)]
pub struct ToolEnd {
    pub is_error: bool,
    pub brief: String,
}

/// What `prune` removed: how many sessions, and how many bytes they took.
#[derive(Debug, Default, PartialEq)]
pub struct Pruned {
    pub sessions: usize,
    pub bytes: u64,
}

/// Replays a log: messages in order, restarting from the summary at each compaction.
/// Resume loads once under the session lock; only the tests call this.
#[allow(dead_code)]
pub fn load(path: &Path) -> Result<Loaded> {
    Ok(load_reported(path)?.loaded)
}

/// Whether `name` is an `agent-N.jsonl` subagent log.
fn is_child_log(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .and_then(|name| name.strip_prefix("agent-"))
        .and_then(|rest| rest.strip_suffix(".jsonl"))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Whether `create`'s name was already taken, so it can try the next one.
fn name_taken(err: &anyhow::Error) -> bool {
    err.root_cause()
        .downcast_ref::<std::io::Error>()
        .is_some_and(|e| e.kind() == std::io::ErrorKind::AlreadyExists)
}

/// How long a log's lock is tried for before it reads as a running session's. Someone who is
/// no session can hold it for a moment: another killi asking `is_locked`, or a command just
/// forked, which keeps a copy of every open file, and its lock, until it execs. Those let go
/// within 15 ms on a busy machine; a session never does.
const LOCK_WAIT: Duration = Duration::from_millis(500);

/// Takes the log's exclusive lock for `file`, held until the `Session` is dropped. A log
/// deleted while its lock was waited for, as `prune` deletes one under that lock, is refused:
/// a session would go on writing to a file nothing can open again.
fn lock(file: &File, log_path: &Path) -> Result<()> {
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) if start.elapsed() < LOCK_WAIT => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(TryLockError::WouldBlock) => bail!(
                "session is in use: {} is held by a session that is still running; continue it there, or start /new",
                log_path.display()
            ),
            Err(err) => {
                return Err(err).with_context(|| format!("could not lock {}", log_path.display()));
            }
        }
    }
    if file.metadata().is_ok_and(|meta| meta.nlink() == 0) {
        bail!(
            "session is gone: {} was deleted as it was opened",
            log_path.display()
        );
    }
    Ok(())
}

/// A folder for session logs and the files saved beside them, private to this user: they keep
/// pasted secrets and tool output. One that already exists is made private too.
pub(crate) fn create_private_dir(root: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(root)
        .with_context(|| format!("could not create {}", root.display()))?;
    make_private(root);
    Ok(())
}

/// Takes group and other access off an existing folder. A folder this user doesn't own is
/// left as it is; writing into it fails on its own.
fn make_private(dir: &Path) {
    if let Ok(meta) = fs::metadata(dir)
        && meta.permissions().mode() & 0o077 != 0
    {
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
}

/// Whether a session that is still running holds this log: each session locks its log for its
/// life, so a lock that can't be taken belongs to one. It asks with a shared lock: any number
/// of killis asking at once all get it, and only a session's exclusive lock refuses it.
pub fn is_locked(path: &Path) -> bool {
    File::open(path)
        .is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

/// Appends `line` to the log `file` through `out` (the file itself, outside tests) whole or
/// not at all: a write that fails partway, on a full disk, is cut off again, so the next
/// record doesn't land on the end of a torn line and get skipped with it at load. When the
/// cut fails too, `torn` is set and the next line written starts with a newline.
fn append_line(
    file: &File,
    out: &mut impl Write,
    line: &[u8],
    torn: &mut bool,
) -> std::io::Result<()> {
    let before = file.metadata()?.len();
    let fresh;
    let line = if *torn {
        fresh = [b"\n", line].concat();
        &fresh[..]
    } else {
        line
    };
    match out.write_all(line) {
        Ok(()) => {
            *torn = false;
            Ok(())
        }
        Err(err) => {
            if file.set_len(before).is_err() {
                *torn = true;
            }
            Err(err)
        }
    }
}

/// `entry` as one log line ending in a newline, with `ts` added to an object.
fn stamped(entry: &Value, ts: u64) -> String {
    let mut line = entry.to_string();
    if entry.as_object().is_some() {
        line.pop();
        if line.len() > 1 {
            line.push(',');
        }
        line.push_str(&format!("\"ts\":{ts}}}"));
    }
    line.push('\n');
    line
}

#[cfg(test)]
mod tests;
