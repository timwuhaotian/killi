use super::*;

#[cfg(unix)]
#[test]
fn only_the_published_version_is_installed() {
    let tmp = crate::test_temp::TempDir::new("killi-update-version");
    let right = tmp.join("killi-right");
    let wrong = tmp.join("killi-wrong");
    std::fs::write(&right, "#!/bin/sh\necho 'killi 0.2.31'\n").unwrap();
    std::fs::write(&wrong, "#!/bin/sh\necho 'something else'\n").unwrap();
    for path in [&right, &wrong] {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert!(super::check_version(&right, "0.2.31").is_ok());
    let longer = tmp.join("killi-longer");
    std::fs::write(&longer, "#!/bin/sh\necho 'killi 0.2.310'\n").unwrap();
    std::fs::set_permissions(&longer, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        super::check_version(&longer, "0.2.31").is_err(),
        "a version that only starts with the expected one is not it"
    );
    let err = super::check_version(&wrong, "0.2.31")
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("something else") && err.contains("0.2.31"),
        "{err}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_download_past_the_limit_is_refused() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut discard = [0u8; 1024];
        let _ = socket.read(&mut discard).await;
        let _ = socket
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/octet-stream\r\n\r\n")
            .await;
        let chunk = vec![b'a'; 1024 * 1024];
        for _ in 0..70 {
            if socket.write_all(&chunk).await.is_err() {
                return;
            }
        }
    });
    let http = super::http_client().unwrap();
    let mut status = super::Status::new();
    let err = format!(
        "{:#}",
        super::download(&mut status, &http, &url, "9.9.9")
            .await
            .unwrap_err()
    );
    assert!(err.contains("64 MB"), "{err}");
}

async fn serve(responses: Vec<String>) -> String {
    let (url, requests) = serve_capturing(responses).await;
    drop(requests);
    url
}

async fn serve_capturing(responses: Vec<String>) -> (String, tokio::task::JoinHandle<Vec<String>>) {
    use tokio::io::AsyncWriteExt;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let requests = tokio::spawn(async move {
        let mut heads = Vec::new();
        for response in responses {
            let (mut socket, _) = listener.accept().await.unwrap();
            heads.push(read_head(&mut socket).await);
            let _ = socket.write_all(response.as_bytes()).await;
        }
        heads
    });
    (url, requests)
}

async fn read_head(socket: &mut tokio::net::TcpStream) -> String {
    use tokio::io::AsyncReadExt;

    let mut head = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        match socket.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                head.extend_from_slice(&chunk[..n]);
                if head.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
        }
    }
    String::from_utf8_lossy(&head).to_string()
}

fn respond(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[tokio::test(flavor = "current_thread")]
async fn a_504_checking_for_updates_is_retried() {
    let base = serve(vec![
        respond("504 Gateway Timeout", ""),
        respond("504 Gateway Timeout", ""),
        respond("200 OK", "version = \"9.9.9\"\nsha256 = \"abc\"\n"),
    ])
    .await;
    let http = super::http_client().unwrap();
    let latest = super::latest_release(&http, &base).await.unwrap();
    assert_eq!(latest.version, "9.9.9");
    assert_eq!(latest.sha256, "abc");
}

#[tokio::test(flavor = "current_thread")]
async fn a_504_download_is_retried_from_the_start() {
    let base = serve(vec![
        respond("504 Gateway Timeout", ""),
        respond("200 OK", "bin"),
    ])
    .await;
    let http = super::http_client().unwrap();
    let mut status = super::Status::new();
    let bytes = super::download(
        &mut status,
        &http,
        &format!("{base}/{}", super::BINARY),
        "9.9.9",
    )
    .await
    .unwrap();
    assert_eq!(bytes, b"bin");
}

#[tokio::test(flavor = "current_thread")]
async fn a_404_is_not_retried() {
    let base = serve(vec![respond("404 Not Found", "")]).await;
    let http = super::http_client().unwrap();
    let err = super::latest_release(&http, &base).await.unwrap_err();
    assert!(
        format!("{err:#}").contains("could not check for updates"),
        "{err:#}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_newer_release_comes_with_the_changelog_above_the_releases_folder() {
    use tokio::io::AsyncWriteExt;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/main/releases", listener.local_addr().unwrap());
    let changelog =
        "# Changelog\n\n## 0.2.0 — 2026-11-09\n\n- New.\n\n## 0.1.0 — 2026-11-08\n\n- Old.\n";
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let request = read_head(&mut socket).await;
            let response = if request.starts_with("GET /main/releases/latest.toml ") {
                respond("200 OK", "version = \"0.2.0\"\nsha256 = \"abc\"\n")
            } else if request.starts_with("GET /main/CHANGELOG.md ") {
                respond("200 OK", changelog)
            } else {
                respond("404 Not Found", "")
            };
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    let http = super::http_client().unwrap();
    let release = super::check_at(&http, &base, "0.1.0")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(release.version, "0.2.0");
    assert_eq!(
        release.notes,
        vec![super::notes::Section {
            heading: "0.2.0 — 2026-11-09".into(),
            body: "- New.".into(),
        }]
    );
    assert!(
        super::check_at(&http, &base, "0.2.0")
            .await
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_wrong_checksum_names_the_downloaded_hash() {
    let tmp = crate::test_temp::TempDir::new("killi-update-checksum");
    let staging = tmp.join("staged");
    let target = tmp.join("killi");
    std::fs::write(&staging, "abc").unwrap();
    let err = super::verify_and_install(&staging, "00", "9.9.9", &target)
        .unwrap_err()
        .to_string();

    assert!(
        err.contains("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
            && err.contains("expected 00"),
        "{err}"
    );
    assert!(!target.exists());
    assert!(
        staging.exists(),
        "a refused install leaves the staged file to the caller"
    );
}

#[test]
fn versions_compare_numerically() {
    assert!(super::parse("0.10.0") > super::parse("0.9.3"));
    assert!(super::parse("0.1.0") == super::parse("0.1.0"));
}

#[test]
fn the_binary_name_matches_the_host() {
    assert_eq!(
        super::BINARY,
        super::asset_name(std::env::consts::OS, std::env::consts::ARCH).unwrap()
    );
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    assert_eq!(super::BINARY, "killi-arm64");
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    assert_eq!(super::BINARY, "killi-macos-x64");
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    assert_eq!(super::BINARY, "killi-linux-x64");
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    assert_eq!(super::BINARY, "killi-linux-arm64");
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    assert_eq!(super::SHA_KEY, "sha256-arm64");
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    assert_eq!(super::SHA_KEY, "sha256-macos-x64");
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    assert_eq!(super::SHA_KEY, "sha256-linux-x64");
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    assert_eq!(super::SHA_KEY, "sha256-linux-arm64");
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    assert_eq!(super::BINARY, "killi-windows-x64.exe");
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    assert_eq!(super::BINARY, "killi-windows-arm64.exe");
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    assert_eq!(super::SHA_KEY, "sha256-windows-x64");
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    assert_eq!(super::SHA_KEY, "sha256-windows-arm64");
}

#[test]
fn platform_asset_names_are_explicit() {
    for (os, arch, expected) in [
        ("macos", "aarch64", Some("killi-arm64")),
        ("macos", "x86_64", Some("killi-macos-x64")),
        ("linux", "x86_64", Some("killi-linux-x64")),
        ("linux", "aarch64", Some("killi-linux-arm64")),
        ("macos", "x86", None),
        ("linux", "arm", None),
        ("windows", "x86_64", Some("killi-windows-x64.exe")),
        ("windows", "aarch64", Some("killi-windows-arm64.exe")),
        ("windows", "x86", None),
    ] {
        assert_eq!(super::asset_name(os, arch), expected, "{os}/{arch}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn latest_prefers_the_per_binary_checksum() {
    let body = format!(
        "version = \"9.9.9\"\n{} = \"per-binary\"\nsha256 = \"legacy\"\n",
        super::SHA_KEY
    );
    let base = serve(vec![respond("200 OK", &body)]).await;
    let http = super::http_client().unwrap();
    let latest = super::latest_release(&http, &base).await.unwrap();
    assert_eq!(latest.version, "9.9.9");
    assert_eq!(latest.sha256, "per-binary");
}

#[tokio::test(flavor = "current_thread")]
async fn latest_falls_back_to_the_legacy_checksum() {
    let base = serve(vec![respond(
        "200 OK",
        "version = \"9.9.9\"\nsha256 = \"legacy\"\n",
    )])
    .await;
    let http = super::http_client().unwrap();
    let latest = super::latest_release(&http, &base).await.unwrap();
    assert_eq!(latest.version, "9.9.9");
    assert_eq!(latest.sha256, "legacy");
}

#[test]
fn updates_are_read_at_the_release_tag_unless_overridden() {
    assert_eq!(
        super::releases(super::RELEASES_URL, "0.9.34"),
        "https://raw.githubusercontent.com/timwuhaotian/killi/refs/tags/v0.9.34/releases"
    );
    let mirror = "http://127.0.0.1:1/main/releases";
    assert_eq!(super::releases(mirror, "0.9.34"), mirror);
}

fn api_asset(name: &str, digest: Option<&str>) -> serde_json::Value {
    let mut asset = serde_json::json!({
        "name": name,
        "browser_download_url": format!("https://downloads.example/{name}"),
    });
    if let Some(digest) = digest {
        asset["digest"] = serde_json::json!(digest);
    }
    asset
}

fn api_response(tag: &str, assets: serde_json::Value) -> String {
    respond(
        "200 OK",
        &serde_json::json!({"tag_name": tag, "assets": assets}).to_string(),
    )
}

#[tokio::test(flavor = "current_thread")]
async fn github_latest_selects_the_host_asset_and_strips_the_tag_prefix() {
    let digest = "a".repeat(64);
    let mut assets: Vec<_> = [
        "killi-arm64",
        "killi-macos-x64",
        "killi-linux-x64",
        "killi-linux-arm64",
        "killi-windows-x64.exe",
        "killi-windows-arm64.exe",
    ]
    .into_iter()
    .filter(|name| *name != super::BINARY)
    .map(|name| api_asset(name, None))
    .collect();
    assets.push(api_asset(super::BINARY, Some(&format!("sha256:{digest}"))));
    assets.push(api_asset("source.tar.gz", None));
    let body = api_response("v9.9.9", serde_json::json!(assets));
    let (url, requests) = serve_capturing(vec![body]).await;
    let latest = super::api_latest(&super::http_client().unwrap(), &url)
        .await
        .unwrap();
    assert_eq!(latest.version, "9.9.9");
    assert_eq!(latest.sha256, digest);
    assert_eq!(
        latest.download_url,
        format!("https://downloads.example/{}", super::BINARY)
    );
    assert!(requests.await.unwrap()[0].starts_with("GET / "));
}

#[tokio::test(flavor = "current_thread")]
async fn github_latest_refuses_a_release_without_the_host_asset() {
    let body = api_response("v9.9.9", serde_json::json!([api_asset("other", None)]));
    let url = serve(vec![body]).await;
    let err = super::api_latest(&super::http_client().unwrap(), &url)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains(super::BINARY), "{err}");
}

#[tokio::test(flavor = "current_thread")]
async fn github_latest_requires_a_valid_sha256_digest() {
    for digest in [
        None,
        Some(""),
        Some(&"a".repeat(64)),
        Some("sha1:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
        Some("sha256:abc"),
        Some("sha256:zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"),
        Some("sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
    ] {
        let body = api_response(
            "v9.9.9",
            serde_json::json!([api_asset(super::BINARY, digest)]),
        );
        let url = serve(vec![body]).await;
        let err = super::api_latest(&super::http_client().unwrap(), &url)
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("sha256:<64 hex>"), "{digest:?}: {err}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn github_latest_rejects_invalid_version_tags_and_download_urls() {
    for tag in ["", "v", "v1.2", "v1.2.3.4", "v1.two.3", "release-1.2.3"] {
        let body = api_response(
            tag,
            serde_json::json!([api_asset(
                super::BINARY,
                Some(&format!("sha256:{}", "a".repeat(64)))
            )]),
        );
        let url = serve(vec![body]).await;
        let err = super::api_latest(&super::http_client().unwrap(), &url)
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("invalid version tag"), "{tag:?}: {err}");
    }
    for download_url in ["", "http://downloads.example/killi", "not a URL"] {
        let mut asset = api_asset(super::BINARY, Some(&format!("sha256:{}", "a".repeat(64))));
        asset["browser_download_url"] = serde_json::json!(download_url);
        let body = api_response("v9.9.9", serde_json::json!([asset]));
        let url = serve(vec![body]).await;
        let err = super::api_latest(&super::http_client().unwrap(), &url)
            .await
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("HTTPS download URL"),
            "{download_url:?}: {err}"
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn github_latest_refuses_duplicate_host_assets() {
    let asset = api_asset(super::BINARY, Some(&format!("sha256:{}", "a".repeat(64))));
    let body = api_response("v9.9.9", serde_json::json!([asset.clone(), asset]));
    let url = serve(vec![body]).await;
    let err = super::api_latest(&super::http_client().unwrap(), &url)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("more than one"), "{err}");
}

#[tokio::test(flavor = "current_thread")]
async fn github_api_requests_have_github_headers_and_are_retried() {
    let digest = "b".repeat(64);
    let body = api_response(
        "9.9.9",
        serde_json::json!([api_asset(super::BINARY, Some(&format!("sha256:{digest}")))]),
    );
    let (url, requests) = serve_capturing(vec![respond("504 Gateway Timeout", ""), body]).await;
    let latest = super::api_latest(&super::http_client().unwrap(), &url)
        .await
        .unwrap();
    assert_eq!(latest.version, "9.9.9");
    for request in requests.await.unwrap() {
        let head = request.to_ascii_lowercase();
        assert!(
            head.contains("\r\naccept: application/vnd.github+json\r\n"),
            "{head}"
        );
        assert!(
            head.contains(&format!(
                "\r\nuser-agent: killi/{}\r\n",
                env!("CARGO_PKG_VERSION")
            )),
            "{head}"
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn an_override_reads_only_the_raw_manifest_and_keeps_the_legacy_download_path() {
    let (base, requests) = serve_capturing(vec![respond(
        "200 OK",
        "version = \"9.9.9\"\nsha256 = \"legacy\"\n",
    )])
    .await;
    let latest = super::latest_release(&super::http_client().unwrap(), &base)
        .await
        .unwrap();
    assert_eq!(latest.version, "9.9.9");
    assert_eq!(latest.sha256, "legacy");
    assert_eq!(latest.download_url, format!("{base}/{}", super::BINARY));
    let requests = requests.await.unwrap();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].starts_with("GET /latest.toml "));
}

#[test]
fn the_api_changelog_still_comes_from_raw_main() {
    assert_eq!(
        super::changelog_url(super::API_URL).unwrap().as_str(),
        "https://raw.githubusercontent.com/timwuhaotian/killi/main/CHANGELOG.md"
    );
    assert_eq!(
        super::changelog_url("http://127.0.0.1:1/main/releases")
            .unwrap()
            .as_str(),
        "http://127.0.0.1:1/main/CHANGELOG.md"
    );
}

#[test]
fn staging_refuses_a_name_that_already_exists() {
    let tmp = crate::test_temp::TempDir::new("killi-update-stage");
    let staging = tmp.join("staged");
    std::fs::write(&staging, "old").unwrap();
    assert!(super::stage(&staging, b"new").is_err());
    assert_eq!(std::fs::read_to_string(&staging).unwrap(), "old");
}

#[cfg(unix)]
#[test]
fn staging_does_not_follow_a_symlink() {
    let tmp = crate::test_temp::TempDir::new("killi-update-stage-symlink");
    let victim = tmp.join("victim");
    let staging = tmp.join("staged");
    std::fs::write(&victim, "keep").unwrap();
    std::os::unix::fs::symlink(&victim, &staging).unwrap();
    assert!(super::stage(&staging, b"new").is_err());
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
    assert!(staging.is_symlink());
}

fn transfer(done: u64, total: Option<u64>) -> Option<Transfer> {
    Some(Transfer {
        done,
        total,
        per_second: 2_300_000,
    })
}

#[test]
fn the_status_line_always_fits_the_terminal() {
    for columns in 1..=140 {
        for transfer in [
            None,
            transfer(0, Some(6_700_000)),
            transfer(4_100_000, Some(6_700_000)),
            transfer(4_100_000, None),
        ] {
            let line = live_line(7, "downloading", "0.2.31", transfer, columns);
            assert!(width(&line) < columns.max(2), "{columns} columns: {line:?}");
        }
    }
}

#[test]
fn a_download_shows_bar_sizes_and_speed_until_the_terminal_is_too_narrow() {
    let at = |columns| {
        live_line(
            30,
            "downloading",
            "0.2.31",
            transfer(4_100_000, Some(6_700_000)),
            columns,
        )
    };
    let wide = at(100);
    assert!(
        wide.contains("4.1 MB / 6.7 MB")
            && wide.contains("2.3 MB/s")
            && wide.contains('━')
            && wide.contains('─')
    );
    let narrow = at(58);
    assert!(
        narrow.contains("4.1 MB / 6.7 MB") && !narrow.contains("MB/s") && narrow.contains('━'),
        "{narrow:?}"
    );
    let tiny = at(30);
    assert!(!tiny.contains('━') && !tiny.contains("MB"), "{tiny:?}");
}

#[test]
fn an_unknown_size_has_no_bar() {
    let line = live_line(30, "downloading", "0.2.31", transfer(4_100_000, None), 100);
    assert!(
        line.contains("4.1 MB")
            && line.contains("MB/s")
            && !line.contains('━')
            && !line.contains('─')
    );
}

#[test]
fn before_the_download_starts_there_is_only_the_island_and_its_detail() {
    let line = live_line(40, "checking", "for updates", None, 100);
    assert!(
        line.starts_with(&crate::tui::text::SELECT.to_string()),
        "the session's island ground: {line:?}"
    );
    assert!(
        line.ends_with("for updates") && !line.contains("MB"),
        "{line:?}"
    );
    let island = banner::working_island(40, "checking", 99);
    assert_eq!(line, format!("{island} for updates"));
    let narrow = live_line(40, "checking", "for updates", None, 23);
    assert_eq!(width(&narrow), 22);
    assert!(narrow.ends_with(" for updates"));
}
