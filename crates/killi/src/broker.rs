mod line;
mod server;
pub(crate) mod transport;

use std::collections::{BTreeMap, HashMap};
#[cfg(unix)]
use std::os::unix::fs::DirBuilderExt;
#[cfg(windows)]
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
#[cfg(windows)]
use std::sync::PoisonError;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, BufReader};
#[cfg(unix)]
use tokio::net::UnixStream;
use tokio::process::{Child, ChildStdin, Command};

use crate::tools::OwnSession;
use tokio::sync::{mpsc, oneshot, watch};

pub use transport::Stream;
#[cfg(windows)]
pub(crate) use transport::own_user;
use transport::{bind, connect};

pub(crate) use line::read_line;
use server::{InitTimedOut, Limits, Route, Server};

const IDLE: Duration = Duration::from_secs(15 * 60);
const INIT_TIMEOUT: Duration = Duration::from_secs(60);

const ATTACH_TIMEOUT: Duration = Duration::from_secs(INIT_TIMEOUT.as_secs() + 5);

const MAX_ANSWER: usize = 64 * 1024;

const CHECK_EVERY: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Launch {
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub cwd: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct Attach {
    #[serde(flatten)]
    launch: Launch,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stuck_after_ms: Option<u64>,

    #[serde(default)]
    fresh: bool,
}

impl Launch {
    pub fn spawn(&self) -> Result<Child> {
        let mut command = Command::new(&self.command);
        command
            .args(&self.args)
            .envs(&self.env)
            .current_dir(&self.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        command.own_session();
        #[cfg(windows)]
        command.creation_flags(0x0000_0004);
        let child = command
            .spawn()
            .with_context(|| format!("could not start {}", self.command))?;
        #[cfg(windows)]
        register_child(&child)?;
        Ok(child)
    }
}

pub fn socket_path() -> PathBuf {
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
        .join(format!("killi-mcp-{uid}-{}", env!("CARGO_PKG_VERSION")))
        .join("broker.sock")
}

#[cfg(unix)]
pub(crate) fn ensure_socket_dir(socket: &Path, what: &str) -> Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let Some(dir) = socket.parent() else {
        return Ok(());
    };
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .with_context(|| format!("could not create {}", dir.display()))?;
    let meta = std::fs::symlink_metadata(dir)
        .with_context(|| format!("could not check {}", dir.display()))?;
    // SAFETY: getuid has no preconditions and can't fail.
    if meta.file_type().is_symlink() || !meta.is_dir() || meta.uid() != unsafe { libc::getuid() } {
        bail!(
            "{} is not this user's own folder; refusing to put the {what} there",
            dir.display()
        );
    }
    if meta.permissions().mode() & 0o777 != 0o700 {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .with_context(|| format!("could not tighten {}", dir.display()))?;
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn ensure_socket_dir(socket: &Path, _what: &str) -> Result<()> {
    let Some(dir) = socket.parent() else {
        return Ok(());
    };
    std::fs::create_dir_all(dir).with_context(|| format!("could not create {}", dir.display()))?;
    let meta = std::fs::symlink_metadata(dir)
        .with_context(|| format!("could not check {}", dir.display()))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        bail!("{} is not a real folder", dir.display());
    }
    Ok(())
}

#[cfg(unix)]
pub(crate) fn own_user(stream: &UnixStream) -> bool {
    // SAFETY: getuid has no preconditions and can't fail.
    stream
        .peer_cred()
        .is_ok_and(|cred| cred.uid() == unsafe { libc::getuid() })
}

#[cfg(windows)]
pub(crate) fn system_command(name: &str) -> std::path::PathBuf {
    let mut buffer = vec![0u16; 32768];
    let length = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) };
    if length == 0 || length as usize >= buffer.len() {
        return std::path::PathBuf::from(r"C:\Windows\System32").join(name);
    }
    std::path::PathBuf::from(String::from_utf16_lossy(&buffer[..length as usize])).join(name)
}

#[cfg(windows)]
#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: *mut std::ffi::c_void,
    inherit: i32,
}

#[cfg(windows)]
#[repr(C)]
struct JobObjectBasicLimitInformation {
    per_process_user_time_limit: i64,
    per_job_user_time_limit: i64,
    limit_flags: u32,
    minimum_working_set_size: usize,
    maximum_working_set_size: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

#[cfg(windows)]
#[repr(C)]
struct IoCounters {
    read_operations: u64,
    write_operations: u64,
    other_operations: u64,
    read_transfer: u64,
    write_transfer: u64,
    other_transfer: u64,
}

#[cfg(windows)]
#[repr(C)]
struct JobObjectExtendedLimitInformation {
    basic: JobObjectBasicLimitInformation,
    io: IoCounters,
}

#[cfg(windows)]
#[repr(C)]
struct JobObjectBasicAccountingInformation {
    total_user_time: i64,
    total_kernel_time: i64,
    period_user_time: i64,
    period_kernel_time: i64,
    total_page_faults: u32,
    total_processes: u32,
    active_processes: u32,
    total_terminated_processes: u32,
}

#[cfg(windows)]
struct ProcessGroup {
    job: Option<OwnedHandle>,
    started: u64,
}

#[cfg(windows)]
static WINDOWS_GROUPS: Mutex<BTreeMap<u32, ProcessGroup>> = Mutex::new(BTreeMap::new());

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    unsafe fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
    unsafe fn CreateJobObjectW(
        attributes: *mut SecurityAttributes,
        name: *const u16,
    ) -> *mut std::ffi::c_void;
    unsafe fn SetInformationJobObject(
        job: *mut std::ffi::c_void,
        class: u32,
        info: *const std::ffi::c_void,
        length: u32,
    ) -> i32;
    unsafe fn AssignProcessToJobObject(
        job: *mut std::ffi::c_void,
        process: *mut std::ffi::c_void,
    ) -> i32;
    unsafe fn QueryInformationJobObject(
        job: *mut std::ffi::c_void,
        class: u32,
        info: *mut std::ffi::c_void,
        length: u32,
        returned: *mut u32,
    ) -> i32;
    unsafe fn GetProcessTimes(
        process: *mut std::ffi::c_void,
        created: *mut u64,
        exited: *mut u64,
        kernel: *mut u64,
        user: *mut u64,
    ) -> i32;
    unsafe fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
    unsafe fn WaitForSingleObject(handle: *mut std::ffi::c_void, milliseconds: u32) -> u32;
}

#[cfg(windows)]
#[link(name = "ntdll")]
unsafe extern "system" {
    unsafe fn NtResumeProcess(process: *mut std::ffi::c_void) -> i32;
}

#[cfg(windows)]
fn process_started(process: *mut std::ffi::c_void) -> Option<u64> {
    let (mut created, mut exited, mut kernel, mut user) = (0, 0, 0, 0);
    if unsafe { GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) } == 0 {
        return None;
    }
    Some(created)
}

#[cfg(windows)]
pub(crate) fn register_child(child: &Child) -> std::io::Result<()> {
    let Some(pid) = child.id() else {
        return Ok(());
    };
    let Some(process) = child.raw_handle() else {
        return Ok(());
    };
    let started = process_started(process).unwrap_or_default();
    let job = unsafe {
        let job = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
        if job.is_null() {
            None
        } else {
            let job = OwnedHandle::from_raw_handle(job);
            let limits = JobObjectExtendedLimitInformation {
                basic: JobObjectBasicLimitInformation {
                    per_process_user_time_limit: 0,
                    per_job_user_time_limit: 0,
                    limit_flags: 0x2000,
                    minimum_working_set_size: 0,
                    maximum_working_set_size: 0,
                    active_process_limit: 0,
                    affinity: 0,
                    priority_class: 0,
                    scheduling_class: 0,
                },
                io: IoCounters {
                    read_operations: 0,
                    write_operations: 0,
                    other_operations: 0,
                    read_transfer: 0,
                    write_transfer: 0,
                    other_transfer: 0,
                },
            };
            let assigned = SetInformationJobObject(
                job.as_raw_handle(),
                9,
                (&limits as *const JobObjectExtendedLimitInformation).cast(),
                std::mem::size_of_val(&limits) as u32,
            ) != 0
                && AssignProcessToJobObject(job.as_raw_handle(), process) != 0;
            assigned.then_some(job)
        }
    };
    WINDOWS_GROUPS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(pid, ProcessGroup { job, started });
    if unsafe { NtResumeProcess(process) } != 0 {
        kill_tree(pid);
        return Err(std::io::Error::other("could not resume the child process"));
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn release_group(pgid: u32) {
    WINDOWS_GROUPS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&pgid);
}

#[cfg(windows)]
pub(crate) fn windows_group_running(pgid: u32) -> Option<bool> {
    let mut groups = WINDOWS_GROUPS
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let group = groups.get_mut(&pgid)?;
    if let Some(job) = &group.job {
        let mut info = JobObjectBasicAccountingInformation {
            total_user_time: 0,
            total_kernel_time: 0,
            period_user_time: 0,
            period_kernel_time: 0,
            total_page_faults: 0,
            total_processes: 0,
            active_processes: 0,
            total_terminated_processes: 0,
        };
        let mut returned = 0;
        if unsafe {
            QueryInformationJobObject(
                job.as_raw_handle(),
                1,
                (&mut info as *mut JobObjectBasicAccountingInformation).cast(),
                std::mem::size_of_val(&info) as u32,
                &mut returned,
            )
        } != 0
        {
            if info.active_processes > 0 {
                return Some(true);
            }
            groups.remove(&pgid);
            return Some(false);
        }
    }
    if group.started == 0 {
        return None;
    }
    let process = unsafe { OpenProcess(0x1000 | 0x0010_0000, 0, pgid) };
    if process.is_null() {
        return Some(false);
    }
    let process = unsafe { OwnedHandle::from_raw_handle(process) };
    Some(
        process_started(process.as_raw_handle()) == Some(group.started)
            && unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } == 258,
    )
}

pub(crate) fn kill_tree(pgid: u32) {
    if pgid == 0 {
        return;
    }
    #[cfg(unix)]
    {
        // SAFETY: killpg only sends a signal to a process group we started.
        unsafe { libc::killpg(pgid as libc::pid_t, libc::SIGKILL) };
    }
    #[cfg(windows)]
    {
        let group = WINDOWS_GROUPS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&pgid);
        if let Some(group) = group {
            if group.job.is_some() {
                return;
            }
            if group.started == 0 {
                return;
            }
            let process = unsafe { OpenProcess(0x1000 | 0x0010_0000, 0, pgid) };
            if process.is_null() {
                return;
            }
            let process = unsafe { OwnedHandle::from_raw_handle(process) };
            if process_started(process.as_raw_handle()) != Some(group.started)
                || unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } != 258
            {
                return;
            }
        } else {
            let process = unsafe { OpenProcess(0x1000 | 0x0010_0000, 0, pgid) };
            if process.is_null() {
                return;
            }
            let process = unsafe { OwnedHandle::from_raw_handle(process) };
            if unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } != 258 {
                return;
            }
        }
        let _ = std::process::Command::new(system_command("taskkill.exe"))
            .args(["/PID", &pgid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .status();
    }
}

#[derive(Debug)]
pub struct BrokerRefused(pub String);

impl std::fmt::Display for BrokerRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BrokerRefused {}

#[cfg(unix)]
pub(crate) fn check_socket(socket: &Path, what: &str) -> Result<()> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    match std::fs::symlink_metadata(socket) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).with_context(|| format!("could not check {}", socket.display())),
        // SAFETY: getuid has no preconditions and can't fail.
        Ok(meta) if meta.file_type().is_socket() && meta.uid() == unsafe { libc::getuid() } => {
            Ok(())
        }
        Ok(_) => bail!(
            "{} is not this user's {what}; not using it",
            socket.display()
        ),
    }
}

#[cfg(windows)]
pub(crate) fn check_socket(socket: &Path, what: &str) -> Result<()> {
    match std::fs::symlink_metadata(socket) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).with_context(|| format!("could not check {}", socket.display())),
        Ok(_) => bail!(
            "{} is not this user's {what}; not using it",
            socket.display()
        ),
    }
}

pub async fn attach(
    socket: &Path,
    launch: &Launch,
    start: bool,
    fresh: bool,
    stuck_after: Option<Duration>,
) -> Result<Stream> {
    ensure_socket_dir(socket, "broker socket")?;
    check_socket(socket, "broker socket")?;
    let mut stream = match connect(socket).await {
        Ok(stream) => stream,
        Err(_) if start => start_broker(socket).await?,
        Err(e) => return Err(e).with_context(|| format!("no MCP broker at {}", socket.display())),
    };
    if !own_user(&stream) {
        bail!("the MCP broker at {} is another user's", socket.display());
    }
    let line = Attach {
        launch: launch.clone(),
        stuck_after_ms: stuck_after.map(|after| after.as_millis() as u64),
        fresh,
    };
    tokio::time::timeout(ATTACH_TIMEOUT, handshake(&mut stream, &line))
        .await
        .map_err(|_| {
            anyhow::anyhow!(
                "the MCP broker didn't answer within {}s",
                ATTACH_TIMEOUT.as_secs()
            )
        })??;
    Ok(stream)
}

async fn handshake(stream: &mut Stream, line: &Attach) -> Result<()> {
    stream
        .write_all(format!("{}\n", serde_json::to_string(line)?).as_bytes())
        .await?;
    let mut reply = Vec::new();
    loop {
        let mut byte = [0u8];
        if tokio::io::AsyncReadExt::read(stream, &mut byte).await? == 0 || byte[0] == b'\n' {
            break;
        }
        if reply.len() == MAX_ANSWER {
            bail!("the MCP broker's answer is too long");
        }
        reply.push(byte[0]);
    }
    let reply: Value =
        serde_json::from_slice(&reply).context("the MCP broker closed the connection")?;
    match reply["error"].as_str() {
        Some(error) if reply["final"] == true => Err(BrokerRefused(error.to_string()).into()),
        Some(error) => bail!("{error}"),
        None => Ok(()),
    }
}

async fn start_broker(socket: &Path) -> Result<Stream> {
    std::process::Command::new(std::env::current_exe()?)
        .arg("mcp-serve")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .own_session()
        .spawn()
        .context("could not start the MCP broker")?;
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        tokio::time::sleep(Duration::from_millis(50)).await;
        match connect(socket).await {
            Ok(stream) => return Ok(stream),
            Err(e) if Instant::now() > deadline => {
                return Err(e).context("the MCP broker didn't start");
            }
            Err(_) => {}
        }
    }
}

#[derive(Default)]
struct Broker {
    servers: tokio::sync::Mutex<HashMap<Launch, Arc<Server>>>,

    starts: Mutex<HashMap<Launch, Arc<tokio::sync::Mutex<()>>>>,

    init_timed_out: Mutex<HashMap<Launch, Instant>>,
    clients: AtomicUsize,
    last_left: Mutex<Option<Instant>>,
    limits: Limits,
}

fn start_lock(socket: &Path) -> Result<std::fs::File> {
    let path = socket.with_extension("lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("could not open {}", path.display()))?;
    file.lock()
        .with_context(|| format!("could not lock {}", path.display()))?;
    Ok(file)
}

fn inode(path: &Path) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::symlink_metadata(path).ok()?;
        Some((meta.dev(), meta.ino()))
    }
    #[cfg(windows)]
    {
        let _ = path;
        None
    }
}

pub async fn serve(socket: &Path) -> Result<()> {
    if let Ok(stream) = connect(socket).await {
        if own_user(&stream) {
            return Ok(());
        }
        bail!("the MCP broker at {} is another user's", socket.display());
    }
    ensure_socket_dir(socket, "broker socket")?;

    let lock = start_lock(socket)?;
    if let Ok(stream) = connect(socket).await {
        if own_user(&stream) {
            return Ok(());
        }
        bail!("the MCP broker at {} is another user's", socket.display());
    }
    let _ = std::fs::remove_file(socket);
    #[allow(unused_mut)]
    let mut listener =
        bind(socket).with_context(|| format!("could not listen on {}", socket.display()))?;
    let bound = inode(socket);
    drop(lock);
    let broker = Arc::new(Broker {
        last_left: Mutex::new(Some(Instant::now())),
        ..Broker::default()
    });
    let mut check = tokio::time::interval(CHECK_EVERY);
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    continue;
                };
                broker.clients.fetch_add(1, Ordering::SeqCst);
                let broker = broker.clone();
                tokio::spawn(async move {
                    let _ = client(&broker, stream).await;
                    if broker.clients.fetch_sub(1, Ordering::SeqCst) == 1 {
                        *broker.last_left.lock().expect("last_left") = Some(Instant::now());
                    }
                });
            }
            _ = check.tick() => {
                server::sweep(&mut *broker.servers.lock().await);
                let idle = broker.clients.load(Ordering::SeqCst) == 0
                    && broker.last_left.lock().expect("last_left").is_some_and(|t| t.elapsed() > IDLE);
                if idle {
                    break;
                }
            }
        }
    }

    if let Ok(_lock) = start_lock(socket)
        && bound.is_some()
        && inode(socket) == bound
    {
        let _ = std::fs::remove_file(socket);
    }
    for server in broker.servers.lock().await.values() {
        server.kill();
    }
    Ok(())
}

async fn client(broker: &Broker, stream: Stream) -> Result<()> {
    if !own_user(&stream) {
        bail!("a process of another user connected");
    }
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);
    let Attach {
        launch,
        stuck_after_ms,
        fresh,
    } = serde_json::from_str(
        &read_line(&mut reader)
            .await?
            .ok_or_else(|| anyhow!("no launch line"))?,
    )?;
    let stuck_after = stuck_after_ms.map(Duration::from_millis);
    let server = match server(broker, &launch, stuck_after, fresh).await {
        Ok(server) => server,
        Err(e) => {
            let answer = json!({"error": format!("{e:#}"), "final": e.is::<InitTimedOut>()});
            writer.write_all(format!("{answer}\n").as_bytes()).await?;
            return Ok(());
        }
    };
    writer.write_all(b"{\"ok\":true}\n").await?;
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let mut writing = tokio::spawn(async move {
        while let Some(line) = rx.recv().await {
            if writer
                .write_all(format!("{line}\n").as_bytes())
                .await
                .is_err()
            {
                break;
            }
        }
    });
    let mut exited = server.exited.clone();
    let server_gone = loop {
        let line = tokio::select! {
            line = read_line(&mut reader) => line?,
            _ = exited.wait_for(|gone| *gone) => break true,
        };
        let Some(line) = line else { break false };
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = message.get("id").filter(|id| !id.is_null()).cloned() else {
            continue;
        };
        if message["method"] == "initialize" {
            let _ = tx.send(json!({"jsonrpc": "2.0", "id": id, "result": server.init}).to_string());
        } else {
            let _ = server
                .forward(message, Route::Client(tx.clone(), id.clone()))
                .await;
        }
    };
    if server_gone {
        drop(tx);
        let _ = tokio::time::timeout(Duration::from_secs(5), &mut writing).await;
    }
    writing.abort();
    Ok(())
}

async fn server(
    broker: &Broker,
    launch: &Launch,
    stuck_after: Option<Duration>,
    fresh: bool,
) -> Result<Arc<Server>> {
    if fresh {
        if let Some(old) = broker.servers.lock().await.get(launch).cloned() {
            old.stop("the user asked for a fresh start to re-authenticate the server; this one was stopped, and the next call starts another");
        }
    } else if let Some(after) = stuck_after
        && let Some(old) = broker.servers.lock().await.get(launch).cloned()
        && old.stuck(after)
    {
        old.stop(&format!(
            "the server answered nothing for over {}s; it was stopped, and the next call starts it again",
            after.as_secs()
        ));
    }
    if let Some(server) = broker
        .servers
        .lock()
        .await
        .get(launch)
        .filter(|s| !*s.exited.borrow())
        .cloned()
    {
        return Ok(server);
    }
    let start = broker
        .starts
        .lock()
        .expect("starts")
        .entry(launch.clone())
        .or_default()
        .clone();
    let _starting = start.lock().await;
    if let Some(server) = broker
        .servers
        .lock()
        .await
        .get(launch)
        .filter(|s| !*s.exited.borrow())
        .cloned()
    {
        return Ok(server);
    }
    let init = broker.limits.init;

    let failed_at = {
        let mut timed_out = broker.init_timed_out.lock().expect("init_timed_out");
        match fresh {
            true => timed_out.remove(launch),
            false => timed_out.get(launch).copied(),
        }
    };
    if failed_at.is_some_and(|at| at.elapsed() < init) {
        return Err(InitTimedOut(init).into());
    }
    let started = Server::start(launch, broker.limits).await;
    {
        let mut timed_out = broker.init_timed_out.lock().expect("init_timed_out");
        match &started {
            Err(e) if e.is::<InitTimedOut>() => {
                timed_out.insert(launch.clone(), Instant::now());
            }
            _ => {
                timed_out.remove(launch);
            }
        }
    }
    let server = Arc::new(started?);
    broker
        .servers
        .lock()
        .await
        .insert(launch.clone(), server.clone());
    Ok(server)
}

#[cfg(test)]
mod tests;
