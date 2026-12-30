use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{Read, Seek, SeekFrom, Write};
#[cfg(unix)]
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
#[allow(unused_imports)]
pub use prune::{prune, prune_cancellable};
pub use replay::{COMPACTED_MARK, Replayed, replay, user_prompts};

use list::{list_all_in, scan_prompts};
use replay::text_prompts;

#[cfg(test)]
use choice::{read_choice, write_choice};
#[cfg(test)]
use prune::{deletable, prune_in, prune_in_cancellable};
#[cfg(test)]
use replay::{guess_end, strip_reminders};

pub struct Session {
    pub id: String,
    pub log_path: PathBuf,

    pub dir: PathBuf,
    file: File,
    #[cfg(windows)]
    _lock: Option<File>,

    torn: bool,
}

pub(crate) fn project_dir(cwd: &Path) -> PathBuf {
    let name = cwd.to_string_lossy();
    #[cfg(windows)]
    let name = name.replace(['/', '\\'], "-").replace(':', "-");
    #[cfg(not(windows))]
    let name = name.replace('/', "-");
    killi_home().join("sessions").join(name)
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

    pub fn child(&self, n: usize) -> Result<(Self, usize)> {
        Self::numbered(&self.dir, "agent", n)
    }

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

    pub fn task(dir: &Path, n: usize) -> Result<Self> {
        Self::numbered(dir, "task", n).map(|(session, _)| session)
    }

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
        let mut options = OpenOptions::new();
        options.create_new(true).append(true);
        #[cfg(unix)]
        options.mode(0o600);
        let file = options
            .open(&log_path)
            .with_context(|| format!("could not create {}", log_path.display()))?;
        Self::holding(log_path, file)
    }

    pub fn open(log_path: &Path) -> Result<Self> {
        let mut file = OpenOptions::new()
            .append(true)
            .read(true)
            .open(log_path)
            .with_context(|| format!("could not open {}", log_path.display()))?;
        let lock = lock(&file, log_path)?;
        if file.metadata()?.len() > 0 {
            file.seek(SeekFrom::End(-1))?;
            let mut last = [0u8];
            file.read_exact(&mut last)?;
            if last[0] != b'\n' {
                file.write_all(b"\n")
                    .with_context(|| format!("could not write {}", log_path.display()))?;
            }
        }
        Ok(Self::from_parts(log_path.to_path_buf(), file, lock))
    }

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

    fn holding(log_path: PathBuf, file: File) -> Result<Self> {
        let lock = lock(&file, &log_path)?;
        Ok(Self::from_parts(log_path, file, lock))
    }

    fn from_parts(log_path: PathBuf, file: File, _lock: Option<File>) -> Self {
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
            #[cfg(windows)]
            _lock,
            torn: false,
        }
    }

    pub fn try_clone(&self) -> Result<Self> {
        let file = self
            .file
            .try_clone()
            .with_context(|| format!("could not reopen {}", self.log_path.display()))?;
        #[cfg(windows)]
        let lock = self._lock.as_ref().map(File::try_clone).transpose()?;
        #[cfg(unix)]
        let lock = None;
        Ok(Self::from_parts(self.log_path.clone(), file, lock))
    }

    pub fn discard(&self) {
        let _ = fs::remove_file(&self.log_path);
        let _ = fs::remove_dir(&self.dir);
    }

    pub fn record(&mut self, entry: &Value) -> Result<()> {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let line = stamped(entry, u64::try_from(ts).unwrap_or(u64::MAX));
        append_line(
            &self.file,
            &mut &self.file,
            &self.log_path,
            line.as_bytes(),
            &mut self.torn,
        )
        .with_context(|| format!("could not write {}", self.log_path.display()))
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct ToolEnd {
    pub is_error: bool,
    pub brief: String,
}

#[derive(Debug, Default, PartialEq)]
pub struct Pruned {
    pub sessions: usize,
    pub bytes: u64,
}

#[allow(dead_code)]
pub fn load(path: &Path) -> Result<Loaded> {
    Ok(load_reported(path)?.loaded)
}

fn is_child_log(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .and_then(|name| name.strip_prefix("agent-"))
        .and_then(|rest| rest.strip_suffix(".jsonl"))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn name_taken(err: &anyhow::Error) -> bool {
    err.root_cause()
        .downcast_ref::<std::io::Error>()
        .is_some_and(|e| e.kind() == std::io::ErrorKind::AlreadyExists)
}

const LOCK_WAIT: Duration = Duration::from_millis(500);

fn lock(file: &File, log_path: &Path) -> Result<Option<File>> {
    let start = Instant::now();
    loop {
        match try_lock(file, log_path) {
            Ok(lock) => {
                ensure_log_exists(file, log_path)?;
                return Ok(lock);
            }
            Err(err)
                if err.kind() == std::io::ErrorKind::WouldBlock && start.elapsed() < LOCK_WAIT =>
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => bail!(
                "session is in use: {} is held by a session that is still running; continue it there, or start /new",
                log_path.display()
            ),
            Err(err) => {
                return Err(err).with_context(|| format!("could not lock {}", log_path.display()));
            }
        }
    }
}

fn try_lock(_file: &File, log_path: &Path) -> std::io::Result<Option<File>> {
    #[cfg(unix)]
    {
        let _ = log_path;
        _file.try_lock()?;
        Ok(None)
    }
    #[cfg(windows)]
    {
        let opened = OpenOptions::new()
            .append(true)
            .read(true)
            .create(true)
            .open(log_path.with_extension("lock"))?;
        opened.try_lock()?;
        Ok(Some(opened))
    }
}

#[cfg(unix)]
fn ensure_log_exists(file: &File, log_path: &Path) -> Result<()> {
    if file.metadata().is_ok_and(|meta| meta.nlink() == 0) {
        bail!(
            "session is gone: {} was deleted as it was opened",
            log_path.display()
        );
    }
    Ok(())
}

#[cfg(windows)]
fn ensure_log_exists(file: &File, log_path: &Path) -> Result<()> {
    if !same_windows_file(file, log_path)? {
        bail!(
            "session is gone: {} was deleted as it was opened",
            log_path.display()
        );
    }
    Ok(())
}

pub(crate) fn create_private_dir(root: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    builder.mode(0o700);
    builder
        .create(root)
        .with_context(|| format!("could not create {}", root.display()))?;
    make_private(root);
    Ok(())
}

#[cfg(unix)]
fn make_private(dir: &Path) {
    if let Ok(meta) = fs::metadata(dir)
        && meta.permissions().mode() & 0o077 != 0
    {
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
}

#[cfg(windows)]
fn make_private(_: &Path) {}

#[cfg(windows)]
fn same_windows_file(file: &File, path: &Path) -> std::io::Result<bool> {
    use std::os::windows::io::AsRawHandle;

    #[repr(C)]
    struct FileInfo {
        attributes: u32,
        creation: [u32; 2],
        access: [u32; 2],
        write: [u32; 2],
        volume: u32,
        size_high: u32,
        size_low: u32,
        links: u32,
        index_high: u32,
        index_low: u32,
    }

    unsafe extern "C" {
        fn GetFileInformationByHandle(handle: *mut std::ffi::c_void, info: *mut FileInfo) -> i32;
    }

    fn identity(handle: *mut std::ffi::c_void) -> std::io::Result<(u32, u32, u32)> {
        let mut info = FileInfo {
            attributes: 0,
            creation: [0; 2],
            access: [0; 2],
            write: [0; 2],
            volume: 0,
            size_high: 0,
            size_low: 0,
            links: 0,
            index_high: 0,
            index_low: 0,
        };
        if unsafe { GetFileInformationByHandle(handle, &mut info) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok((info.volume, info.index_high, info.index_low))
    }

    let original = identity(file.as_raw_handle())?;
    match File::open(path) {
        Ok(current) => Ok(identity(current.as_raw_handle())? == original),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

pub fn is_locked(path: &Path) -> bool {
    #[cfg(windows)]
    {
        let Ok(file) = OpenOptions::new()
            .append(true)
            .read(true)
            .open(path.with_extension("lock"))
        else {
            return false;
        };
        matches!(file.try_lock(), Err(TryLockError::WouldBlock))
    }
    #[cfg(unix)]
    File::open(path)
        .is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

fn append_line(
    file: &File,
    out: &mut impl Write,
    log_path: &Path,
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
            if rollback(file, log_path, before).is_err() {
                *torn = true;
            }
            Err(err)
        }
    }
}

fn rollback(_file: &File, _log_path: &Path, len: u64) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        OpenOptions::new().write(true).open(_log_path)?.set_len(len)
    }
    #[cfg(not(windows))]
    {
        _file.set_len(len)
    }
}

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
