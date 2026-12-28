use std::fs;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
#[cfg(windows)]
use std::os::windows::fs::{MetadataExt as _, OpenOptionsExt};
use std::path::Path;
#[cfg(windows)]
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result};

pub fn write(path: &Path, bytes: &[u8], mode: Option<u32>) -> Result<()> {
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        builder.mode(0o700);
        builder.create(dir)?;
    }

    let dest = if path.is_symlink() {
        fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    } else {
        path.to_path_buf()
    };
    #[cfg(unix)]
    let mode = match mode {
        Some(mode) => mode,
        None => fs::metadata(&dest).map_or(0o600, |meta| meta.permissions().mode() & 0o7777),
    };
    #[cfg(windows)]
    let readonly = {
        let _ = mode;
        fs::metadata(&dest).is_ok_and(|meta| meta.permissions().readonly())
    };
    #[cfg(unix)]
    let name = dest.file_name().map_or_else(
        || "file".to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    #[cfg(unix)]
    let temporary = dest.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let written = (|| -> Result<()> {
        #[cfg(unix)]
        let mut options = fs::OpenOptions::new();
        #[cfg(unix)]
        options.write(true).truncate(true).create(true).mode(mode);
        #[cfg(unix)]
        let mut file = options.open(&temporary)?;
        #[cfg(windows)]
        let (temporary, mut file) = create_temporary(&dest)?;

        let result = (|| -> Result<()> {
            #[cfg(unix)]
            file.set_permissions(fs::Permissions::from_mode(mode))?;
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            #[cfg(windows)]
            if readonly && dest.exists() {
                set_readonly(&dest, false)?;
            }
            #[cfg(windows)]
            let replaced = replace(&temporary, &dest);
            #[cfg(windows)]
            if replaced.is_err() && readonly && dest.exists() {
                let _ = set_readonly(&dest, true);
            }
            #[cfg(windows)]
            replaced?;
            #[cfg(windows)]
            if readonly {
                set_readonly(&dest, true)?;
            }
            #[cfg(not(windows))]
            fs::rename(&temporary, &dest)?;
            Ok(())
        })();
        if result.is_err() {
            #[cfg(windows)]
            if let Ok(meta) = fs::metadata(&temporary)
                && meta.permissions().readonly()
            {
                let _ = set_readonly(&temporary, false);
            }
            let _ = fs::remove_file(&temporary);
        }
        result
    })();
    written.with_context(|| format!("could not write {}", path.display()))
}

#[cfg(windows)]
fn create_temporary(dest: &Path) -> std::io::Result<(std::path::PathBuf, fs::File)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);

    let name = dest.file_name().map_or_else(
        || "file".to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    loop {
        let temporary = dest.with_file_name(format!(
            ".{name}.{}.{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(0x0020_0000)
            .open(&temporary)
        {
            Ok(file) => return Ok((temporary, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

#[cfg(windows)]
pub(crate) fn set_readonly(path: &Path, readonly: bool) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;

    unsafe extern "C" {
        fn SetFileAttributesW(path: *const u16, attributes: u32) -> i32;
    }

    let attributes = fs::metadata(path)?.file_attributes();
    let attributes = if readonly {
        attributes | 0x0000_0001
    } else {
        attributes & !0x0000_0001
    };
    let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    if unsafe { SetFileAttributesW(path.as_ptr(), attributes) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn replace(temporary: &Path, dest: &Path) -> std::io::Result<()> {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;

    unsafe extern "C" {
        fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
        fn ReplaceFileW(
            replaced: *const u16,
            replacement: *const u16,
            backup: *const u16,
            flags: u32,
            exclude: *mut c_void,
            reserved: *mut c_void,
        ) -> i32;
    }

    static NEXT: AtomicU64 = AtomicU64::new(0);

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    let backup = loop {
        let backup = temporary.with_extension(format!(
            "{}.{}.bak",
            temporary.extension().unwrap_or_default().to_string_lossy(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&backup)
        {
            Ok(file) => {
                drop(file);
                fs::remove_file(&backup)?;
                break backup;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };

    let replaced = wide(dest);
    let replacement = wide(temporary);
    let backup_wide = wide(&backup);
    if unsafe {
        ReplaceFileW(
            replaced.as_ptr(),
            replacement.as_ptr(),
            backup_wide.as_ptr(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } != 0
    {
        if backup.exists() {
            if let Ok(meta) = fs::metadata(&backup)
                && meta.permissions().readonly()
            {
                set_readonly(&backup, false).map_err(|error| {
                    std::io::Error::new(
                        error.kind(),
                        format!(
                            "could not clear read-only attribute from {}: {error}",
                            backup.display()
                        ),
                    )
                })?;
            }
            fs::remove_file(&backup).map_err(|error| {
                std::io::Error::new(
                    error.kind(),
                    format!("could not remove backup {}: {error}", backup.display()),
                )
            })?;
        }
        return Ok(());
    }

    let error = std::io::Error::last_os_error();
    if backup.exists() {
        let existing = wide(&backup);
        let restored = wide(dest);
        if unsafe { MoveFileExW(existing.as_ptr(), restored.as_ptr(), 0x0000_0001) } == 0 {
            return Err(std::io::Error::new(
                error.kind(),
                format!(
                    "{error}; could not restore {} as {}: {}",
                    backup.display(),
                    dest.display(),
                    std::io::Error::last_os_error()
                ),
            ));
        }
    } else if !dest.exists() && temporary.exists() {
        return fs::rename(temporary, dest);
    }
    Err(error)
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn write_replaces_whole_and_applies_or_keeps_the_mode() {
        let root = std::env::temp_dir().join(format!("killi-fs-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("data");
        std::fs::write(&path, b"old").unwrap();
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o644);
        std::fs::set_permissions(&path, permissions).unwrap();

        super::write(&path, b"new", None).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o644,
            "a None mode keeps the file's"
        );

        super::write(&path, b"keyed", Some(0o600)).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"keyed");
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );

        let fresh = root.join("made");
        super::write(&fresh, b"first", None).unwrap();
        assert_eq!(std::fs::read(&fresh).unwrap(), b"first");
        assert_eq!(
            std::fs::metadata(&fresh).unwrap().permissions().mode() & 0o777,
            0o600,
            "a new file is owner-only"
        );

        let stale = root.join(format!(".freshkey.{}.tmp", std::process::id()));
        std::fs::write(&stale, b"stale").unwrap();
        std::fs::set_permissions(&stale, std::fs::Permissions::from_mode(0o644)).unwrap();
        let freshkey = root.join("freshkey");
        super::write(&freshkey, b"secret", Some(0o600)).unwrap();
        assert_eq!(
            std::fs::metadata(&freshkey).unwrap().permissions().mode() & 0o777,
            0o600,
            "a stale temporary must not widen the mode"
        );

        let link = root.join("link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        super::write(&link, b"through", None).unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "the link stays a link"
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"through",
            "the target got the write"
        );

        let names: Vec<_> = std::fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(
            names.len(),
            4,
            "the temporary files are renamed away: {names:?}"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;

    #[test]
    fn write_creates_new_destinations_and_recovers_missing_destinations() {
        let dir = crate::test_temp::TempDir::new("killi-fs-atomic-windows-new");
        let nested = dir.join("nested/data");
        write(&nested, b"first", None).unwrap();
        assert_eq!(fs::read(&nested).unwrap(), b"first");

        let destination = dir.join("missing");
        let temporary = dir.join("replacement.tmp");
        fs::write(&temporary, b"replacement").unwrap();
        replace(&temporary, &destination).unwrap();
        assert_eq!(fs::read(&destination).unwrap(), b"replacement");
        assert!(!temporary.exists());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    }

    #[test]
    fn stale_pid_temporary_does_not_block_writes_or_backup_cleanup() {
        let dir = crate::test_temp::TempDir::new("killi-fs-atomic-windows-stale");
        let path = dir.join("data");
        let stale = dir.join(format!(".data.{}.tmp", std::process::id()));
        fs::write(&stale, b"stale").unwrap();
        fs::write(&path, b"old").unwrap();

        write(&path, b"new", None).unwrap();
        write(&path, b"newer", None).unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"newer");
        assert_eq!(fs::read(&stale).unwrap(), b"stale");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    }

    #[test]
    fn write_replaces_files_and_keeps_read_only_files_read_only() {
        let dir = crate::test_temp::TempDir::new("killi-fs-atomic-windows");
        let path = dir.join("data");
        fs::write(&path, b"old").unwrap();
        write(&path, b"new", None).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).unwrap();
        write(&path, b"changed", None).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"changed");
        assert!(fs::metadata(&path).unwrap().permissions().readonly());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    }
}
