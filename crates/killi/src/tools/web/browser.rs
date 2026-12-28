use super::*;

const BROWSER_TIMEOUT: Duration = Duration::from_secs(45);

fn moli() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("KILLI_MOLI")
        .map(PathBuf::from)
        .filter(|p| p.exists())
    {
        return Some(path);
    }
    #[cfg(windows)]
    let name = "moli.exe";
    #[cfg(not(windows))]
    let name = "moli";
    let local = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".local/bin").join(name))
        .filter(|path| path.exists());
    if local.is_some() {
        return local;
    }
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join(name))
            .find(|path| path.exists())
    })
}

#[cfg(windows)]
fn windows_browsers() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    for variable in [
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
        "LOCALAPPDATA",
    ] {
        if let Some(root) = std::env::var_os(variable) {
            let root = PathBuf::from(root);
            candidates.extend([
                root.join("Google/Chrome/Application/chrome.exe"),
                root.join("Microsoft/Edge/Application/msedge.exe"),
                root.join("Chromium/Application/chrome.exe"),
                root.join("BraveSoftware/Brave-Browser/Application/brave.exe"),
            ]);
        }
    }
    candidates.into_iter().find(|path| path.exists())
}

fn chrome() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("KILLI_CHROME")
        .map(PathBuf::from)
        .filter(|p| p.exists())
    {
        return Some(path);
    }
    #[cfg(target_os = "macos")]
    if let Some(path) = [
        "Google Chrome",
        "Chromium",
        "Microsoft Edge",
        "Brave Browser",
    ]
    .iter()
    .map(|name| PathBuf::from(format!("/Applications/{name}.app/Contents/MacOS/{name}")))
    .find(|path| path.exists())
    {
        return Some(path);
    }
    #[cfg(windows)]
    if let Some(path) = windows_browsers() {
        return Some(path);
    }
    #[cfg(windows)]
    const NAMES: [&str; 4] = ["chrome.exe", "chromium.exe", "msedge.exe", "brave.exe"];
    #[cfg(not(windows))]
    const NAMES: [&str; 6] = [
        "google-chrome",
        "google-chrome-stable",
        "chromium",
        "chromium-browser",
        "microsoft-edge",
        "brave-browser",
    ];
    if let Some(paths) = std::env::var_os("PATH") {
        for name in NAMES {
            if let Some(found) = std::env::split_paths(&paths)
                .map(|dir| dir.join(name))
                .find(|p| p.exists())
            {
                return Some(found);
            }
        }
    }
    #[cfg(unix)]
    if let Some(path) = [
        "/usr/bin/google-chrome",
        "/usr/bin/google-chrome-stable",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
        "/usr/bin/microsoft-edge",
        "/usr/bin/brave-browser",
        "/snap/bin/chromium",
    ]
    .into_iter()
    .map(PathBuf::from)
    .find(|path| path.exists())
    {
        return Some(path);
    }
    None
}

fn browser(url: &str, extra: &[String]) -> Result<(Command, PathBuf), String> {
    let Some(chrome) = chrome() else {
        return Err("No Chrome, Chromium, Edge or Brave found on PATH (or KILLI_CHROME).".into());
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let profile = std::env::temp_dir().join(format!("killi-chrome-{}-{nanos}", std::process::id()));
    let mut command = Command::new(chrome);
    command
        .args([
            "--headless=new",
            "--use-angle=swiftshader",
            "--disable-software-rasterizer",
            "--disable-gpu",
        ])
        .args([
            "--no-first-run",
            "--no-default-browser-check",
            "--hide-scrollbars",
            "--virtual-time-budget=8000",
        ])
        .arg(format!("--user-data-dir={}", profile.display()))
        .args(extra)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .own_session()
        .kill_on_drop(true);
    Ok((command, profile))
}

pub(super) struct Running {
    pub(super) child: tokio::process::Child,
    profile: Option<PathBuf>,
    _tracked: Option<Tracked>,
}

impl Running {
    pub(super) fn start(command: &mut Command, profile: Option<PathBuf>) -> Result<Self, String> {
        let child = command
            .spawn()
            .map_err(|e| format!("Could not run the browser: {e}"))?;
        let tracked = child.id().map(track);
        Ok(Self {
            child,
            profile,
            _tracked: tracked,
        })
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(pid) = self.child.id() {
            crate::broker::kill_tree(pid);
        }
        if let Some(profile) = &self.profile {
            let _ = std::fs::remove_dir_all(profile);
        }
    }
}

pub(super) async fn render(url: &str) -> Result<String, String> {
    if let Some(moli) = moli() {
        return moli_render(&moli, url).await;
    }
    chrome_render(url).await
}

async fn moli_fetch(
    moli: &std::path::Path,
    extra: &[&str],
    url: &str,
) -> Result<(Vec<u8>, Vec<u8>), String> {
    use tokio::io::AsyncReadExt;
    let mut command = Command::new(moli);
    command
        .arg("fetch")
        .args(extra)
        .args(["--wait", "done", "--timeout", "40000"])
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .own_session()
        .kill_on_drop(true);
    let mut browser = Running::start(&mut command, None)?;
    let mut stdout = browser.child.stdout.take().expect("piped stdout");
    let mut stderr = browser.child.stderr.take().expect("piped stderr");
    let read = async {
        let mut out = Vec::new();
        let mut chunk = [0u8; 64 * 1024];
        loop {
            match stdout.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => out.extend_from_slice(&chunk[..n]),
            }
        }
        let mut said = Vec::new();
        let _ = stderr.read_to_end(&mut said).await;
        (out, said)
    };
    let output = tokio::time::timeout(BROWSER_TIMEOUT, read)
        .await
        .map_err(|_| {
            format!(
                "Moli took more than {} s on {url}.",
                BROWSER_TIMEOUT.as_secs()
            )
        })?;
    drop(browser);
    Ok(output)
}

fn moli_said(said: &[u8]) -> String {
    let said = String::from_utf8_lossy(said);
    let said = truncate(&said, 300).trim();
    if said.is_empty() {
        String::new()
    } else {
        format!(" It said: {said}")
    }
}

async fn moli_render(moli: &std::path::Path, url: &str) -> Result<String, String> {
    let (out, said) = moli_fetch(moli, &["--dump", "html"], url).await?;
    let dom = String::from_utf8_lossy(&out).into_owned();
    if dom.trim().is_empty() {
        return Err(format!(
            "Moli returned nothing for {url}.{}",
            moli_said(&said)
        ));
    }
    Ok(dom)
}

async fn chrome_render(url: &str) -> Result<String, String> {
    use tokio::io::AsyncReadExt;
    let (mut command, profile) = browser(url, &["--dump-dom".to_string()])?;
    let mut browser = Running::start(command.stdout(Stdio::piped()), Some(profile))?;
    let mut stdout = browser.child.stdout.take().expect("piped stdout");
    let mut dom = Vec::new();
    let read = async {
        let mut chunk = [0u8; 64 * 1024];
        loop {
            match stdout.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => dom.extend_from_slice(&chunk[..n]),
            }
            if dom.trim_ascii_end().ends_with(b"</html>") {
                break;
            }
        }
    };
    let timed_out = tokio::time::timeout(BROWSER_TIMEOUT, read).await.is_err();
    drop(browser);
    let dom = String::from_utf8_lossy(&dom).into_owned();
    match (dom.trim().is_empty(), timed_out) {
        (true, true) => Err(format!(
            "The browser took more than {} s on {url}.",
            BROWSER_TIMEOUT.as_secs()
        )),
        (true, false) => Err(format!("The browser returned nothing for {url}.")),
        _ => Ok(dom),
    }
}

async fn capture(url: &str, file: &std::path::Path) -> Result<(), String> {
    if let Some(moli) = moli() {
        return moli_capture(&moli, url, file).await;
    }
    chrome_capture(url, file).await
}

async fn moli_capture(
    moli: &std::path::Path,
    url: &str,
    file: &std::path::Path,
) -> Result<(), String> {
    let (png, said) = moli_fetch(moli, &["--layout", "--dump", "screenshot"], url).await?;
    if png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return std::fs::write(file, &png)
            .map_err(|e| format!("Could not save the screenshot of {url}: {e}"));
    }
    Err(format!(
        "Moli made no screenshot of {url}.{}",
        moli_said(&said)
    ))
}

async fn chrome_capture(url: &str, file: &std::path::Path) -> Result<(), String> {
    let extra = [
        format!("--screenshot={}", file.display()),
        "--window-size=1280,900".to_string(),
    ];
    let (mut command, profile) = browser(url, &extra)?;
    let mut browser = Running::start(&mut command, Some(profile))?;
    let started = std::time::Instant::now();
    let mut last = 0;
    loop {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let size = std::fs::metadata(file).map_or(0, |m| m.len());
        if size > 0 && size == last {
            break Ok(());
        }
        last = size;
        if browser
            .child
            .try_wait()
            .is_ok_and(|status| status.is_some())
        {
            break if file.exists() {
                Ok(())
            } else {
                Err(format!("The browser made no screenshot of {url}."))
            };
        }
        if started.elapsed() > BROWSER_TIMEOUT {
            break Err(format!(
                "The browser took more than {} s on {url}.",
                BROWSER_TIMEOUT.as_secs()
            ));
        }
    }
}

pub(super) struct Temp(pub(super) PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(super) async fn screenshot(ctx: &Context, url: &str) -> Output {
    if !ctx.images.get() {
        return Output::error("This model can't see images, so a screenshot is no use.");
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let file =
        Temp(std::env::temp_dir().join(format!("killi-shot-{}-{nanos}.png", std::process::id())));
    match capture(url, &file.0).await {
        Ok(()) => {
            let mut output = files::read_image(ctx, url, &file.0, "image/png").await;
            if !output.is_error {
                output.text =
                    format!("Screenshot of {url} (top of the page); it is attached below.");
            }
            output
        }
        Err(e) => Output::error(e),
    }
}
