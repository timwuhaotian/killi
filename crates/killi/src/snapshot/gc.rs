use std::ffi::OsStr;
use std::fs;
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
#[cfg(windows)]
use std::os::windows::ffi::{OsStrExt, OsStringExt};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, SystemTime};

use crate::config::killi_home;

const MARKER: &str = "killi-worktree";

const STAMP: &str = "killi-gc";

const GC_EVERY: Duration = Duration::from_secs(24 * 3600);

const UNMARKED_IDLE: Duration = Duration::from_secs(30 * 24 * 3600);

#[cfg(unix)]
const SEARCH_LIMIT: usize = 10_000;

pub(super) fn mark(git_dir: &Path, work_tree: &Path) {
    let marker = git_dir.join(MARKER);
    if !marker.exists() {
        let _ = fs::write(marker, {
            #[cfg(unix)]
            {
                work_tree.as_os_str().as_bytes().to_vec()
            }
            #[cfg(windows)]
            {
                work_tree
                    .as_os_str()
                    .encode_wide()
                    .flat_map(u16::to_le_bytes)
                    .collect::<Vec<_>>()
            }
        });
    }
    let stamp = git_dir.join(STAMP);
    if !stamp.exists() {
        let _ = fs::write(stamp, "");
    }
}

fn index_pid(name: &OsStr) -> Option<u32> {
    let name = name.to_str()?.strip_prefix("index-")?;
    let pid = name.strip_suffix(".lock").unwrap_or(name);
    pid.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| pid.parse().ok())
        .flatten()
        .filter(|pid| *pid > 0)
}

#[cfg(unix)]
fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 only checks that the process exists; nothing is sent.
    let found = unsafe { libc::kill(pid as libc::pid_t, 0) } == 0;
    found || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

#[cfg(windows)]
fn alive(pid: u32) -> bool {
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const STILL_ACTIVE: u32 = 259;

    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
        fn GetExitCodeProcess(process: *mut std::ffi::c_void, code: *mut u32) -> i32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }

    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return std::io::Error::last_os_error().raw_os_error() == Some(5);
    }
    let mut code = 0;
    let ok = unsafe { GetExitCodeProcess(process, &mut code) };
    unsafe { CloseHandle(process) };
    ok == 0 || code == STILL_ACTIVE
}

fn indexes(git_dir: &Path) -> Vec<(PathBuf, u32)> {
    fs::read_dir(git_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Some((entry.path(), index_pid(&entry.file_name())?)))
        .collect()
}

pub(super) fn sweep_indexes(git_dir: &Path) {
    for (path, pid) in indexes(git_dir) {
        if !alive(pid) {
            let _ = fs::remove_file(path);
        }
    }
}

fn in_use(git_dir: &Path) -> bool {
    indexes(git_dir).into_iter().any(|(_, pid)| alive(pid))
}

fn due(git_dir: &Path) -> bool {
    fs::metadata(git_dir.join(STAMP))
        .and_then(|m| m.modified())
        .map_or(true, |at| older_than(at, GC_EVERY))
}

fn older_than(at: SystemTime, age: Duration) -> bool {
    SystemTime::now()
        .duration_since(at)
        .is_ok_and(|elapsed| elapsed > age)
}

pub(super) fn on_drop(git_dir: &Path, index_file: &Path) -> Option<u32> {
    let _ = fs::remove_file(index_file);
    if !(git_dir.join("objects").is_dir() && due(git_dir) && !in_use(git_dir)) {
        return None;
    }
    let mut child = start(git_dir).ok()?;
    let pid = child.id();
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Some(pid)
}

#[derive(Debug, Default)]
pub(super) struct Swept {
    pub dropped: Vec<PathBuf>,
    pub bytes: u64,
    pub collect: Vec<PathBuf>,
}

pub fn prune_store() -> u64 {
    let swept = sweep_store(&killi_home().join("snapshots"));
    collect_in_background(swept.collect);
    swept.bytes
}

pub(super) fn sweep_store(root: &Path) -> Swept {
    let mut swept = Swept::default();
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        let repo = entry.path();
        let is_repo = repo.extension() == Some(OsStr::new("git"))
            && entry.file_type().is_ok_and(|t| t.is_dir())
            && repo.join("objects").is_dir();
        if !is_repo {
            continue;
        }
        sweep_indexes(&repo);
        if in_use(&repo) {
            continue;
        }
        if tree_gone(&repo) {
            let size = dir_size(&repo);
            if fs::remove_dir_all(&repo).is_ok() {
                swept.bytes += size;
                swept.dropped.push(repo);
            }
        } else if due(&repo) {
            swept.collect.push(repo);
        }
    }
    swept
}

fn tree_gone(repo: &Path) -> bool {
    if let Ok(bytes) = fs::read(repo.join(MARKER))
        && !bytes.is_empty()
    {
        #[cfg(unix)]
        let tree = Path::new(OsStr::from_bytes(&bytes));
        #[cfg(windows)]
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        #[cfg(windows)]
        let tree = PathBuf::from(std::ffi::OsString::from_wide(&units));
        return tree.is_absolute()
            && fs::metadata(tree).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    }
    let Some(name) = repo.file_stem().and_then(OsStr::to_str) else {
        return false;
    };
    let idle = fs::metadata(repo)
        .and_then(|m| m.modified())
        .is_ok_and(|at| older_than(at, UNMARKED_IDLE));
    idle && name.starts_with('-') && !named_tree_exists(name)
}

#[cfg(unix)]
pub(super) fn named_tree_exists(name: &str) -> bool {
    let parts: Vec<&str> = name[1..].split('-').collect();
    let mut budget = SEARCH_LIMIT;
    exists_from(Path::new("/"), &parts, &mut budget)
}

#[cfg(windows)]
pub(super) fn named_tree_exists(_: &str) -> bool {
    true
}

#[cfg(unix)]
fn exists_from(dir: &Path, parts: &[&str], budget: &mut usize) -> bool {
    for end in 1..=parts.len() {
        if *budget == 0 {
            return true;
        }
        *budget -= 1;
        let segment = parts[..end].join("-");
        if segment.is_empty() {
            continue;
        }
        let next = dir.join(&segment);
        if next.is_dir() && (end == parts.len() || exists_from(&next, &parts[end..], budget)) {
            return true;
        }
    }
    false
}

fn collect_in_background(repos: Vec<PathBuf>) {
    if repos.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for repo in repos {
            let _ = collect(&repo);
        }
    });
}

pub(super) fn collect(repo: &Path) -> anyhow::Result<()> {
    let status = start(repo)?.wait()?;
    if !status.success() {
        anyhow::bail!("git gc failed for {}: {status}", repo.display());
    }
    Ok(())
}

fn start(repo: &Path) -> std::io::Result<Child> {
    #[cfg(unix)]
    let mut command = {
        let mut command = Command::new("git");
        command.process_group(0);
        command
    };
    #[cfg(windows)]
    let mut command = {
        let mut command = Command::new("git");
        command.creation_flags(0x0800_0000);
        command
    };
    let child = command
        .arg("--git-dir")
        .arg(repo)
        .args(["-c", "gc.auto=0", "gc", "--quiet", "--prune=7.days.ago"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let stamp = fs::File::create(repo.join(STAMP));
    let _ =
        stamp.and_then(|file| file.set_times(fs::FileTimes::new().set_modified(SystemTime::now())));
    Ok(child)
}

fn dir_size(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(t) if t.is_dir() => dir_size(&entry.path()),
            _ => entry.metadata().map(|m| m.len()).unwrap_or(0),
        })
        .sum()
}
