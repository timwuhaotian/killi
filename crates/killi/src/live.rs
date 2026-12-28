mod card;
mod command;
mod note;
mod task;
mod wire;

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{Read, Seek};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

pub use card::{card, card_text};
pub use command::command;
pub use note::{ask_note, tell_note, tree_note};
pub use task::{
    MAX_TASK_TIMEOUT, TASK_TIMEOUT, TaskState, TaskView, event_line, task_owner, view_line,
};
pub use wire::{Incoming, Reply, Request, follow, listen, send};

use wire::status_of;

#[cfg(test)]
use command::{event_text, list_text, next_event, send_args, status_text};
#[cfg(test)]
use wire::Envelope;

pub const PID_VAR: &str = "KILLI_PID";

pub const MAX_TEXT: usize = 8 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub pid: u32,
    pub version: String,
    pub cwd: PathBuf,

    pub tree: PathBuf,
    pub branch: Option<String>,
    pub model: String,
    pub log: PathBuf,

    pub started: u64,
    pub working: bool,

    pub since: u64,

    pub prompt: String,

    pub socket: Option<PathBuf>,

    pub tasks: usize,

    pub task_since: u64,
}

impl Entry {
    pub fn has_worked(&self) -> bool {
        self.working || self.tasks > 0 || !self.prompt.is_empty() || self.task_since > 0
    }

    pub fn worked_since(&self, since: u64) -> bool {
        self.working
            || self.tasks > 0
            || (self.has_worked() && self.since.max(self.task_since) >= since)
    }
}

pub fn now() -> u64 {
    u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis(),
    )
    .unwrap_or(u64::MAX)
}

pub fn dir() -> PathBuf {
    crate::config::killi_home().join("live")
}

pub fn work_tree(cwd: &Path) -> PathBuf {
    cwd.ancestors()
        .find(|dir| dir.join(".git").exists())
        .unwrap_or(cwd)
        .to_path_buf()
}

pub fn socket_path(pid: u32) -> PathBuf {
    #[cfg(unix)]
    // SAFETY: getuid has no preconditions and can't fail.
    let uid = unsafe { libc::getuid() };
    #[cfg(windows)]
    let uid = std::env::var("USERDOMAIN")
        .unwrap_or_default()
        .chars()
        .chain(std::iter::once('-'))
        .chain(
            std::env::var("USERNAME")
                .unwrap_or_else(|_| std::process::id().to_string())
                .chars(),
        )
        .collect::<String>();
    std::env::temp_dir()
        .join(format!("killi-live-{uid}"))
        .join(format!("{pid}.sock"))
}

pub fn join(
    cwd: &Path,
    listen: bool,
) -> Option<(Registration, Option<mpsc::UnboundedReceiver<Incoming>>)> {
    let pid = std::process::id();
    let socket = socket_path(pid);
    let incoming = if listen {
        self::listen(&socket).ok()
    } else {
        None
    };
    let started = now();
    let entry = Entry {
        pid,
        version: env!("CARGO_PKG_VERSION").to_string(),
        cwd: cwd.to_path_buf(),
        tree: work_tree(cwd),
        started,
        since: started,
        socket: incoming.as_ref().map(|_| socket.clone()),
        ..Entry::default()
    };
    match Registration::open(entry) {
        Ok(registration) => Some((registration, incoming)),
        Err(_) => {
            let _ = fs::remove_file(&socket);
            None
        }
    }
}

pub struct Registration {
    file: File,
    path: PathBuf,
    #[cfg(windows)]
    lock: File,
    pub entry: Entry,
}

impl Registration {
    pub fn open(entry: Entry) -> Result<Self> {
        Self::open_in(&dir(), entry)
    }

    pub(crate) fn open_in(dir: &Path, entry: Entry) -> Result<Self> {
        #[cfg(unix)]
        {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)
                .with_context(|| format!("could not create {}", dir.display()))?;
        }
        #[cfg(windows)]
        fs::create_dir_all(dir).with_context(|| format!("could not create {}", dir.display()))?;
        let path = dir.join(format!("{}.json", entry.pid));
        let staging = path.with_extension("json.new");
        #[cfg(windows)]
        {
            let lock_path = path.with_extension("lock");
            let lock = OpenOptions::new()
                .create(true)
                .truncate(true)
                .read(true)
                .write(true)
                .open(lock_path)?;
            lock.lock()?;
            let file = OpenOptions::new()
                .create(true)
                .truncate(true)
                .read(true)
                .write(true)
                .open(&staging)?;
            let mut registration = Self {
                file,
                path,
                lock,
                entry,
            };
            registration.write()?;
            fs::rename(&staging, &registration.path)?;
            Ok(registration)
        }
        #[cfg(unix)]
        {
            let file = OpenOptions::new()
                .create(true)
                .truncate(true)
                .read(true)
                .write(true)
                .mode(0o600)
                .open(&staging)?;
            file.lock()?;
            let mut registration = Self { file, path, entry };
            registration.write()?;
            fs::rename(&staging, &registration.path)?;
            Ok(registration)
        }
    }

    pub fn update(&mut self, change: impl FnOnce(&mut Entry)) {
        let before = self.entry.clone();
        change(&mut self.entry);
        if self.entry != before {
            let _ = self.write();
        }
    }

    fn write(&mut self) -> std::io::Result<()> {
        let text = serde_json::to_vec(&self.entry)?;
        #[cfg(unix)]
        {
            self.file.write_all_at(&text, 0)?;
            self.file.set_len(text.len() as u64)
        }
        #[cfg(windows)]
        {
            use std::io::Write;
            self.file.seek(std::io::SeekFrom::Start(0))?;
            self.file.write_all(&text)?;
            self.file.set_len(text.len() as u64)?;
            self.file.sync_all()
        }
    }

    pub fn here(&self) -> Here {
        Here {
            pid: self.entry.pid,
            tree: self.entry.tree.clone(),
            dir: self
                .path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(dir),
        }
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        #[cfg(windows)]
        {
            let _ = self.lock.unlock();
            let _ = fs::remove_file(self.path.with_extension("lock"));
        }
        #[cfg(unix)]
        if let Some(socket) = &self.entry.socket {
            let _ = fs::remove_file(socket);
        }
    }
}

pub fn leave() {
    let pid = std::process::id();
    let _ = fs::remove_file(dir().join(format!("{pid}.json")));
    #[cfg(unix)]
    let _ = fs::remove_file(socket_path(pid));
}

pub struct Here {
    pub pid: u32,
    pub tree: PathBuf,
    dir: PathBuf,
}

impl Here {
    pub fn others(&self) -> Vec<Entry> {
        list_in(&self.dir)
            .into_iter()
            .filter(|e| e.pid != self.pid && e.tree == self.tree && e.has_worked())
            .collect()
    }
}

pub fn list() -> Vec<Entry> {
    list_in(&dir())
}

fn list_in(dir: &Path) -> Vec<Entry> {
    let Ok(read) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for path in read.flatten().map(|e| e.path()) {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let staging = name.ends_with(".json.new");
        if !staging && !name.ends_with(".json") {
            continue;
        }
        let Ok(mut file) = File::open(&path) else {
            continue;
        };
        #[cfg(windows)]
        let locked = match OpenOptions::new()
            .read(true)
            .write(true)
            .open(path.with_extension("lock"))
        {
            Ok(lock) => match lock.try_lock_shared() {
                Ok(()) => false,
                Err(TryLockError::WouldBlock) => true,
                Err(_) => continue,
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(_) => continue,
        };
        #[cfg(unix)]
        let locked = match file.try_lock_shared() {
            Ok(()) => false,
            Err(TryLockError::WouldBlock) => true,
            Err(_) => continue,
        };
        if !locked {
            let old = fs::metadata(&path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > Duration::from_secs(10));
            if !staging || old {
                if let Some(socket) = read_entry(&mut file).and_then(|e| e.socket) {
                    let _ = fs::remove_file(socket);
                }
                let _ = fs::remove_file(&path);
                #[cfg(windows)]
                let _ = fs::remove_file(path.with_extension("lock"));
            }
        }
        if locked && !staging {
            entries.extend(read_entry(&mut file));
        }
    }
    entries.sort_by_key(|e| (e.started, e.pid));
    entries
}

fn read_entry(file: &mut File) -> Option<Entry> {
    for _ in 0..2 {
        let mut text = String::new();
        if file.rewind().is_ok()
            && file.read_to_string(&mut text).is_ok()
            && let Ok(entry) = serde_json::from_str(&text)
        {
            return Some(entry);
        }
    }
    None
}

pub fn describe(entry: &Entry, now: u64) -> String {
    let state = if entry.working { "working" } else { "idle" };
    let took = span(now.saturating_sub(entry.since));
    let branch = entry
        .branch
        .as_ref()
        .map(|b| format!(" ({b})"))
        .unwrap_or_default();
    let prompt = if entry.prompt.is_empty() {
        String::new()
    } else {
        format!(" · “{}”", crate::llm::truncate(&entry.prompt, 80))
    };
    format!(
        "{} · {state} for {took} · {}{branch}{prompt}",
        entry.pid,
        tilde(&entry.cwd)
    )
}

pub fn sender(from: Option<u32>) -> String {
    let Some(pid) = from else {
        return "outside any killi session, through `killi tell` or `killi ask`".into();
    };
    match list().into_iter().find(|e| e.pid == pid) {
        Some(entry) => {
            let prompt = if entry.prompt.is_empty() {
                String::new()
            } else {
                format!(", on “{}”", crate::llm::truncate(&entry.prompt, 80))
            };
            format!("killi session {pid}, in {}{prompt}", tilde(&entry.cwd))
        }
        None => format!("killi session {pid}"),
    }
}

fn tilde(path: &Path) -> String {
    match path.strip_prefix(crate::config::home()) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

fn span(ms: u64) -> String {
    let secs = ms / 1000;
    match secs {
        0..60 => format!("{secs}s"),
        60..3_600 => format!("{}m", secs / 60),
        _ => format!("{}h{:02}m", secs / 3_600, secs % 3_600 / 60),
    }
}

#[cfg(test)]
mod tests;
