use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};

use super::{Entry, MAX_TASK_TIMEOUT, TASK_TIMEOUT};
use crate::broker::{Stream, check_socket, ensure_socket_dir, own_user, transport};

const MAX_REQUEST: u64 = 64 * 1024;

const ASK_TIMEOUT: Duration = Duration::from_secs(300);

const QUICK_TIMEOUT: Duration = Duration::from_secs(10);

const TASK_SLACK: u64 = 30;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Request {
    Status,

    Ask {
        #[serde(default)]
        from: Option<u32>,
        text: String,
    },

    Tell {
        #[serde(default)]
        from: Option<u32>,
        text: String,
    },

    Send {
        #[serde(default)]
        from: Option<u32>,
        text: String,
        #[serde(default)]
        timeout: Option<u64>,
        #[serde(default)]
        after: Option<String>,
        #[serde(default, rename = "async")]
        quick: bool,
    },

    Get {
        id: String,
    },

    List,

    Cancel {
        id: String,
    },

    Follow {
        id: String,
    },
}

#[derive(Serialize, Deserialize)]
pub(super) struct Envelope {
    #[serde(default)]
    pub(super) v: u32,
    #[serde(flatten)]
    pub(super) request: Request,
}

pub enum Reply {
    Once(oneshot::Sender<Value>),
    Stream(mpsc::UnboundedSender<String>),
}

pub struct Incoming {
    pub request: Request,
    pub reply: Reply,
}

pub fn listen(socket: &Path) -> Result<mpsc::UnboundedReceiver<Incoming>> {
    ensure_socket_dir(socket, "session socket")?;
    check_socket(socket, "session socket")?;
    #[cfg(unix)]
    let _ = std::fs::remove_file(socket);
    #[allow(unused_mut)]
    let mut listener = transport::bind(socket)
        .with_context(|| format!("could not listen on {}", socket.display()))?;
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let (stream, _) = match listener.accept().await {
                Ok(accepted) => accepted,
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    continue;
                }
            };
            let tx = tx.clone();
            tokio::spawn(async move {
                let _ = serve(stream, tx).await;
            });
        }
    });
    Ok(rx)
}

async fn serve(stream: Stream, session: mpsc::UnboundedSender<Incoming>) -> Result<()> {
    if !own_user(&stream) {
        bail!("a process of another user connected");
    }
    let (reader, mut writer) = stream.into_split();
    let mut line = String::new();
    BufReader::new(reader.take(MAX_REQUEST))
        .read_line(&mut line)
        .await?;
    let envelope = match serde_json::from_str::<Envelope>(&line) {
        Ok(envelope) => envelope,
        Err(e) => {
            let error = json!({"error": format!("killi {} doesn't understand this request: {e}", env!("CARGO_PKG_VERSION"))});
            writer.write_all(format!("{error}\n").as_bytes()).await?;
            return Ok(());
        }
    };

    if matches!(envelope.request, Request::Follow { .. }) {
        let (events, mut lines) = mpsc::unbounded_channel::<String>();
        if session
            .send(Incoming {
                request: envelope.request,
                reply: Reply::Stream(events),
            })
            .is_err()
        {
            let error = json!({"error": "the session is ending"});
            writer.write_all(format!("{error}\n").as_bytes()).await?;
            return Ok(());
        }
        while let Some(event) = lines.recv().await {
            if writer
                .write_all(format!("{event}\n").as_bytes())
                .await
                .is_err()
            {
                break;
            }
        }
        return Ok(());
    }
    let (reply, answer) = oneshot::channel();
    let answered = match session.send(Incoming {
        request: envelope.request,
        reply: Reply::Once(reply),
    }) {
        Ok(()) => answer
            .await
            .unwrap_or_else(|_| json!({"error": "the session ended before it answered"})),
        Err(_) => json!({"error": "the session is ending"}),
    };
    writer.write_all(format!("{answered}\n").as_bytes()).await?;
    Ok(())
}

pub async fn send(to: &Entry, request: Request) -> Result<Value> {
    let socket = to.socket.as_ref().ok_or_else(|| {
        anyhow!(
            "session {} runs headless (-p) and takes no questions, messages or tasks",
            to.pid
        )
    })?;
    check_socket(socket, "session socket")?;
    let wait = match &request {
        Request::Ask { .. } => ASK_TIMEOUT,

        Request::Send {
            quick: false,
            timeout,
            ..
        } => Duration::from_secs(
            timeout
                .unwrap_or(TASK_TIMEOUT)
                .min(MAX_TASK_TIMEOUT)
                .saturating_add(TASK_SLACK),
        ),
        _ => QUICK_TIMEOUT,
    };
    let exchange = async {
        let mut stream = transport::connect(socket)
            .await
            .with_context(|| format!("could not reach session {}", to.pid))?;
        if !own_user(&stream) {
            bail!("session {} answers on another user's socket", to.pid);
        }
        stream
            .write_all(
                format!("{}\n", serde_json::to_string(&Envelope { v: 2, request })?).as_bytes(),
            )
            .await?;
        let mut line = String::new();
        BufReader::new(stream).read_line(&mut line).await?;
        serde_json::from_str::<Value>(&line)
            .context("the session closed the connection without answering")
    };
    let reply = tokio::time::timeout(wait, exchange).await.map_err(|_| {
        anyhow!(
            "session {} didn't answer within {} s",
            to.pid,
            wait.as_secs()
        )
    })??;
    if let Some(error) = reply["error"].as_str() {
        bail!("{error}");
    }
    Ok(reply)
}

pub async fn follow(to: &Entry, request: Request) -> Result<mpsc::UnboundedReceiver<String>> {
    let socket = to
        .socket
        .as_ref()
        .ok_or_else(|| anyhow!("session {} runs headless (-p) and takes no tasks", to.pid))?;
    check_socket(socket, "session socket")?;
    let mut stream = transport::connect(socket)
        .await
        .with_context(|| format!("could not reach session {}", to.pid))?;
    if !own_user(&stream) {
        bail!("session {} answers on another user's socket", to.pid);
    }
    stream
        .write_all(format!("{}\n", serde_json::to_string(&Envelope { v: 2, request })?).as_bytes())
        .await?;
    let (lines, read) = mpsc::unbounded_channel::<String>();
    tokio::spawn(async move {
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        loop {
            line.clear();
            if reader.read_line(&mut line).await? == 0 {
                break;
            }
            if lines.send(line.clone()).is_err() {
                break;
            }
        }
        Ok::<(), std::io::Error>(())
    });
    Ok(read)
}

pub(super) async fn status_of(entry: &Entry) -> Result<Option<Value>> {
    if entry.socket.is_none() {
        return Ok(None);
    }
    send(entry, Request::Status).await.map(Some)
}
