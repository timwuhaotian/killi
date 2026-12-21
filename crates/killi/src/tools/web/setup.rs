use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use ring::rand::SecureRandom;
use serde_json::Value;
use tokio::process::Command;

use crate::tools::OwnSession;

pub const CONTAINER: &str = "killi-searxng";
const IMAGE: &str = "searxng/searxng";
const PORT: u16 = 8888;

pub const START_TIMEOUT: Duration = Duration::from_secs(8 * 60);

const PROBE_EVERY: Duration = Duration::from_secs(1);

pub fn url() -> String {
    format!("http://localhost:{PORT}")
}

pub fn settings_path() -> PathBuf {
    crate::config::killi_home()
        .join("searxng")
        .join("settings.yml")
}

pub fn settings_yaml(secret: &str) -> String {
    format!(
        "use_default_settings: true\nserver:\n  base_url: {url}\n  secret_key: \"{secret}\"\n  limiter: false\nsearch:\n  formats:\n    - html\n    - json\n",
        url = url()
    )
}

fn secret() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    ring::rand::SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "the system's random source failed".to_string())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn run_args(settings: &Path) -> Vec<String> {
    [
        "run",
        "-d",
        "--name",
        CONTAINER,
        "--restart",
        "unless-stopped",
        "-p",
        &format!("127.0.0.1:{PORT}:8080"),
        "-v",
        &format!("{}:/etc/searxng/settings.yml:ro", settings.display()),
        IMAGE,
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

async fn docker(args: &[&str]) -> Result<String, String> {
    let run = Command::new("docker")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .own_session()
        .output()
        .await;
    match run {
        Ok(out) if out.status.success() => {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        }
        Ok(out) => {
            let said = String::from_utf8_lossy(&out.stderr)
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let said = crate::llm::truncate(&said, 300);
            if said.contains("Cannot connect") {
                Err("Docker isn't running; start it and pick SearXNG again.".to_string())
            } else {
                Err(format!("`docker {}` failed: {said}", args.join(" ")))
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Err(
            "Docker isn't installed; get it from docker.com, or use an instance you run.".into(),
        ),
        Err(e) => Err(format!("could not run docker: {e}")),
    }
}

pub async fn start_searxng() -> Result<String, String> {
    let everything = async {
        let base = url();
        if wait_ready(&base, PROBE_EVERY, Duration::from_secs(2))
            .await
            .is_ok()
        {
            return Ok(base);
        }
        docker(&["version", "--format", "{{.Server.Version}}"]).await?;
        let path = settings_path();
        let yaml = settings_yaml(&secret()?);
        crate::fs_atomic::write(&path, yaml.as_bytes(), None)
            .map_err(|e| format!("could not write {}: {e}", path.display()))?;
        if docker(&["container", "inspect", CONTAINER]).await.is_ok() {
            docker(&["restart", CONTAINER])
                .await
                .map_err(|e| format!("could not restart the container: {e}"))?;
        } else {
            let args = run_args(&path);
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            docker(&refs)
                .await
                .map_err(|e| format!("could not start the container: {e}"))?;
        }
        let base = url();
        wait_ready(&base, PROBE_EVERY, START_TIMEOUT).await?;
        Ok(base)
    };
    tokio::time::timeout(START_TIMEOUT, everything)
        .await
        .map_err(|_| format!("SearXNG did not answer within {} minutes; the first run pulls a large image, so pick it again once that is done.", START_TIMEOUT.as_secs() / 60))?
}

pub(super) async fn wait_ready(base: &str, per: Duration, budget: Duration) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .timeout(per)
        .build()
        .map_err(|e| format!("could not create an HTTP client: {e}"))?;
    let deadline = Instant::now() + budget;
    loop {
        let probe = client
            .get(format!("{}/search", base.trim_end_matches('/')))
            .query(&[("q", "searxng"), ("format", "json")])
            .send()
            .await;
        if let Ok(reply) = probe
            && reply.status().is_success()
            && let Ok(body) = reply.text().await
            && let Ok(json) = serde_json::from_str::<Value>(&body)
            && json["results"].is_array()
        {
            return Ok(());
        }
        if Instant::now() + per >= deadline {
            return Err(format!("the instance never answered at {base}."));
        }
        tokio::time::sleep(per).await;
    }
}
