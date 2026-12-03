//! Image generation behind `/image`: one OpenAI-compatible `POST {base_url}/images/generations`
//! call, the picture saved into the working folder. Any service that speaks that API works —
//! OpenAI, xAI, SiliconFlow, a local gateway — so the config is just a base URL, a model and a key.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine;
use serde_json::{Value, json};

/// What `/image` calls, from `[image]` in the config.
#[derive(Clone, Default)]
pub struct Settings {
    /// Such as "https://api.openai.com/v1"; `/images/generations` is appended.
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
    /// Such as "1024x1024"; empty lets the service pick.
    pub size: String,
}

impl Settings {
    /// Whether the base URL and model are set; a key is a service's business, a local
    /// gateway may want none.
    pub fn configured(&self) -> bool {
        !self.base_url.trim().is_empty() && !self.model.trim().is_empty()
    }
}

const MAX_DOWNLOAD: usize = 25 * 1024 * 1024;

/// What a generations reply carries for its first picture.
enum Payload {
    Bytes(Vec<u8>),
    Url(String),
}

/// Generates one picture for `prompt` and saves it in `dir`; the path saved to.
pub async fn generate(settings: &Settings, prompt: &str, dir: &Path) -> Result<PathBuf> {
    let http = reqwest::Client::builder()
        .user_agent(crate::llm::USER_AGENT)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .build()?;
    let mut body = json!({"model": settings.model, "prompt": prompt, "n": 1});
    if !settings.size.trim().is_empty() {
        body["size"] = json!(settings.size.trim());
    }
    let url = format!(
        "{}/images/generations",
        settings.base_url.trim().trim_end_matches('/')
    );
    let mut request = http
        .post(&url)
        .header("content-type", "application/json")
        .body(body.to_string());
    if let Some(key) = settings.api_key.as_deref().filter(|key| !key.is_empty()) {
        request = request.bearer_auth(key);
    }
    let response = request
        .send()
        .await
        .with_context(|| format!("could not reach {url}"))?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("{url} answered {status}: {}", error_gist(&text));
    }
    let reply: Value =
        serde_json::from_str(&text).context("the image service answered with non-JSON")?;
    let bytes = match payload(&reply)? {
        Payload::Bytes(bytes) => bytes,
        Payload::Url(url) => {
            let mut response = http
                .get(&url)
                .send()
                .await
                .and_then(|r| r.error_for_status())
                .map_err(anyhow::Error::from)
                .with_context(|| format!("could not download the picture from {url}"))?;
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await? {
                bytes.extend_from_slice(&chunk);
                if bytes.len() > MAX_DOWNLOAD {
                    bail!("the picture at {url} is over {} MB", MAX_DOWNLOAD / 1024 / 1024);
                }
            }
            bytes
        }
    };
    save(dir, &bytes)
}

/// The first picture of a generations reply: `b64_json` decoded, else its `url`.
fn payload(reply: &Value) -> Result<Payload> {
    let first = reply["data"]
        .as_array()
        .and_then(|data| data.first())
        .context("the image service returned no picture")?;
    if let Some(b64) = first["b64_json"].as_str().filter(|b| !b.is_empty()) {
        let b64 = b64
            .strip_prefix("data:")
            .and_then(|uri| uri.split_once(",").map(|(_, data)| data))
            .unwrap_or(b64);
        return Ok(Payload::Bytes(
            base64::engine::general_purpose::STANDARD
                .decode(b64)
                .context("the image service returned unreadable base64")?,
        ));
    }
    if let Some(url) = first["url"].as_str().filter(|u| !u.is_empty()) {
        return Ok(Payload::Url(url.to_string()));
    }
    bail!("the image service returned neither b64_json nor a url")
}

/// One line of an error body: its `error.message` when it has one, else its first words.
fn error_gist(text: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(text)
        && let Some(message) = value["error"]["message"].as_str()
    {
        return message.to_string();
    }
    crate::llm::truncate(text.trim(), 200).to_string()
}

/// The extension the bytes carry: png, jpg, webp or gif by their magic, png when unknown.
fn extension(bytes: &[u8]) -> &'static str {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => "png",
        [0xff, 0xd8, ..] => "jpg",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
        [b'G', b'I', b'F', ..] => "gif",
        _ => "png",
    }
}

/// Writes the picture as `image-<time>.<ext>` in `dir`, never over an existing file.
fn save(dir: &Path, bytes: &[u8]) -> Result<PathBuf> {
    use std::io::Write;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let ext = extension(bytes);
    for n in 0..8 {
        let path = dir.join(match n {
            0 => format!("image-{nanos}.{ext}"),
            n => format!("image-{nanos}-{n}.{ext}"),
        });
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                file.write_all(bytes)
                    .with_context(|| format!("could not write {}", path.display()))?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e).with_context(|| format!("could not write {}", path.display())),
        }
    }
    bail!("could not name the picture in {}", dir.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_b64_reply_decodes_and_a_url_reply_names_its_url() {
        let png = base64::engine::general_purpose::STANDARD.encode([0x89, b'P', b'N', b'G']);
        match payload(&json!({"data": [{"b64_json": png}]})).unwrap() {
            Payload::Bytes(bytes) => assert_eq!(bytes, [0x89, b'P', b'N', b'G']),
            Payload::Url(_) => panic!("b64_json should decode"),
        }
        match payload(&json!({"data": [{"url": "https://x/y.jpg"}]})).unwrap() {
            Payload::Url(url) => assert_eq!(url, "https://x/y.jpg"),
            Payload::Bytes(_) => panic!("a url should pass through"),
        }
        assert!(payload(&json!({"data": []})).is_err());
        assert!(payload(&json!({"data": [{}]})).is_err());
    }

    #[test]
    fn extensions_follow_the_magic_bytes() {
        assert_eq!(extension(&[0x89, b'P', b'N', b'G', 0]), "png");
        assert_eq!(extension(&[0xff, 0xd8, 0xff]), "jpg");
        assert_eq!(extension(b"RIFFxxxxWEBP"), "webp");
        assert_eq!(extension(b"GIF89a"), "gif");
        assert_eq!(extension(b"plain"), "png");
    }

    #[test]
    fn an_error_body_gives_its_message() {
        assert_eq!(
            error_gist(r#"{"error": {"message": "bad model"}}"#),
            "bad model"
        );
        assert_eq!(error_gist(" plain failure "), "plain failure");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn generate_posts_and_saves_the_picture() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let png = base64::engine::general_purpose::STANDARD.encode([0x89, b'P', b'N', b'G', 1, 2]);
        let (seen_tx, seen_rx) = tokio::sync::oneshot::channel::<String>();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = socket.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&request);
                if text.contains("\r\n\r\n") && text.contains("\"prompt\"") {
                    break;
                }
            }
            let _ = seen_tx.send(String::from_utf8_lossy(&request).into_owned());
            let body = format!(r#"{{"data": [{{"b64_json": "{png}"}}]}}"#);
            let reply = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(reply.as_bytes()).await.unwrap();
        });
        let dir = crate::test_temp::TempDir::new("killi-image-gen");
        let settings = Settings {
            base_url: format!("http://127.0.0.1:{port}/v1"),
            model: "test-image".into(),
            api_key: Some("the-key".into()),
            size: "1024x1024".into(),
        };
        let path = generate(&settings, "a cat", &dir).await.unwrap();
        assert_eq!(path.extension().unwrap(), "png");
        assert_eq!(std::fs::read(&path).unwrap(), [0x89, b'P', b'N', b'G', 1, 2]);
        let request = seen_rx.await.unwrap();
        assert!(request.starts_with("POST /v1/images/generations"), "{request}");
        assert!(request.contains("authorization: Bearer the-key"), "{request}");
        assert!(request.contains("\"prompt\":\"a cat\""), "{request}");
        assert!(request.contains("\"size\":\"1024x1024\""), "{request}");
    }

    #[test]
    fn configured_needs_a_base_url_and_a_model() {
        let mut settings = Settings::default();
        assert!(!settings.configured());
        settings.base_url = "https://api.openai.com/v1".into();
        assert!(!settings.configured());
        settings.model = "gpt-image-1".into();
        assert!(settings.configured());
    }
}
