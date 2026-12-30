use super::*;

#[allow(dead_code)]
pub fn prune(keep: usize, current: &Path) -> Result<Pruned> {
    let pruned = prune_in(&killi_home().join("sessions"), keep, current);
    crate::snapshot::prune_store();
    pruned
}

pub fn prune_cancellable(
    keep: usize,
    current: &Path,
    cancelled: impl Fn() -> bool,
) -> Result<Pruned> {
    let pruned = prune_in_cancellable(&killi_home().join("sessions"), keep, current, &cancelled)?;
    if !cancelled() {
        crate::snapshot::prune_store();
    }
    Ok(pruned)
}

pub(super) fn prune_in(root: &Path, keep: usize, current: &Path) -> Result<Pruned> {
    prune_in_cancellable(root, keep, current, &|| false)
}

pub(super) fn prune_in_cancellable(
    root: &Path,
    keep: usize,
    current: &Path,
    cancelled: &dyn Fn() -> bool,
) -> Result<Pruned> {
    if cancelled() {
        return Ok(Pruned::default());
    }
    let mut pruned = Pruned::default();
    let live = live_logs();
    let old: Vec<PathBuf> = list_all_in(root)
        .into_iter()
        .map(|(path, _)| path)
        .filter(|path| deletable(path, current, &live))
        .skip(keep)
        .collect();
    for log in old {
        if cancelled() {
            break;
        }
        let Some(bytes) = remove_unlocked(&log, current, &live_logs())? else {
            continue;
        };
        pruned.bytes += bytes;
        pruned.sessions += 1;
        if let Some(project) = log.parent()
            && fs::read_dir(project).is_ok_and(|mut entries| entries.next().is_none())
        {
            let _ = fs::remove_dir(project);
        }
    }
    Ok(pruned)
}

pub(super) fn deletable(path: &Path, current: &Path, live: &HashSet<PathBuf>) -> bool {
    path != current && !live.contains(path) && !is_locked(path)
}

pub(super) fn remove_unlocked(
    log: &Path,
    current: &Path,
    live: &HashSet<PathBuf>,
) -> Result<Option<u64>> {
    if log == current || live.contains(log) {
        return Ok(None);
    }
    #[cfg(windows)]
    let held = OpenOptions::new()
        .append(true)
        .read(true)
        .create(true)
        .open(log.with_extension("lock"));
    #[cfg(unix)]
    let held = File::open(log);
    let Ok(held) = held else {
        return Ok(None);
    };
    if held.try_lock().is_err() {
        return Ok(None);
    }
    let mut bytes = 0;
    let dir = log.with_extension("");
    if dir.is_dir() {
        bytes += dir_size(&dir);
        fs::remove_dir_all(&dir).with_context(|| format!("could not remove {}", dir.display()))?;
    }
    bytes += fs::metadata(log).map(|m| m.len()).unwrap_or(0);
    fs::remove_file(log).with_context(|| format!("could not remove {}", log.display()))?;
    #[cfg(windows)]
    let _ = fs::remove_file(log.with_extension("lock"));
    drop(held);
    Ok(Some(bytes))
}

fn live_logs() -> HashSet<PathBuf> {
    crate::live::list()
        .into_iter()
        .map(|entry| entry.log)
        .collect()
}

fn dir_size(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                dir_size(&path)
            } else {
                fs::metadata(&path).map(|m| m.len()).unwrap_or(0)
            }
        })
        .sum()
}
