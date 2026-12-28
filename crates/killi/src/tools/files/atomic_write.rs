use std::fs::{self, File};
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(unix)]
mod platform {
    use std::ffi::CStr;
    use std::fs::{self, File, OpenOptions};
    use std::io;
    #[cfg(target_os = "macos")]
    use std::os::macos::fs::MetadataExt as MacMetadataExt;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
    use std::os::unix::io::AsRawFd;
    use std::path::Path;

    #[cfg(target_os = "linux")]
    pub(super) const LABEL: &CStr = c"security.selinux";
    #[cfg(target_os = "macos")]
    pub(super) const LABEL: &CStr = c"com.apple.provenance";
    #[cfg(target_os = "linux")]
    const NO_ATTR: i32 = libc::ENODATA;
    #[cfg(target_os = "macos")]
    const NO_ATTR: i32 = libc::ENOATTR;

    pub(super) fn unsupported(message: impl Into<String>) -> io::Error {
        io::Error::new(io::ErrorKind::Unsupported, message.into())
    }

    fn xattr_names(fd: libc::c_int) -> io::Result<Vec<u8>> {
        #[cfg(target_os = "macos")]
        let list = |buf: *mut libc::c_char, len| unsafe { libc::flistxattr(fd, buf, len, 0) };
        #[cfg(target_os = "linux")]
        let list = |buf: *mut libc::c_char, len| unsafe { libc::flistxattr(fd, buf, len) };
        let size = list(std::ptr::null_mut(), 0);
        if size < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut names = vec![0u8; size as usize];
        if size > 0 {
            let got = list(names.as_mut_ptr().cast(), names.len());
            if got < 0 {
                return Err(io::Error::last_os_error());
            }
            names.truncate(got as usize);
        }
        Ok(names)
    }

    pub(super) fn foreign_xattr(names: &[u8]) -> Option<&[u8]> {
        names.split(|&b| b == 0).find(|name| {
            !name.is_empty() && *name != LABEL.to_bytes() && *name != b"com.apple.macl"
        })
    }

    pub(super) fn check_metadata(file: &File, replacing: bool) -> io::Result<()> {
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(unsupported("not a regular file"));
        }
        if meta.nlink() != 1 {
            return Err(unsupported("cannot safely replace a file with hard links"));
        }
        let fd = file.as_raw_fd();
        if replacing && let Some(name) = foreign_xattr(&xattr_names(fd)?) {
            return Err(unsupported(format!(
                "cannot safely replace a file with extended attribute {}",
                String::from_utf8_lossy(name)
            )));
        }
        #[cfg(target_os = "macos")]
        {
            use std::ffi::c_void;
            unsafe extern "C" {
                fn acl_get_fd(fd: libc::c_int) -> *mut c_void;
                fn acl_get_entry(
                    acl: *mut c_void,
                    id: libc::c_int,
                    entry: *mut *mut c_void,
                ) -> libc::c_int;
                fn acl_free(obj: *mut c_void) -> libc::c_int;
            }
            let acl = unsafe { acl_get_fd(fd) };
            if acl.is_null() {
                let e = io::Error::last_os_error();
                if e.raw_os_error() != Some(libc::ENOENT) {
                    return Err(e);
                }
            } else {
                let mut entry = std::ptr::null_mut();
                let result = unsafe { acl_get_entry(acl, 0, &mut entry) };
                let error = io::Error::last_os_error();
                unsafe {
                    acl_free(acl);
                }
                if result < 0 {
                    return Err(error);
                }
                if result > 0 {
                    return Err(unsupported("cannot safely replace a file with an ACL"));
                }
            }
            if meta.st_flags() != 0 {
                return Err(unsupported("cannot safely replace a file with flags"));
            }
        }
        #[cfg(target_os = "linux")]
        {
            let mut flags: libc::c_long = 0;

            if unsafe { libc::ioctl(fd, 0x80086601, &mut flags) } != 0 {
                let error = io::Error::last_os_error();

                if !matches!(
                    error.raw_os_error(),
                    Some(libc::ENOTTY | libc::EOPNOTSUPP | libc::ENOSYS)
                ) {
                    return Err(error);
                }
            }
            if flags & !0x80000 != 0 {
                return Err(unsupported(
                    "cannot safely replace a file with filesystem flags",
                ));
            }
        }
        Ok(())
    }

    pub(super) fn label(file: &File) -> io::Result<Option<Vec<u8>>> {
        let fd = file.as_raw_fd();
        #[cfg(target_os = "macos")]
        let get = |buf: *mut libc::c_void, len| unsafe {
            libc::fgetxattr(fd, LABEL.as_ptr(), buf, len, 0, 0)
        };
        #[cfg(target_os = "linux")]
        let get =
            |buf: *mut libc::c_void, len| unsafe { libc::fgetxattr(fd, LABEL.as_ptr(), buf, len) };
        let size = get(std::ptr::null_mut(), 0);
        if size < 0 {
            let e = io::Error::last_os_error();
            return match e.raw_os_error() {
                Some(code) if code == NO_ATTR || code == libc::ENOTSUP => Ok(None),
                _ => Err(e),
            };
        }
        let mut value = vec![0; size as usize];
        let got = get(value.as_mut_ptr().cast(), value.len());
        if got < 0 {
            return Err(io::Error::last_os_error());
        }
        value.truncate(got as usize);
        Ok(Some(value))
    }

    fn keep_label(original: &File, temp: &File) -> io::Result<()> {
        let want = label(original)?;
        if want == label(temp)? {
            return Ok(());
        }
        #[cfg(target_os = "linux")]
        if let Some(value) = &want {
            unsafe {
                libc::fsetxattr(
                    temp.as_raw_fd(),
                    LABEL.as_ptr(),
                    value.as_ptr().cast(),
                    value.len(),
                    0,
                );
            }
        }
        if want != label(temp)? {
            return Err(unsupported(format!(
                "cannot preserve extended attribute {}",
                LABEL.to_string_lossy()
            )));
        }
        Ok(())
    }

    pub(super) fn open(path: &Path) -> io::Result<File> {
        OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
            .open(path)
    }

    pub(super) fn create(path: &Path, replacing: bool) -> io::Result<File> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(if replacing { 0o600 } else { 0o666 })
            .open(path)
    }

    pub(super) fn prepare(original: Option<&File>, file: &mut File) -> io::Result<()> {
        if let Some(original) = original {
            let old = original.metadata()?;
            let new = file.metadata()?;
            if old.uid() != new.uid() || old.gid() != new.gid() {
                return Err(unsupported("cannot preserve file owner and group"));
            }
            keep_label(original, file)?;
        }
        Ok(())
    }

    pub(super) fn finish(
        original: Option<&File>,
        file: &mut File,
        path: &Path,
        temp: &Path,
    ) -> io::Result<()> {
        if let Some(original) = original {
            let mode = original.metadata()?.mode() & 0o7777;
            file.set_permissions(fs::Permissions::from_mode(mode))?;
            if file.metadata()?.mode() & 0o7777 != mode {
                return Err(unsupported("cannot preserve file permissions"));
            }
        }
        fs::rename(temp, path)
    }
}

#[cfg(windows)]
mod platform {
    use std::fs::{self, File, OpenOptions};
    use std::io;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;

    pub(super) fn unsupported(message: impl Into<String>) -> io::Error {
        io::Error::new(io::ErrorKind::Unsupported, message.into())
    }

    pub(super) struct FileInfo {
        pub attributes: u32,
        pub volume: u32,
        pub index_high: u32,
        pub index_low: u32,
        pub links: u32,
        pub write: [u32; 2],
    }

    pub(super) fn file_info(handle: *mut std::ffi::c_void) -> io::Result<FileInfo> {
        #[repr(C)]
        struct RawFileInfo {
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
            fn GetFileInformationByHandle(
                handle: *mut std::ffi::c_void,
                info: *mut RawFileInfo,
            ) -> i32;
        }

        let mut info = RawFileInfo {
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
            return Err(io::Error::last_os_error());
        }
        Ok(FileInfo {
            attributes: info.attributes,
            volume: info.volume,
            index_high: info.index_high,
            index_low: info.index_low,
            links: info.links,
            write: info.write,
        })
    }

    pub(super) fn check_metadata(file: &File, _: bool) -> io::Result<()> {
        if !file.metadata()?.is_file() {
            return Err(unsupported("not a regular file"));
        }
        const REPARSE_POINT: u32 = 0x0400;
        const ENCRYPTED: u32 = 0x4000;
        const SPARSE_FILE: u32 = 0x0200;
        let info = file_info(file.as_raw_handle())?;
        if info.links != 1 {
            return Err(unsupported("cannot safely replace a file with hard links"));
        }
        if info.attributes & REPARSE_POINT != 0 {
            return Err(unsupported("cannot safely replace a reparse point"));
        }
        if info.attributes & (ENCRYPTED | SPARSE_FILE) != 0 {
            return Err(unsupported(
                "cannot safely replace an encrypted or sparse file",
            ));
        }
        Ok(())
    }

    pub(super) fn open(path: &Path) -> io::Result<File> {
        OpenOptions::new()
            .write(true)
            .custom_flags(0x0020_0000 | 0x0200_0000)
            .open(path)
    }

    pub(super) fn create(path: &Path, _: bool) -> io::Result<File> {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .custom_flags(0x0020_0000)
            .open(path)
    }

    pub(super) fn finish(
        original: Option<&File>,
        file: File,
        path: &Path,
        temp: &Path,
    ) -> io::Result<()> {
        let Some(original) = original else {
            fs::hard_link(temp, path)?;
            return Ok(());
        };
        let readonly = original.metadata()?.permissions().readonly();
        if readonly {
            crate::fs_atomic::set_readonly(path, false)?;
            let mut permissions = file.metadata()?.permissions();
            permissions.set_readonly(true);
            file.set_permissions(permissions)?;
        }
        drop(file);
        if let Err(error) = crate::fs_atomic::replace(temp, path) {
            if readonly {
                let _ = crate::fs_atomic::set_readonly(path, true);
            }
            return Err(error);
        }
        Ok(())
    }
}

static NEXT: AtomicU64 = AtomicU64::new(0);

fn target(path: &Path) -> io::Result<PathBuf> {
    let mut path = path.to_path_buf();
    for _ in 0..40 {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let name = path
            .file_name()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing file name"))?;
        path = fs::canonicalize(parent)?.join(name);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                let link = fs::read_link(&path)?;
                path = if link.is_absolute() {
                    link
                } else {
                    path.parent().unwrap().join(link)
                };
            }
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(path),
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        "too many symbolic links",
    ))
}

struct Temp(Option<PathBuf>);
impl Drop for Temp {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            #[cfg(windows)]
            if let Ok(meta) = fs::metadata(path) {
                let permissions = meta.permissions();
                if permissions.readonly() {
                    let _ = crate::fs_atomic::set_readonly(path, false);
                }
            }
            let _ = fs::remove_file(path);
        }
    }
}

pub(in crate::tools) fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let path = target(path)?;
    let original = match platform::open(&path) {
        Ok(file) => {
            platform::check_metadata(&file, true)?;
            Some(file)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    #[cfg(unix)]
    let initial = original.as_ref().map(File::metadata).transpose()?;
    #[cfg(windows)]
    let initial = original
        .as_ref()
        .map(|file| platform::file_info(file.as_raw_handle()))
        .transpose()?;
    let parent = path.parent().unwrap();
    let (mut temp, mut file) = loop {
        let name = format!(
            ".killi-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let temp = parent.join(name);
        match platform::create(&temp, original.is_some()) {
            Ok(file) => break (Temp(Some(temp)), file),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    platform::check_metadata(&file, original.is_some())?;
    #[cfg(unix)]
    platform::prepare(original.as_ref(), &mut file)?;
    file.write_all(bytes)?;
    #[cfg(windows)]
    file.sync_all()?;
    #[cfg(unix)]
    finish_unix(
        original.as_ref(),
        &mut file,
        &path,
        temp.0.as_ref().unwrap(),
        initial,
    )?;
    #[cfg(windows)]
    finish_windows(
        original.as_ref(),
        file,
        &path,
        temp.0.as_ref().unwrap(),
        initial,
    )?;
    temp.0 = None;
    Ok(())
}

#[cfg(unix)]
fn finish_unix(
    original: Option<&File>,
    file: &mut File,
    path: &Path,
    temp: &Path,
    initial: Option<std::fs::Metadata>,
) -> io::Result<()> {
    if let Some(original) = original {
        platform::check_metadata(original, true)?;
        let old = original.metadata()?;
        let initial = initial.as_ref().unwrap();
        let current = fs::symlink_metadata(path)?;
        if initial.ctime() != old.ctime()
            || initial.ctime_nsec() != old.ctime_nsec()
            || old.dev() != current.dev()
            || old.ino() != current.ino()
            || old.ctime() != current.ctime()
            || old.ctime_nsec() != current.ctime_nsec()
        {
            return Err(io::Error::other("file changed during write"));
        }
    }
    platform::finish(original, file, path, temp)
}

#[cfg(windows)]
fn finish_windows(
    original: Option<&File>,
    file: File,
    path: &Path,
    temp: &Path,
    initial: Option<platform::FileInfo>,
) -> io::Result<()> {
    if let Some(original) = original {
        platform::check_metadata(original, true)?;
        let initial = initial.unwrap();
        let current = platform::file_info(original.as_raw_handle())?;
        let named = File::open(path)?;
        let named = platform::file_info(named.as_raw_handle())?;
        if initial.volume != current.volume
            || initial.index_high != current.index_high
            || initial.index_low != current.index_low
            || initial.write != current.write
            || current.volume != named.volume
            || current.index_high != named.index_high
            || current.index_low != named.index_low
            || current.write != named.write
        {
            return Err(io::Error::other("file changed during write"));
        }
    }
    platform::finish(original, file, path, temp)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use platform::{check_metadata, foreign_xattr, label};
    #[cfg(unix)]
    use std::os::unix::io::AsRawFd;

    #[cfg(unix)]
    #[test]
    fn only_the_system_label_is_allowed() {
        let label = platform::LABEL.to_bytes();
        assert_eq!(foreign_xattr(b""), None);
        assert_eq!(foreign_xattr(&[label, b"\0"].concat()), None);
        assert_eq!(
            foreign_xattr(&[label, b"\0user.x\0"].concat()),
            Some(&b"user.x"[..])
        );
        assert_eq!(foreign_xattr(b"com.apple.macl\0"), None);
        assert_eq!(
            foreign_xattr(&[label, b"\0", b"com.apple.macl\0user.x\0"].concat()),
            Some(&b"user.x"[..])
        );
        assert_eq!(
            foreign_xattr(b"system.posix_acl_access\0"),
            Some(&b"system.posix_acl_access"[..])
        );
    }

    #[cfg(unix)]
    fn tagged(path: &Path) -> Option<File> {
        let file = File::open(path).unwrap();
        let value = b"1";
        #[cfg(target_os = "macos")]
        let set = unsafe {
            libc::fsetxattr(
                file.as_raw_fd(),
                c"user.killi-test".as_ptr(),
                value.as_ptr().cast(),
                value.len(),
                0,
                0,
            )
        };
        #[cfg(target_os = "linux")]
        let set = unsafe {
            libc::fsetxattr(
                file.as_raw_fd(),
                c"user.killi-test".as_ptr(),
                value.as_ptr().cast(),
                value.len(),
                0,
            )
        };
        (set == 0).then_some(file)
    }

    #[cfg(unix)]
    #[test]
    fn a_new_file_may_carry_extended_attributes() {
        let dir = crate::test_temp::TempDir::new("killi-write-new");
        let path = dir.join("file");
        fs::write(&path, "tagged").unwrap();
        let Some(file) = tagged(&path) else {
            eprintln!("skipped: cannot give a file a user attribute here");
            return;
        };
        check_metadata(&file, false).unwrap();
        let error = check_metadata(&file, true).unwrap_err();
        assert!(error.to_string().contains("user.killi-test"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn replacing_a_file_with_extended_attributes_is_refused() {
        let dir = crate::test_temp::TempDir::new("killi-write-xattr");
        let path = dir.join("file");
        fs::write(&path, "original").unwrap();
        if tagged(&path).is_none() {
            eprintln!("skipped: cannot give a file a user attribute here");
            return;
        }
        let error = write(&path, b"changed").unwrap_err();
        assert!(error.to_string().contains("user.killi-test"), "{error}");
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn replacing_a_file_keeps_its_system_label() {
        let dir = crate::test_temp::TempDir::new("killi-write-label");
        let path = dir.join("file");
        fs::write(&path, "original").unwrap();
        let file = File::open(&path).unwrap();
        #[cfg(target_os = "linux")]
        if label(&file).unwrap().is_none() {
            let value = b"system_u:object_r:user_home_t:s0\0";
            unsafe {
                libc::fsetxattr(
                    file.as_raw_fd(),
                    platform::LABEL.as_ptr(),
                    value.as_ptr().cast(),
                    value.len(),
                    0,
                );
            }
        }
        let Some(before) = label(&file).unwrap() else {
            eprintln!("skipped: cannot give a file {:?} here", platform::LABEL);
            return;
        };
        write(&path, b"changed").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"changed");
        assert_eq!(label(&File::open(&path).unwrap()).unwrap(), Some(before));
        write(&dir.join("new"), b"new").unwrap();
        assert_eq!(fs::read(dir.join("new")).unwrap(), b"new");
    }

    #[cfg(windows)]
    #[test]
    fn replacing_a_read_only_file_keeps_it_read_only() {
        let dir = crate::test_temp::TempDir::new("killi-write-readonly");
        let path = dir.join("file");
        fs::write(&path, "original").unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&path, permissions).unwrap();
        write(&path, b"changed").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"changed");
        assert!(fs::metadata(&path).unwrap().permissions().readonly());
        write(&dir.join("new"), b"new").unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    }

    #[cfg(windows)]
    #[test]
    fn hard_links_are_refused() {
        let dir = crate::test_temp::TempDir::new("killi-write-hardlink");
        let path = dir.join("file");
        fs::write(&path, "original").unwrap();
        fs::hard_link(&path, dir.join("other")).unwrap();
        assert!(write(&path, b"changed").is_err());
        assert_eq!(fs::read(dir.join("other")).unwrap(), b"original");
    }
}
