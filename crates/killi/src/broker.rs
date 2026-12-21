mod line;
mod server;

use std::collections::{BTreeMap, HashMap};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::process::{Child, ChildStdin, Command};

use crate::tools::OwnSession;
use tokio::sync::{mpsc, oneshot, watch};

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
        Command::new(&self.command)
            .args(&self.args)
            .envs(&self.env)
            .current_dir(&self.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .own_session()
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("could not start {}", self.command))
    }
}

pub fn socket_path() -> PathBuf {
    // SAFETY: getuid has no preconditions and can't fail.
    let uid = unsafe { libc::getuid() };
    std::env::temp_dir()
        .join(format!("killi-mcp-{uid}-{}", env!("CARGO_PKG_VERSION")))
        .join("broker.sock")
}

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

pub(crate) fn own_user(stream: &UnixStream) -> bool {
    // SAFETY: getuid has no preconditions and can't fail.
    stream
        .peer_cred()
        .is_ok_and(|cred| cred.uid() == unsafe { libc::getuid() })
}

#[derive(Debug)]
pub struct BrokerRefused(pub String);

impl std::fmt::Display for BrokerRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BrokerRefused {}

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

pub async fn attach(
    socket: &Path,
    launch: &Launch,
    start: bool,
    fresh: bool,
    stuck_after: Option<Duration>,
) -> Result<UnixStream> {
    ensure_socket_dir(socket, "broker socket")?;
    check_socket(socket, "broker socket")?;
    let mut stream = match UnixStream::connect(socket).await {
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

async fn handshake(stream: &mut UnixStream, line: &Attach) -> Result<()> {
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

async fn start_broker(socket: &Path) -> Result<UnixStream> {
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
        match UnixStream::connect(socket).await {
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
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path).ok()?;
    Some((meta.dev(), meta.ino()))
}

pub async fn serve(socket: &Path) -> Result<()> {
    if UnixStream::connect(socket).await.is_ok() {
        return Ok(());
    }
    ensure_socket_dir(socket, "broker socket")?;

    let lock = start_lock(socket)?;
    if UnixStream::connect(socket).await.is_ok() {
        return Ok(());
    }
    let _ = std::fs::remove_file(socket);
    let listener = UnixListener::bind(socket)
        .with_context(|| format!("could not listen on {}", socket.display()))?;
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
                let Ok((stream, _)) = accepted else { continue };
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

async fn client(broker: &Broker, stream: UnixStream) -> Result<()> {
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
