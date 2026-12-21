use super::*;

const WRITE_TIMEOUT: Duration = Duration::from_secs(30);

const STALE: Duration = Duration::from_secs(150);

#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub init: Duration,
    pub write: Duration,
    pub stale: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            init: INIT_TIMEOUT,
            write: WRITE_TIMEOUT,
            stale: STALE,
        }
    }
}

pub(super) enum Route {
    Client(mpsc::UnboundedSender<String>, Value),
    Broker(oneshot::Sender<Value>),
}

struct Sent {
    route: Route,
    at: Instant,
}

type Routes = Arc<Mutex<HashMap<u64, Sent>>>;

fn fail(route: Route, reason: &str) {
    if let Route::Client(client, id) = route {
        let _ = client.send(
            json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32000, "message": reason}})
                .to_string(),
        );
    }
}

fn fail_routes(routes: &Routes, reason: &str) {
    for (_, sent) in routes.lock().expect("routes").drain() {
        fail(sent.route, reason);
    }
}

const EXITED: &str = "the server exited";

struct Group {
    pgid: Option<u32>,
    killed: AtomicBool,
}

impl Group {
    fn kill(&self) {
        if !self.killed.swap(true, Ordering::SeqCst)
            && let Some(pgid) = self.pgid
        {
            // SAFETY: killpg only sends a signal to the process group the broker started.
            unsafe { libc::killpg(pgid as libc::pid_t, libc::SIGKILL) };
        }
    }
}

#[derive(Debug)]
pub(super) struct InitTimedOut(pub Duration);

impl std::fmt::Display for InitTimedOut {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "initialize timed out after {}s", self.0.as_secs())
    }
}

impl std::error::Error for InitTimedOut {}

pub(super) struct Server {
    stdin: Arc<tokio::sync::Mutex<ChildStdin>>,
    routes: Routes,
    next_id: AtomicU64,
    exit: Arc<watch::Sender<bool>>,

    pub(super) exited: watch::Receiver<bool>,
    group: Arc<Group>,

    heard: Arc<Mutex<Instant>>,
    limits: Limits,

    pub(super) init: Value,
}

impl Server {
    pub(super) async fn start(launch: &Launch, limits: Limits) -> Result<Self> {
        let mut child = launch.spawn()?;
        let stdout = child.stdout.take().expect("stdout is piped");
        let stdin = child.stdin.take().expect("stdin is piped");
        let group = Arc::new(Group {
            pgid: child.id(),
            killed: AtomicBool::new(false),
        });
        let routes: Routes = Arc::default();
        let stdin = Arc::new(tokio::sync::Mutex::new(stdin));
        let (exit, exited) = watch::channel(false);
        let exit = Arc::new(exit);
        let heard = Arc::new(Mutex::new(Instant::now()));
        tokio::spawn({
            let (routes, exit, heard) = (routes.clone(), exit.clone(), heard.clone());
            let (answers, write_limit) = (stdin.clone(), limits.write);
            async move {
                let mut stdout = BufReader::new(stdout);
                while let Ok(Some(line)) = line::read_line(&mut stdout).await {
                    *heard.lock().expect("heard") = Instant::now();
                    let Ok(mut message) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    if message.get("method").is_some() {
                        if let Some(answer) = crate::mcp::answer_to(&message) {
                            let stdin = answers.clone();
                            tokio::spawn(async move {
                                let line = format!("{answer}\n");
                                let write =
                                    async { stdin.lock().await.write_all(line.as_bytes()).await };
                                let _ = tokio::time::timeout(write_limit, write).await;
                            });
                        }
                        continue;
                    }
                    let Some(sent) = message["id"]
                        .as_u64()
                        .and_then(|id| routes.lock().expect("routes").remove(&id))
                    else {
                        continue;
                    };
                    match sent.route {
                        Route::Client(client, id) => {
                            message["id"] = id;
                            let _ = client.send(message.to_string());
                        }
                        Route::Broker(reply) => {
                            let _ = reply.send(message);
                        }
                    }
                }
                exit.send_replace(true);
                fail_routes(&routes, EXITED);
            }
        });

        tokio::spawn({
            let (routes, exit, group) = (routes.clone(), exit.clone(), group.clone());
            async move {
                let _ = child.wait().await;
                group.kill();
                exit.send_replace(true);
                fail_routes(&routes, EXITED);
            }
        });
        let mut server = Self {
            stdin,
            routes,
            next_id: AtomicU64::new(1),
            exit,
            exited,
            group,
            heard,
            limits,
            init: Value::Null,
        };
        let params = json!({
            "protocolVersion": crate::mcp::PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {"name": "killi", "version": env!("CARGO_PKG_VERSION")},
        });
        let (tx, rx) = oneshot::channel();
        let id = server
            .forward(
                json!({"jsonrpc": "2.0", "method": "initialize", "params": params}),
                Route::Broker(tx),
            )
            .await?;
        let reply = tokio::time::timeout(limits.init, rx)
            .await
            .map_err(|_| InitTimedOut(limits.init))?
            .map_err(|_| anyhow!("the server exited while starting"))?;
        if let Some(error) = reply.get("error") {
            bail!("initialize failed: {error}");
        }
        server.routes.lock().expect("routes").remove(&id);
        server.init = reply["result"].clone();
        server
            .write(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await?;
        Ok(server)
    }

    pub(super) async fn forward(&self, mut message: Value, route: Route) -> Result<u64> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        message["id"] = id.into();
        let sent = Sent {
            route,
            at: Instant::now(),
        };
        self.routes.lock().expect("routes").insert(id, sent);
        if let Err(e) = self.write(&message).await {
            if let Some(sent) = self.routes.lock().expect("routes").remove(&id) {
                fail(sent.route, &format!("{e:#}"));
            }
            return Err(e);
        }
        Ok(id)
    }

    async fn write(&self, message: &Value) -> Result<()> {
        let line = format!("{message}\n");
        let mut exited = self.exited.clone();
        let mut stdin = tokio::select! {
            stdin = self.stdin.lock() => stdin,
            _ = exited.wait_for(|gone| *gone) => bail!(EXITED),
        };
        let mut rest = line.as_bytes();
        while !rest.is_empty() {
            match tokio::time::timeout(self.limits.write, stdin.write(rest)).await {
                Ok(Ok(0)) => bail!("the server closed its input"),
                Ok(Ok(taken)) => rest = &rest[taken..],
                Ok(Err(e)) => return Err(e).context("the server closed its input"),
                Err(_) => {
                    let reason = format!(
                        "the server stopped reading its input for {}s; it was stopped, and the next call starts it again",
                        self.limits.write.as_secs()
                    );
                    self.stop(&reason);
                    bail!(reason)
                }
            }
        }
        Ok(())
    }

    fn silent(&self, after: Duration, given_up: bool) -> bool {
        let heard = *self.heard.lock().expect("heard");
        self.routes.lock().expect("routes").values().any(|sent| {
            let left = matches!(&sent.route, Route::Client(client, _) if client.is_closed());
            (left || !given_up) && sent.at.elapsed() > after && heard < sent.at
        })
    }

    fn stale(&self) -> bool {
        self.silent(self.limits.stale, true)
    }

    pub(super) fn stuck(&self, after: Duration) -> bool {
        self.silent(after.max(self.limits.write), false)
    }

    pub(super) fn kill(&self) {
        self.stop(EXITED);
    }

    pub(super) fn stop(&self, reason: &str) {
        self.group.kill();
        self.exit.send_replace(true);
        fail_routes(&self.routes, reason);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.group.kill();
    }
}

pub(super) fn sweep(servers: &mut HashMap<Launch, Arc<Server>>) {
    servers.retain(|_, server| {
        if server.stale() {
            server.kill();
        }
        !*server.exited.borrow()
    });
}
