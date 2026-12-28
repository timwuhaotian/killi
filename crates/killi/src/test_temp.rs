use std::ffi::OsString;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(prefix: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let unique = NEXT.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("{prefix}-{pid}-{nanos}-{unique}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("test scratch folder");
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Deref for TempDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) struct Home {
    previous: Option<OsString>,
    #[cfg(windows)]
    previous_userprofile: Option<OsString>,
    _lock: MutexGuard<'static, ()>,
}

impl Home {
    pub(crate) fn set(path: &Path) -> Self {
        static LOCK: Mutex<()> = Mutex::new(());
        let lock = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let previous = std::env::var_os("HOME");
        #[cfg(windows)]
        let previous_userprofile = std::env::var_os("USERPROFILE");
        // SAFETY: the lock keeps every HOME override in this binary sequential.
        unsafe { std::env::set_var("HOME", path) };
        #[cfg(windows)]
        unsafe {
            std::env::set_var("USERPROFILE", path)
        };
        Self {
            previous,
            #[cfg(windows)]
            previous_userprofile,
            _lock: lock,
        }
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        // SAFETY: the lock is still held.
        unsafe {
            match &self.previous {
                Some(home) => std::env::set_var("HOME", home),
                None => std::env::remove_var("HOME"),
            }
            #[cfg(windows)]
            match &self.previous_userprofile {
                Some(userprofile) => std::env::set_var("USERPROFILE", userprofile),
                None => std::env::remove_var("USERPROFILE"),
            }
        }
    }
}

pub(crate) fn await_unlocked(path: &Path) {
    for _ in 0..100 {
        if !crate::session::is_locked(path) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    panic!("the lock on {} outlived its session", path.display());
}
