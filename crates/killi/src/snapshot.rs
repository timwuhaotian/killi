mod deadline;
mod gc;
mod keep;

pub use gc::prune_store;

use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs;
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::config::killi_home;

const MAX_FILES: usize = 50_000;

const BIG_FILE: u64 = 50 * 1024 * 1024;

const LOCK_TRIES: u32 = 30;

const GIT_DEADLINE: Duration = Duration::from_secs(60);

pub struct Snapshots {
    git_dir: PathBuf,
    work_tree: PathBuf,

    pub disabled: Option<String>,

    pub skipped: Option<String>,

    trees: Vec<Option<(Taken, u64)>>,

    deadline: Duration,
}

#[derive(Clone)]
pub struct Taken {
    tree: String,
    big: Vec<Vec<u8>>,
    ignores: Vec<(Vec<u8>, String)>,
}

pub struct TakeWork {
    git_dir: PathBuf,
    work_tree: PathBuf,
    index_file: PathBuf,
    lock_name: String,
    deadline: Duration,
    cancel: Cancel,
}

impl TakeWork {
    pub fn run(&self) -> Result<Taken> {
        write_tree(self).or_else(|e| {
            if deadline::stopped(&e) {
                Err(e)
            } else {
                write_tree(self)
            }
        })
    }

    pub fn canceler(&self) -> Cancel {
        self.cancel.clone()
    }
}

#[derive(Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

pub struct UndoWork {
    work: TakeWork,
    snapshot: Taken,
}

impl UndoWork {
    pub fn run(&self) -> Result<Vec<String>> {
        let work = &self.work;
        let now = write_tree(work)?.tree;
        let kept = keep::kept(work, &self.snapshot, &now)?;
        let now = if kept.is_empty() {
            now
        } else {
            unstage(work, &kept)?;
            git(work, &["write-tree"])?.trim().to_string()
        };
        let changes: Vec<String> = git(
            work,
            &[
                "diff",
                "--name-status",
                "--no-renames",
                &self.snapshot.tree,
                &now,
            ],
        )?
        .lines()
        .map(String::from)
        .collect();
        git(work, &["read-tree", "--reset", "-u", &self.snapshot.tree])?;
        let kept: HashSet<&[u8]> = kept.iter().map(Vec::as_slice).collect();
        let untracked = git_bytes(
            work,
            &["ls-files", "--others", "--exclude-standard", "-z"],
            None,
        )?;
        for path in paths(&untracked) {
            if !kept.contains(path) && !is_big(&work.work_tree, path) {
                let _ = fs::remove_file(work.work_tree.join(os_path(path)));
            }
        }
        Ok(changes)
    }

    pub fn canceler(&self) -> Cancel {
        self.work.canceler()
    }
}

fn base(git_dir: &Path, work_tree: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .arg("--git-dir")
        .arg(git_dir)
        .arg("--work-tree")
        .arg(work_tree)
        .args(["-c", "gc.auto=0", "-c", "core.autocrlf=false"])
        .current_dir(work_tree);
    command
}

fn git_bytes<S: AsRef<OsStr>>(
    work: &TakeWork,
    args: &[S],
    input: Option<&[u8]>,
) -> Result<Vec<u8>> {
    let shown = || {
        args.iter()
            .map(|arg| arg.as_ref().to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut tries = 0;
    loop {
        if work.cancel.is_set() {
            return Err(anyhow::Error::new(deadline::Canceled))
                .with_context(|| format!("git {}", shown()));
        }
        let mut command = base(&work.git_dir, &work.work_tree);
        command.env("GIT_INDEX_FILE", &work.index_file).args(args);
        let output = deadline::output(
            &mut command,
            input.map(<[u8]>::to_vec),
            work.deadline,
            &work.cancel.0,
        );
        if output.as_ref().is_err_and(deadline::stopped) {
            let _ = fs::remove_file(work.git_dir.join(&work.lock_name));
        }
        let output = output.with_context(|| format!("git {}", shown()))?;
        if output.status.success() {
            return Ok(output.stdout);
        }
        let error = String::from_utf8_lossy(&output.stderr);
        tries += 1;
        if !error.contains(&work.lock_name) || tries >= LOCK_TRIES {
            bail!("git {} failed: {}", shown(), error.trim());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn git(work: &TakeWork, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8_lossy(&git_bytes(work, args, None)?).into_owned())
}

pub(crate) fn os_path(path: &[u8]) -> PathBuf {
    #[cfg(unix)]
    {
        PathBuf::from(OsStr::from_bytes(path))
    }
    #[cfg(windows)]
    {
        PathBuf::from(String::from_utf8_lossy(path).into_owned())
    }
}

fn paths(listed: &[u8]) -> impl Iterator<Item = &[u8]> {
    listed.split(|b| *b == 0).filter(|path| !path.is_empty())
}

fn nul_joined(paths: &[Vec<u8>]) -> Vec<u8> {
    paths
        .iter()
        .flat_map(|path| path.iter().chain([&0]))
        .copied()
        .collect()
}

fn unstage(work: &TakeWork, paths: &[Vec<u8>]) -> Result<()> {
    git_bytes(
        work,
        &["update-index", "-z", "--force-remove", "--stdin"],
        Some(&nul_joined(paths)),
    )?;
    Ok(())
}

fn write_tree(work: &TakeWork) -> Result<Taken> {
    if !work.git_dir.exists() {
        create_private_dir(&work.git_dir)?;
        let output = deadline::output(
            Command::new("git")
                .args(["init", "--bare", "-q"])
                .arg(&work.git_dir),
            None,
            work.deadline,
            &work.cancel.0,
        )
        .context("git init")?;
        if !output.status.success() {
            bail!("git init failed for {}", work.git_dir.display());
        }
    }
    tighten_private_dir(&work.git_dir);
    gc::mark(&work.git_dir, &work.work_tree);
    let changed = changed_files(work)?;
    let big: Vec<Vec<u8>> = changed
        .iter()
        .filter(|path| is_big(&work.work_tree, path))
        .cloned()
        .collect();
    let mut add: Vec<OsString> = ["add", "-A", "--", "."].map(OsString::from).into();

    let nested = changed.iter().filter(|path| path.ends_with(b"/"));
    for path in big.iter().chain(nested) {
        let mut exclude = OsString::from(":(exclude,literal)");
        exclude.push(os_path(path).into_os_string());
        add.push(exclude);
    }
    git_bytes(work, &add, None)?;
    if !big.is_empty() {
        unstage(work, &big)?;
    }
    let ignores = keep::self_ignored(work)?;
    Ok(Taken {
        tree: git(work, &["write-tree"])?.trim().to_string(),
        big,
        ignores,
    })
}

fn changed_files(work: &TakeWork) -> Result<Vec<Vec<u8>>> {
    let listed = git_bytes(
        work,
        &[
            "ls-files",
            "-z",
            "--others",
            "--modified",
            "--exclude-standard",
        ],
        None,
    )?;
    Ok(paths(&listed).map(<[u8]>::to_vec).collect())
}

fn is_big(work_tree: &Path, path: &[u8]) -> bool {
    fs::symlink_metadata(work_tree.join(os_path(path)))
        .is_ok_and(|meta| meta.is_file() && meta.len() > BIG_FILE)
}

impl Snapshots {
    pub fn new(cwd: &Path) -> Self {
        let work_tree = crate::live::work_tree(cwd);
        let name = work_tree.to_string_lossy();
        #[cfg(windows)]
        let name = name.replace(['/', '\\'], "-").replace(':', "-");
        #[cfg(not(windows))]
        let name = name.replace('/', "-");
        let git_dir = killi_home().join("snapshots").join(format!("{name}.git"));
        let disabled = if work_tree == crate::config::home() || work_tree == Path::new("/") {
            Some("undo is off in your home folder and at the root".to_string())
        } else if too_many_files(&work_tree) {
            Some(format!(
                "undo is off: this folder has more than {MAX_FILES} files"
            ))
        } else if Command::new("git").arg("--version").output().is_err() {
            Some("undo needs git".to_string())
        } else {
            None
        };
        gc::sweep_indexes(&git_dir);
        Self {
            git_dir,
            work_tree,
            disabled,
            skipped: None,
            trees: Vec::new(),
            deadline: GIT_DEADLINE,
        }
    }

    #[cfg(test)]
    pub(crate) fn in_dir(root: &Path, git_dir: &Path) -> Self {
        let mut snapshots = Self::new(root);
        snapshots.git_dir = git_dir.to_path_buf();
        snapshots
    }

    fn index_file(&self) -> PathBuf {
        self.git_dir.join(format!("index-{}", std::process::id()))
    }

    fn lock_name(&self) -> String {
        format!("index-{}.lock", std::process::id())
    }

    #[cfg(test)]
    fn git(&self, args: &[&str]) -> Result<String> {
        git(&self.work(), args)
    }

    fn work(&self) -> TakeWork {
        TakeWork {
            git_dir: self.git_dir.clone(),
            work_tree: self.work_tree.clone(),
            index_file: self.index_file(),
            lock_name: self.lock_name(),
            deadline: self.deadline,
            cancel: Cancel::default(),
        }
    }

    pub fn start_take(&mut self) -> Option<TakeWork> {
        self.skipped = None;
        if self.disabled.is_some() {
            return None;
        }
        Some(self.work())
    }

    pub fn commit_take(&mut self, tree: Result<Taken>) {
        match tree {
            Ok(tree) => self.trees.push(Some((tree, crate::live::now()))),
            Err(e) => {
                self.trees.push(None);
                self.skipped = Some(format!("undo snapshot skipped for this turn: {e:#}"));
            }
        }
    }

    #[allow(dead_code)]
    pub async fn take_async(&mut self) {
        let Some(work) = self.start_take() else {
            return;
        };
        let tree = tokio::task::spawn_blocking(move || work.run())
            .await
            .map_err(|e| anyhow::anyhow!("the snapshot task ended: {e}"));
        let tree = tree.and_then(|tree| tree);
        self.commit_take(tree);
    }

    #[allow(dead_code)]
    pub fn take(&mut self) {
        if let Some(work) = self.start_take() {
            self.commit_take(work.run());
        }
    }

    pub fn work_tree(&self) -> &Path {
        &self.work_tree
    }

    pub fn taken(&self) -> usize {
        self.trees.len()
    }

    pub fn forget_after(&mut self, count: usize) {
        self.trees.truncate(count);
    }

    pub fn last_taken(&self) -> Option<u64> {
        self.trees.iter().rev().flatten().map(|(_, at)| *at).next()
    }

    #[allow(dead_code)]
    pub fn undo(&mut self) -> Result<Vec<String>> {
        let work = self.start_undo()?;
        self.commit_undo(work.run())
    }

    pub fn start_undo(&mut self) -> Result<UndoWork> {
        if let Some(why) = &self.disabled {
            bail!("{why}");
        }
        let snapshot = match self.trees.last() {
            None => bail!("there is nothing to undo yet"),
            Some(Some((taken, _))) => taken.clone(),
            Some(None) => {
                let missing = self.trees.iter().rev().take_while(|t| t.is_none()).count();
                self.trees.truncate(self.trees.len() - missing);
                if self.trees.is_empty() {
                    bail!("the last turn has no undo snapshot, and no turn before it has one");
                }
                if missing == 1 {
                    bail!(
                        "the last turn has no undo snapshot; /undo again goes back to the turn before it, which undoes both"
                    );
                }
                bail!(
                    "the last {missing} turns have no undo snapshot; /undo again goes back to the turn before them, which undoes those too"
                );
            }
        };
        Ok(UndoWork {
            work: self.work(),
            snapshot,
        })
    }

    pub fn commit_undo(&mut self, undone: Result<Vec<String>>) -> Result<Vec<String>> {
        let changes = undone?;
        self.trees.pop();
        Ok(changes)
    }
}

impl Drop for Snapshots {
    fn drop(&mut self) {
        gc::on_drop(&self.git_dir, &self.index_file());
    }
}

fn create_private_dir(root: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    builder.mode(0o700);
    builder
        .create(root)
        .with_context(|| format!("could not create {}", root.display()))
}

#[cfg(unix)]
fn tighten_private_dir(dir: &Path) {
    let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
}

#[cfg(windows)]
fn tighten_private_dir(_: &Path) {}

fn too_many_files(root: &Path) -> bool {
    ignore::WalkBuilder::new(root)
        .hidden(false)
        .filter_entry(|e| e.file_name() != ".git")
        .build()
        .take(MAX_FILES + 1)
        .count()
        > MAX_FILES
}

#[cfg(test)]
mod tests;
