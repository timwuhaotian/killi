use std::fs;
use std::future::Future;
use std::io::{IsTerminal, Write};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::time::{Duration, Instant};

#[cfg(windows)]
use base64::Engine;

use anyhow::{Context, Result, anyhow, bail};
use futures_util::StreamExt;

use crate::tui::banner;
use crate::tui::megabytes;
use crate::tui::text::{DIM, LAGOON, RESET, plain, width, wrap};

pub(crate) mod notes;

const API_URL: &str = "https://api.github.com/repos/timwuhaotian/killi/releases/latest";

const RELEASES_URL: &str = "https://raw.githubusercontent.com/timwuhaotian/killi/main/releases";

const SITE: &str = "https://raw.githubusercontent.com/timwuhaotian/killi";

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const BINARY: &str = "killi-arm64";
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
const BINARY: &str = "killi-macos-x64";
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const BINARY: &str = "killi-linux-x64";
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const BINARY: &str = "killi-linux-arm64";
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
const BINARY: &str = "killi-windows-x64.exe";
#[cfg(all(target_os = "windows", target_arch = "aarch64"))]
const BINARY: &str = "killi-windows-arm64.exe";
#[cfg(not(any(
    all(
        target_os = "macos",
        any(target_arch = "aarch64", target_arch = "x86_64")
    ),
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(
        target_os = "windows",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )
)))]
compile_error!(
    "updates support only macOS arm64/x86_64, Linux x86_64/aarch64 and Windows x86_64/aarch64"
);
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const SHA_KEY: &str = "sha256-arm64";
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
const SHA_KEY: &str = "sha256-macos-x64";
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const SHA_KEY: &str = "sha256-linux-x64";
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const SHA_KEY: &str = "sha256-linux-arm64";
#[cfg(all(target_os = "windows", target_arch = "x86_64"))]
const SHA_KEY: &str = "sha256-windows-x64";
#[cfg(all(target_os = "windows", target_arch = "aarch64"))]
const SHA_KEY: &str = "sha256-windows-arm64";
#[cfg(not(any(
    all(
        target_os = "macos",
        any(target_arch = "aarch64", target_arch = "x86_64")
    ),
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(
        target_os = "windows",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )
)))]
const SHA_KEY: &str = "sha256-linux-x64";

#[cfg(test)]
fn asset_name(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("macos", "aarch64") => Some("killi-arm64"),
        ("macos", "x86_64") => Some("killi-macos-x64"),
        ("linux", "x86_64") => Some("killi-linux-x64"),
        ("linux", "aarch64") => Some("killi-linux-arm64"),
        ("windows", "x86_64") => Some("killi-windows-x64.exe"),
        ("windows", "aarch64") => Some("killi-windows-arm64.exe"),
        _ => None,
    }
}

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
    let latest = status
        .during("checking", "for updates", latest_release(&http, &base))
        .await?;
    let current = env!("CARGO_PKG_VERSION");
    if parse(&latest.version) <= parse(current) {
        status.finish(&format!("killi {current} is up to date."));
        return Ok(());
    }
    let version = latest.version.clone();
    let exe = install_with(status, &http, latest).await?;
    status.finish(&format!(
        "Updated killi {current} → {version} ({}).",
        exe.display()
    ));
    Ok(())
}

fn releases_url() -> String {
    std::env::var("KILLI_RELEASES_URL").unwrap_or_else(|_| API_URL.to_string())
}

async fn install_with(
    status: &mut Status,
    http: &reqwest::Client,
    latest: Latest,
) -> Result<std::path::PathBuf> {
    let exe = fs::canonicalize(std::env::current_exe()?)?;
    let staging = exe.with_file_name(format!(".killi-update-{}", std::process::id()));
    #[cfg(windows)]
    let staging = staging.with_extension("exe");
    let bytes = download(status, http, &latest.download_url, &latest.version).await?;
    stage(&staging, &bytes)?;
    let (sha256, version) = (latest.sha256, latest.version);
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
struct Latest {
    version: String,
    sha256: String,
    download_url: String,
}

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    sha256: String,
    download_url: String,

    pub notes: Vec<notes::Section>,
}

#[cfg(test)]
impl Release {
    pub fn sample(version: &str) -> Self {
        Self {
            version: version.into(),
            sha256: String::new(),
            download_url: String::new(),
            notes: Vec::new(),
        }
    }
}

pub async fn check() -> Result<Option<Release>> {
    check_at(&http_client()?, &releases_url(), env!("CARGO_PKG_VERSION")).await
}

async fn check_at(http: &reqwest::Client, base: &str, current: &str) -> Result<Option<Release>> {
    let latest = latest_release(http, base).await?;
    if parse(&latest.version) <= parse(current) {
        return Ok(None);
    }
    let version = latest.version.clone();
    let notes = match changelog(http, base).await {
        Ok(text) => notes::between(&text, current, &version),
        Err(_) => Vec::new(),
    };
    Ok(Some(Release {
        version,
        sha256: latest.sha256,
        download_url: latest.download_url,
        notes,
    }))
}

pub async fn install(release: Release) -> Result<()> {
    let http = http_client()?;
    let mut status = Status::silent();
    install_with(
        &mut status,
        &http,
        Latest {
            version: release.version,
            sha256: release.sha256,
            download_url: release.download_url,
        },
    )
    .await
    .map(|_| ())
}

fn changelog_url(base: &str) -> Result<reqwest::Url> {
    if base == API_URL {
        return Ok(reqwest::Url::parse(&format!("{SITE}/main/CHANGELOG.md"))?);
    }
    Ok(
        reqwest::Url::parse(&format!("{}/", base.trim_end_matches('/')))?
            .join("../CHANGELOG.md")?,
    )
}

async fn changelog(http: &reqwest::Client, base: &str) -> Result<String> {
    let url = changelog_url(base)?;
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

async fn latest_release(http: &reqwest::Client, base: &str) -> Result<Latest> {
    if base == API_URL {
        return api_latest(http, API_URL).await;
    }
    let (version, sha256) = manifest(http, base).await?;
    let download_url = format!("{}/{BINARY}", releases(base, &version));
    Ok(Latest {
        version,
        sha256,
        download_url,
    })
}

#[derive(serde::Deserialize)]
struct ApiRelease {
    tag_name: String,
    assets: Vec<ApiAsset>,
}

#[derive(serde::Deserialize)]
struct ApiAsset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
}

async fn api_latest(http: &reqwest::Client, url: &str) -> Result<Latest> {
    let mut attempt = 0;
    let text = loop {
        attempt += 1;
        let fetched = async {
            http.get(url)
                .header("Accept", "application/vnd.github+json")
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
    let release: ApiRelease =
        serde_json::from_str(&text).context("invalid GitHub release metadata")?;
    let version = release
        .tag_name
        .strip_prefix('v')
        .unwrap_or(&release.tag_name)
        .to_string();
    let mut parts = version.split('.');
    let valid = [parts.next(), parts.next(), parts.next()]
        .into_iter()
        .all(|part| {
            part.is_some_and(|part| {
                !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit())
            })
        })
        && parts.next().is_none();
    if !valid {
        bail!("the GitHub release has an invalid version tag");
    }
    let mut matches = release
        .assets
        .into_iter()
        .filter(|asset| asset.name == BINARY);
    let asset = matches
        .next()
        .ok_or_else(|| anyhow!("the GitHub release has no {BINARY} asset"))?;
    if matches.next().is_some() {
        bail!("the GitHub release has more than one {BINARY} asset");
    }
    let digest = asset
        .digest
        .and_then(|digest| digest.strip_prefix("sha256:").map(str::to_string))
        .filter(|digest| digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .ok_or_else(|| anyhow!("the {BINARY} asset needs a sha256:<64 hex> digest"))?;
    if reqwest::Url::parse(&asset.browser_download_url).map_or(true, |url| {
        url.scheme() != "https" || url.host_str().is_none()
    }) {
        bail!("the {BINARY} asset has no valid HTTPS download URL");
    }
    Ok(Latest {
        version,
        sha256: digest,
        download_url: asset.browser_download_url,
    })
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
        .user_agent(crate::llm::USER_AGENT)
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
    #[cfg(unix)]
    fs::set_permissions(staging, fs::Permissions::from_mode(0o755))?;
    check_version(staging, version)?;
    #[cfg(windows)]
    {
        replace_windows(staging, exe)?;
        Ok(())
    }
    #[cfg(unix)]
    fs::rename(staging, exe).with_context(|| format!("could not replace {}", exe.display()))
}

#[cfg(windows)]
fn replace_windows(staging: &std::path::Path, exe: &std::path::Path) -> Result<()> {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let backup = exe.with_file_name(format!(
        ".killi-update-{}-{nonce}.old.exe",
        std::process::id()
    ));
    fs::rename(exe, &backup).with_context(|| format!("could not back up {}", exe.display()))?;
    if let Err(error) = fs::rename(staging, exe) {
        if let Err(restore) = fs::rename(&backup, exe) {
            return Err(error).context(format!(
                "could not replace {}; restoring the previous executable also failed: {restore}; backup is {}",
                exe.display(),
                backup.display()
            ));
        }
        return Err(error).with_context(|| format!("could not replace {}", exe.display()));
    }
    let _ = schedule_backup_cleanup(&backup);
    Ok(())
}

#[cfg(windows)]
fn schedule_backup_cleanup(backup: &std::path::Path) -> std::io::Result<()> {
    let path = backup.as_os_str().to_string_lossy().replace('\'', "''");
    let script = format!(
        "$p = '{path}'; try {{ Wait-Process -Id {} -ErrorAction Stop }} catch {{}}; for ($i = 0; $i -lt 100; $i++) {{ if (-not (Test-Path -LiteralPath $p)) {{ exit 0 }}; Start-Sleep -Milliseconds 200; Remove-Item -LiteralPath $p -Force -ErrorAction SilentlyContinue }}",
        std::process::id()
    );
    let encoded_script: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(encoded_script);
    Command::new(crate::broker::system_command("powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &encoded])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(0x0800_0000)
        .spawn()
        .map(|_| ())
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
