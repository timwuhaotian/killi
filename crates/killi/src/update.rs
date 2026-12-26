use std::fs;
use std::future::Future;
use std::io::{IsTerminal, Write};
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use futures_util::StreamExt;

use crate::tui::banner;
use crate::tui::megabytes;
use crate::tui::text::{DIM, LAGOON, RESET, plain, width, wrap};

pub(crate) mod notes;

const RELEASES_URL: &str = "https://raw.githubusercontent.com/timwuhaotian/killi/main/releases";

const SITE: &str = "https://raw.githubusercontent.com/timwuhaotian/killi";

#[cfg(target_os = "macos")]
const BINARY: &str = "killi-arm64";
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const BINARY: &str = "killi-linux-x64";
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const BINARY: &str = "killi-linux-arm64";
#[cfg(not(any(
    target_os = "macos",
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )
)))]
const BINARY: &str = "killi-linux-x64";
#[cfg(target_os = "macos")]
const SHA_KEY: &str = "sha256-arm64";
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const SHA_KEY: &str = "sha256-linux-x64";
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const SHA_KEY: &str = "sha256-linux-arm64";
#[cfg(not(any(
    target_os = "macos",
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )
)))]
const SHA_KEY: &str = "sha256-linux-x64";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const READ_TIMEOUT: Duration = Duration::from_secs(30);

const ATTEMPTS: u32 = 3;

const MAX_DOWNLOAD: u64 = 64 * 1024 * 1024;

const FRAME: Duration = Duration::from_millis(100);

const SPEED_WINDOW: Duration = Duration::from_millis(500);

const BAR: usize = 24;
const MIN_BAR: usize = 8;

pub async fn update() -> Result<()> {
    let mut status = Status::new();

    tokio::select! {
        result = run(&mut status) => result,
        _ = tokio::signal::ctrl_c() => Err(anyhow!("cancelled")),
    }
}

async fn run(status: &mut Status) -> Result<()> {
    let base = releases_url();
    let http = http_client()?;
    let (version, sha256) = status
        .during("checking", "for updates", latest(&http, &base))
        .await?;
    let current = env!("CARGO_PKG_VERSION");
    if parse(&version) <= parse(current) {
        status.finish(&format!("killi {current} is up to date."));
        return Ok(());
    }
    let exe = install_with(status, &http, &base, &version, &sha256).await?;
    status.finish(&format!(
        "Updated killi {current} → {version} ({}).",
        exe.display()
    ));
    Ok(())
}

fn releases_url() -> String {
    std::env::var("KILLI_RELEASES_URL").unwrap_or_else(|_| RELEASES_URL.to_string())
}

async fn install_with(
    status: &mut Status,
    http: &reqwest::Client,
    base: &str,
    version: &str,
    sha256: &str,
) -> Result<std::path::PathBuf> {
    let exe = fs::canonicalize(std::env::current_exe()?)?;
    let staging = exe.with_file_name(format!(".killi-update-{}", std::process::id()));
    let bytes = download(
        status,
        http,
        &format!("{}/{BINARY}", releases(base, version)),
        version,
    )
    .await?;
    stage(&staging, &bytes)?;
    let (sha256, version) = (sha256.to_string(), version.to_string());
    let (staged, target) = (staging.clone(), exe.clone());

    let result = tokio::task::spawn_blocking(move || {
        verify_and_install(&staged, &sha256, &version, &target)
    })
    .await
    .map_err(|e| anyhow!("the install check stopped: {e}"))
    .and_then(|result| result);
    if result.is_err() {
        let _ = fs::remove_file(&staging);
    }
    result.map(|()| exe)
}

fn stage(staging: &std::path::Path, bytes: &[u8]) -> Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(staging)
        .with_context(|| format!("could not create {}", staging.display()))?;
    if let Err(error) = file.write_all(bytes) {
        let _ = fs::remove_file(staging);
        return Err(error).with_context(|| format!("could not write {}", staging.display()));
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    sha256: String,

    pub notes: Vec<notes::Section>,
}

#[cfg(test)]
impl Release {
    pub fn sample(version: &str) -> Self {
        Self {
            version: version.into(),
            sha256: String::new(),
            notes: Vec::new(),
        }
    }
}

pub async fn check() -> Result<Option<Release>> {
    check_at(&http_client()?, &releases_url(), env!("CARGO_PKG_VERSION")).await
}

async fn check_at(http: &reqwest::Client, base: &str, current: &str) -> Result<Option<Release>> {
    let (version, sha256) = latest(http, base).await?;
    if parse(&version) <= parse(current) {
        return Ok(None);
    }
    let notes = match changelog(http, base).await {
        Ok(text) => notes::between(&text, current, &version),
        Err(_) => Vec::new(),
    };
    Ok(Some(Release {
        version,
        sha256,
        notes,
    }))
}

pub async fn install(release: Release) -> Result<()> {
    let base = releases_url();
    let http = http_client()?;
    let mut status = Status::silent();
    install_with(&mut status, &http, &base, &release.version, &release.sha256)
        .await
        .map(|_| ())
}

async fn changelog(http: &reqwest::Client, base: &str) -> Result<String> {
    let url = reqwest::Url::parse(&format!("{}/", base.trim_end_matches('/')))?
        .join("../CHANGELOG.md")?;
    let mut attempt = 0;
    loop {
        attempt += 1;
        let fetched = async {
            http.get(url.clone())
                .send()
                .await?
                .error_for_status()?
                .text()
                .await
                .map_err(anyhow::Error::from)
        }
        .await;
        match fetched {
            Ok(text) => return Ok(text),
            Err(error) if attempt < ATTEMPTS && retryable(&error) => {
                tokio::time::sleep(backoff(attempt)).await;
            }
            Err(error) => {
                return Err(error.context(format!("could not fetch the changelog at {url}")));
            }
        }
    }
}

fn retryable(error: &anyhow::Error) -> bool {
    let Some(error) = error.downcast_ref::<reqwest::Error>() else {
        return false;
    };
    error.is_timeout()
        || error.is_connect()
        || error.is_request()
        || error.is_body()
        || error.status().is_some_and(|status| {
            status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS
        })
}

fn backoff(attempt: u32) -> Duration {
    Duration::from_secs(1 << (attempt - 1))
}

fn releases(base: &str, version: &str) -> String {
    if base != RELEASES_URL {
        return base.to_string();
    }
    format!("{SITE}/refs/tags/v{version}/releases")
}

async fn latest(http: &reqwest::Client, base: &str) -> Result<(String, String)> {
    if base != RELEASES_URL {
        return manifest(http, base).await;
    }

    let (version, _) = manifest(http, base).await?;
    let (tagged, sha256) = manifest(http, &releases(base, &version)).await?;
    if tagged != version {
        bail!("the release tag for {version} serves {tagged}; refusing the update");
    }
    Ok((version, sha256))
}

async fn manifest(http: &reqwest::Client, base: &str) -> Result<(String, String)> {
    let url = format!("{base}/latest.toml");
    let mut attempt = 0;
    let text = loop {
        attempt += 1;
        let fetched = async {
            http.get(&url)
                .send()
                .await?
                .error_for_status()?
                .text()
                .await
                .map_err(anyhow::Error::from)
        }
        .await;
        match fetched {
            Ok(text) => break text,
            Err(error) if attempt < ATTEMPTS && retryable(&error) => {
                tokio::time::sleep(backoff(attempt)).await;
            }
            Err(error) => {
                return Err(error.context(format!("could not check for updates at {url}")));
            }
        }
    };
    let table: toml::Table = toml::from_str(&text).context("invalid latest.toml")?;
    let field = |key: &str| {
        table
            .get(key)
            .and_then(toml::Value::as_str)
            .map(str::to_string)
    };
    let (Some(version), Some(sha256)) =
        (field("version"), field(SHA_KEY).or_else(|| field("sha256")))
    else {
        bail!("latest.toml needs `version` and `{SHA_KEY}`");
    };
    Ok((version, sha256))
}

fn http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(READ_TIMEOUT)
        .build()
        .context("could not create an HTTP client")
}

async fn download(
    status: &mut Status,
    http: &reqwest::Client,
    url: &str,
    version: &str,
) -> Result<Vec<u8>> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        match download_once(status, http, url, version).await {
            Ok(bytes) => return Ok(bytes),
            Err(error) if attempt < ATTEMPTS && retryable(&error) => {
                status
                    .during("downloading", version, tokio::time::sleep(backoff(attempt)))
                    .await;
            }
            Err(error) => return Err(error.context(format!("could not download {url}"))),
        }
    }
}

async fn download_once(
    status: &mut Status,
    http: &reqwest::Client,
    url: &str,
    version: &str,
) -> Result<Vec<u8>> {
    let response = status
        .during("downloading", version, http.get(url).send())
        .await?
        .error_for_status()?;
    let total = response.content_length();
    let mut stream = response.bytes_stream();
    let mut bytes = Vec::new();
    let began = Instant::now();
    let mut tick = tokio::time::interval(FRAME);
    loop {
        tokio::select! {
            chunk = stream.next() => match chunk {
                Some(chunk) => {
                bytes.extend_from_slice(&chunk?);
                if bytes.len() as u64 > MAX_DOWNLOAD {
                    bail!("the download passed the {} MB limit; refusing it", MAX_DOWNLOAD / 1024 / 1024);
                }
            }
                None => return Ok(bytes),
            },
            _ = tick.tick() => {
                let done = bytes.len() as u64;
                let per_second = (u128::from(done) * 1000 / began.elapsed().max(SPEED_WINDOW).as_millis()) as u64;
                status.draw("downloading", version, Some(Transfer { done, total, per_second }));
            }
        }
    }
}

fn verify_and_install(
    staging: &std::path::Path,
    sha256: &str,
    version: &str,
    exe: &std::path::Path,
) -> Result<()> {
    let bytes =
        fs::read(staging).with_context(|| format!("could not read {}", staging.display()))?;
    let digest = ring::digest::digest(&ring::digest::SHA256, &bytes);
    let actual: String = digest
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if !actual.eq_ignore_ascii_case(sha256) {
        bail!("checksum mismatch: expected {sha256}, downloaded {actual}");
    }
    fs::set_permissions(staging, fs::Permissions::from_mode(0o755))?;
    check_version(staging, version)?;
    fs::rename(staging, exe).with_context(|| format!("could not replace {}", exe.display()))
}

fn check_version(staging: &std::path::Path, expected: &str) -> Result<()> {
    let output = Command::new(staging).arg("--version").output()?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    if output.status.success() && text.trim() == format!("killi {expected}") {
        return Ok(());
    }
    bail!("the download reports {text:?} instead of version {expected}; refusing to install it")
}

fn parse(version: &str) -> Vec<u64> {
    version
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

#[derive(Clone, Copy)]
struct Transfer {
    done: u64,
    total: Option<u64>,
    per_second: u64,
}

struct Status {
    live: bool,
    started: Instant,
    drawn: bool,
}

impl Status {
    fn new() -> Self {
        let live = std::io::stderr().is_terminal()
            && std::env::var("TERM").is_ok_and(|term| term != "dumb");
        Self {
            live,
            started: Instant::now(),
            drawn: false,
        }
    }

    fn silent() -> Self {
        Self {
            live: false,
            started: Instant::now(),
            drawn: false,
        }
    }

    fn draw(&mut self, word: &str, detail: &str, transfer: Option<Transfer>) {
        if !self.live {
            return;
        }
        let frame = (self.started.elapsed().as_millis() / FRAME.as_millis()) as usize;
        let columns = crossterm::terminal::size().map_or(80, |(columns, _)| usize::from(columns));
        let line = plain(&live_line(frame, word, detail, transfer, columns)).into_owned();
        let _ = std::io::stderr()
            .write_all(format!("\x1b[?2026h\x1b[?25l\r\x1b[2K{line}\x1b[?2026l").as_bytes());
        self.drawn = true;
    }

    fn clear(&mut self) {
        if std::mem::take(&mut self.drawn) {
            let _ = std::io::stderr().write_all(b"\r\x1b[2K\x1b[?25h");
        }
    }

    async fn during<T>(&mut self, word: &str, detail: &str, work: impl Future<Output = T>) -> T {
        let mut tick = tokio::time::interval(FRAME);
        tokio::pin!(work);
        loop {
            tokio::select! {
                output = &mut work => return output,
                _ = tick.tick() => self.draw(word, detail, None),
            }
        }
    }

    fn finish(&mut self, message: &str) {
        self.clear();
        if self.live {
            println!("{}", plain(&format!("{LAGOON}✓{RESET} {message}")));
        } else {
            println!("{message}");
        }
    }
}

impl Drop for Status {
    fn drop(&mut self) {
        self.clear();
    }
}

fn live_line(
    frame: usize,
    word: &str,
    detail: &str,
    transfer: Option<Transfer>,
    columns: usize,
) -> String {
    let room = columns.saturating_sub(1 + width(detail) + usize::from(!detail.is_empty()));
    let mut line = banner::working_island(frame, word, room);
    if !detail.is_empty() {
        line.push_str(&format!(" {detail}"));
    }
    if let Some(transfer) = transfer {
        line.push_str(&progress(
            transfer,
            columns.saturating_sub(1 + width(&line)),
        ));
    }
    wrap(&line, columns.saturating_sub(1))
        .into_iter()
        .next()
        .unwrap_or_default()
}

fn progress(
    Transfer {
        done,
        total,
        per_second,
    }: Transfer,
    room: usize,
) -> String {
    let sizes = match total {
        Some(total) => format!("{} / {}", megabytes(done), megabytes(total)),
        None => megabytes(done),
    };
    let mut figures = vec![sizes, format!("{DIM}{}/s{RESET}", megabytes(per_second))];
    let cells = |figures: &[String]| {
        room.saturating_sub(
            2 + figures
                .iter()
                .map(|figure| 2 + width(figure))
                .sum::<usize>(),
        )
        .min(BAR)
    };
    while total.is_some() && cells(&figures) < MIN_BAR && figures.pop().is_some() {}
    let mut out = String::new();
    if let Some(total) = total.filter(|_| cells(&figures) >= MIN_BAR) {
        out.push_str(&format!(
            "  {}",
            banner::bar(done as f32 / total.max(1) as f32, cells(&figures))
        ));
    }
    for figure in figures {
        out.push_str(&format!("  {figure}"));
    }
    out
}

#[cfg(test)]
mod tests;
