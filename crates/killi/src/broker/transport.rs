#[cfg(unix)]
pub type Stream = tokio::net::UnixStream;
#[cfg(unix)]
pub type Listener = tokio::net::UnixListener;

#[cfg(unix)]
pub async fn connect(path: &std::path::Path) -> std::io::Result<Stream> {
    Stream::connect(path).await
}

#[cfg(unix)]
pub fn bind(path: &std::path::Path) -> std::io::Result<Listener> {
    Listener::bind(path)
}

#[cfg(windows)]
use std::hash::{DefaultHasher, Hash, Hasher};
#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
#[cfg(windows)]
use std::path::Path;
#[cfg(windows)]
use std::pin::Pin;
#[cfg(windows)]
use std::task::{Context, Poll};
#[cfg(windows)]
use std::time::Duration;
#[cfg(windows)]
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
#[cfg(windows)]
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};

#[cfg(windows)]
#[derive(Debug)]
pub enum Stream {
    Server(NamedPipeServer),
    Client(NamedPipeClient),
}

#[cfg(windows)]
impl From<NamedPipeServer> for Stream {
    fn from(server: NamedPipeServer) -> Self {
        Self::Server(server)
    }
}

#[cfg(windows)]
impl AsyncRead for Stream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match &mut *self {
            Self::Server(stream) => Pin::new(stream).poll_read(cx, buf),
            Self::Client(stream) => Pin::new(stream).poll_read(cx, buf),
        }
    }
}

#[cfg(windows)]
impl AsyncWrite for Stream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match &mut *self {
            Self::Server(stream) => Pin::new(stream).poll_write(cx, buf),
            Self::Client(stream) => Pin::new(stream).poll_write(cx, buf),
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match &mut *self {
            Self::Server(stream) => Pin::new(stream).poll_flush(cx),
            Self::Client(stream) => Pin::new(stream).poll_flush(cx),
        }
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match &mut *self {
            Self::Server(stream) => Pin::new(stream).poll_shutdown(cx),
            Self::Client(stream) => Pin::new(stream).poll_shutdown(cx),
        }
    }
}

#[cfg(windows)]
impl Stream {
    pub fn into_split(self) -> (tokio::io::ReadHalf<Self>, tokio::io::WriteHalf<Self>) {
        tokio::io::split(self)
    }
}

#[cfg(windows)]
#[derive(Debug)]
pub struct Listener {
    name: String,
    next: Option<NamedPipeServer>,
}

#[cfg(windows)]
impl Listener {
    pub async fn accept(&mut self) -> std::io::Result<(Stream, ())> {
        if self.next.is_none() {
            self.next = Some(create_pipe(&self.name, false)?);
        }
        if let Err(error) = self.next.as_ref().expect("a pipe instance").connect().await {
            self.next = None;
            return Err(error);
        }
        let server = self.next.take().expect("a pipe instance");
        self.next = Some(create_pipe(&self.name, false)?);
        Ok((server.into(), ()))
    }
}

#[cfg(windows)]
fn pipe_name(path: &Path) -> String {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(path)
    };
    let mut hash = DefaultHasher::new();
    absolute.hash(&mut hash);
    std::env::var_os("USERDOMAIN").hash(&mut hash);
    std::env::var_os("USERNAME").hash(&mut hash);
    format!(r"\\.\pipe\killi-{:016x}", hash.finish())
}

#[cfg(windows)]
pub fn bind(path: &Path) -> std::io::Result<Listener> {
    let name = pipe_name(path);
    let next = create_pipe(&name, true)?;
    Ok(Listener {
        name,
        next: Some(next),
    })
}

#[cfg(windows)]
pub async fn connect(path: &Path) -> std::io::Result<Stream> {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        match ClientOptions::new().open(pipe_name(path)) {
            Ok(client) => return Ok(Stream::Client(client)),
            Err(error)
                if error.raw_os_error() == Some(231) && std::time::Instant::now() < deadline =>
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            Err(error) => return Err(error),
        }
    }
}

#[cfg(windows)]
#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: *mut std::ffi::c_void,
    inherit: i32,
}

#[cfg(windows)]
#[link(name = "advapi32")]
unsafe extern "system" {
    unsafe fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        string: *const u16,
        revision: u32,
        descriptor: *mut *mut std::ffi::c_void,
        size: *mut u32,
    ) -> i32;
    unsafe fn OpenProcessToken(
        process: *mut std::ffi::c_void,
        access: u32,
        token: *mut *mut std::ffi::c_void,
    ) -> i32;
    unsafe fn GetTokenInformation(
        token: *mut std::ffi::c_void,
        class: u32,
        info: *mut std::ffi::c_void,
        length: u32,
        needed: *mut u32,
    ) -> i32;
    unsafe fn EqualSid(left: *mut std::ffi::c_void, right: *mut std::ffi::c_void) -> i32;
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    unsafe fn LocalFree(memory: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    unsafe fn GetNamedPipeClientProcessId(pipe: *mut std::ffi::c_void, pid: *mut u32) -> i32;
    unsafe fn GetNamedPipeServerProcessId(pipe: *mut std::ffi::c_void, pid: *mut u32) -> i32;
    unsafe fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
    unsafe fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
}

#[cfg(windows)]
fn create_pipe(name: &str, first: bool) -> std::io::Result<NamedPipeServer> {
    let sddl: Vec<u16> = "D:P(A;;GA;;;OW)".encode_utf16().chain(Some(0)).collect();
    let mut descriptor = std::ptr::null_mut();
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            1,
            &mut descriptor,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut attributes = SecurityAttributes {
        length: std::mem::size_of::<SecurityAttributes>() as u32,
        descriptor,
        inherit: 0,
    };
    let created = unsafe {
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(name, &mut attributes as *mut _ as *mut _)
    };
    unsafe { LocalFree(descriptor) };
    created
}

#[cfg(windows)]
struct ProcessUser {
    token: *mut std::ffi::c_void,
    storage: Vec<u64>,
}

#[cfg(windows)]
impl ProcessUser {
    fn sid(&self) -> *mut std::ffi::c_void {
        unsafe { *self.storage.as_ptr().cast::<*mut std::ffi::c_void>() }
    }
}

#[cfg(windows)]
impl Drop for ProcessUser {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.token) };
    }
}

#[cfg(windows)]
fn process_user(pid: u32) -> std::io::Result<ProcessUser> {
    let mut token = std::ptr::null_mut();
    unsafe {
        let process = OpenProcess(0x1000, 0, pid);
        if process.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let result = OpenProcessToken(process, 0x8, &mut token);
        CloseHandle(process);
        if result == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut needed = 0;
        GetTokenInformation(token, 1, std::ptr::null_mut(), 0, &mut needed);
        let mut storage = vec![0u64; (needed as usize).div_ceil(8)];
        if GetTokenInformation(token, 1, storage.as_mut_ptr().cast(), needed, &mut needed) == 0 {
            let error = std::io::Error::last_os_error();
            CloseHandle(token);
            return Err(error);
        }
        Ok(ProcessUser { token, storage })
    }
}

#[cfg(windows)]
pub fn own_user(stream: &Stream) -> bool {
    let (handle, connected) = match stream {
        Stream::Server(server) => (server.as_raw_handle(), true),
        Stream::Client(client) => (client.as_raw_handle(), false),
    };
    let mut pid = 0;
    let queried = if connected {
        unsafe { GetNamedPipeClientProcessId(handle, &mut pid) }
    } else {
        unsafe { GetNamedPipeServerProcessId(handle, &mut pid) }
    };
    if queried == 0 {
        return false;
    }
    let (Ok(peer), Ok(mine)) = (process_user(pid), process_user(std::process::id())) else {
        return false;
    };
    unsafe { EqualSid(peer.sid(), mine.sid()) != 0 }
}
