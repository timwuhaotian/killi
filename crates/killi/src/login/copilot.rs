use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Lock, TokenError};
use crate::config::{Additions, Config, Provider, killi_home};

mod models;
pub(crate) use models::headers;
use models::{body_excerpt, list_models};
#[cfg(test)]
use models::models_from;

const PLANS_URL: &str = "https://github.com/features/copilot/plans";
const USAGE_URL: &str = "https://github.com/settings/copilot";

const CLIENT_ID: &str = "Iv1.b507a08c87ecfe98";
const SCOPES: &str = "read:user";

const DEVICE_URL: &str = "https://github.com/login/device/code";
const TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
const EXCHANGE_URL: &str = "https://api.github.com/copilot_internal/v2/token";
const USER_URL: &str = "https://api.github.com/copilot_internal/user";

const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

const EDITOR_VERSION: &str = "vscode/1.107.0";
const EDITOR_PLUGIN_VERSION: &str = "copilot-chat/0.35.0";
const INTEGRATION_ID: &str = "vscode-chat";
const API_VERSION: &str = "2026-08-01";
const USER_API_VERSION: &str = "2025-04-01";
const EXCHANGE_USER_AGENT: &str = "GitHubCopilotChat/0.35.0";

const REFRESH_EARLY: u64 = 120;
const ASSUMED_LIFETIME: u64 = 30 * 60;
const NOT_SIGNED_IN: &str = "killi isn't signed in to GitHub Copilot: run `killi login copilot`";

fn ours(provider: &Provider) -> bool {
    provider.kind == "copilot"
}

pub(crate) fn signed_in() -> bool {
    Credentials::load(&credentials_path())
        .ok()
        .flatten()
        .is_some_and(|credentials| credentials.signed_in())
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
struct Credentials {
    access_token: String,
    refresh_token: String,
    expires_at: u64,
}

impl Credentials {
    fn load(path: &Path) -> Result<Option<Self>> {
        match std::fs::read(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error).with_context(|| format!("could not read {}", path.display())),
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .with_context(|| format!("invalid {}", path.display())),
        }
    }

    fn save(&self, path: &Path) -> Result<()> {
        crate::fs_atomic::write(path, &serde_json::to_vec_pretty(self)?, Some(0o600))
    }

    fn signed_in(&self) -> bool {
        !self.access_token.is_empty() && !self.refresh_token.is_empty()
    }

    fn fresh(&self, now: u64) -> bool {
        self.expires_at > now.saturating_add(REFRESH_EARLY)
    }

    fn take_tokens(&mut self, response: &Value, now: u64) -> Result<()> {
        let token = response["token"]
            .as_str()
            .or_else(|| response["access_token"].as_str())
            .filter(|token| !token.is_empty())
            .ok_or_else(|| anyhow!("the token response has no token"))?;
        self.access_token = token.to_string();
        let expires_at = response["expires_at"]
            .as_u64()
            .or_else(|| {
                response["expires_at"]
                    .as_str()
                    .and_then(|value| value.trim().parse().ok())
            })
            .filter(|expires_at| *expires_at > 0)
            .unwrap_or(now + ASSUMED_LIFETIME);
        self.expires_at = expires_at;
        Ok(())
    }

    fn sign_out(&mut self) {
        *self = Credentials::default();
    }
}

fn credentials_path() -> PathBuf {
    killi_home().join("copilot.json")
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

pub(crate) async fn access_token(
    http: &reqwest::Client,
    rejected: Option<&str>,
) -> Result<String, TokenError> {
    access_token_at(http, &credentials_path(), EXCHANGE_URL, rejected).await
}

async fn access_token_at(
    http: &reqwest::Client,
    path: &Path,
    exchange_url: &str,
    rejected: Option<&str>,
) -> Result<String, TokenError> {
    let usable = |credentials: &Credentials| {
        credentials.fresh(now()) && rejected != Some(credentials.access_token.as_str())
    };
    let credentials = signed_in_at(path)?;
    if usable(&credentials) {
        return Ok(credentials.access_token);
    }

    let _lock = Lock::acquire(path, "GitHub Copilot")
        .await
        .map_err(|error| TokenError::Transient(error.to_string()))?;
    let mut credentials = signed_in_at(path)?;
    if usable(&credentials) {
        return Ok(credentials.access_token);
    }
    exchange(http, exchange_url, path, &mut credentials).await?;
    credentials
        .save(path)
        .map_err(|error| TokenError::Transient(format!("{error:#}")))?;
    Ok(credentials.access_token)
}

fn signed_in_at(path: &Path) -> Result<Credentials, TokenError> {
    let credentials = Credentials::load(path)
        .map_err(|error| TokenError::SignIn(format!("{error:#}")))?
        .unwrap_or_default();
    if credentials.signed_in() {
        Ok(credentials)
    } else {
        Err(TokenError::SignIn(NOT_SIGNED_IN.into()))
    }
}

async fn exchange(
    http: &reqwest::Client,
    exchange_url: &str,
    path: &Path,
    credentials: &mut Credentials,
) -> Result<(), TokenError> {
    let transient = |reason: String| {
        TokenError::Transient(format!(
            "could not refresh the GitHub Copilot sign-in: {reason}"
        ))
    };
    let response = http
        .get(exchange_url)
        .header("accept", "application/json")
        .header(
            "authorization",
            format!("Bearer {}", credentials.refresh_token),
        )
        .header("user-agent", EXCHANGE_USER_AGENT)
        .header("editor-version", EDITOR_VERSION)
        .header("editor-plugin-version", EDITOR_PLUGIN_VERSION)
        .header("copilot-integration-id", INTEGRATION_ID)
        .send()
        .await
        .map_err(|error| transient(error.to_string()))?;
    let status = response.status();
    let body = response
        .bytes()
        .await
        .map_err(|error| transient(error.to_string()))?;
    let body: Value = serde_json::from_slice(&body).unwrap_or_default();
    if status.is_success() {
        return credentials
            .take_tokens(&body, now())
            .map_err(|error| transient(error.to_string()));
    }
    let code = body["error"]
        .as_str()
        .or_else(|| body["message"].as_str())
        .unwrap_or_default();
    if status == StatusCode::UNAUTHORIZED {
        credentials.sign_out();
        let _ = credentials.save(path);
        return Err(TokenError::SignIn(format!(
            "the GitHub Copilot sign-in has ended (HTTP {status} {code}): run `killi login copilot`"
        )));
    }
    if status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS {
        return Err(transient(format!("HTTP {status} {code}")));
    }
    if status == StatusCode::FORBIDDEN || status == StatusCode::NOT_FOUND {
        return Err(TokenError::SignIn(format!(
            "GitHub turned GitHub Copilot away (HTTP {status} {code}); check your plan at {PLANS_URL}, or run `killi login copilot` to sign in to another account"
        )));
    }
    Err(TokenError::SignIn(format!(
        "GitHub turned the Copilot token exchange away (HTTP {status} {code}); run `killi login copilot`"
    )))
}

pub(crate) fn advice(message: &str) -> String {
    if message.starts_with("HTTP 429") || message.to_ascii_lowercase().contains("rate limit") {
        format!(" Check your Copilot usage: {USAGE_URL}")
    } else if message.starts_with("HTTP 402") {
        format!(" Check your Copilot usage and plan: {USAGE_URL}")
    } else if message.starts_with("HTTP 401") {
        " Run `killi login copilot` to sign in again.".to_string()
    } else if message.starts_with("HTTP 403") {
        format!(" Check your Copilot plan: {PLANS_URL}, or run `killi login copilot`.")
    } else {
        String::new()
    }
}

pub(crate) async fn offer(model: Option<&str>) -> Result<()> {
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() || signed_in() {
        return Ok(());
    }
    let Ok(config) = Config::load() else {
        return Ok(());
    };
    let Some(alias) = config.copilot_model(model) else {
        return Ok(());
    };
    if crate::config::confirm(&format!(
        "`{alias}` runs on your GitHub Copilot subscription and killi isn't signed in. Continue with GitHub in the browser?"
    ))? {
        login().await?;
    }
    Ok(())
}

pub(super) async fn login() -> Result<()> {
    let http = super::http_client()?;
    let device = request_device(&http, DEVICE_URL).await?;
    let url = device
        .verification_uri_complete
        .clone()
        .unwrap_or_else(|| device.verification_uri.clone());
    eprintln!(
        "Sign in to GitHub Copilot in your browser and confirm the code {}. If it didn't open, go to:\n\n  {url}\n",
        device.user_code
    );
    super::open_browser(&url);
    let github = poll(&http, TOKEN_URL, &device, Duration::from_secs(1)).await?;
    let github_token = github["access_token"]
        .as_str()
        .filter(|token| !token.is_empty())
        .ok_or_else(|| anyhow!("GitHub's sign-in came back without an access token"))?;
    let exchanged = exchange_token(&http, EXCHANGE_URL, github_token).await?;
    let user = user_info(&http, USER_URL, github_token)
        .await
        .unwrap_or(Value::Null);
    if let Some(error) = entitlement_error(&user) {
        bail!("{error}");
    }
    let api = endpoints_api(&user)
        .or_else(|| endpoints_api(&exchanged))
        .unwrap_or_else(|| crate::config::COPILOT_BASE_URL.to_string());
    let path = credentials_path();
    let credentials = {
        let _lock = Lock::acquire(&path, "GitHub Copilot").await?;
        let mut credentials = Credentials {
            refresh_token: github_token.to_string(),
            ..Credentials::default()
        };
        credentials.take_tokens(&exchanged, now())?;
        credentials.save(&path)?;
        credentials
    };
    eprintln!(
        "Signed in to GitHub Copilot. Requests in killi count toward your Copilot usage: {USAGE_URL}"
    );
    let models = match list_models(&http, &api, &credentials.access_token).await {
        Ok(models) if !models.is_empty() => models,
        Ok(_) => {
            eprintln!(
                "killi: GitHub Copilot listed no models; check your plan at {PLANS_URL}"
            );
            return Ok(());
        }
        Err(error) => {
            eprintln!("killi: could not list GitHub Copilot's models: {error:#}");
            return Ok(());
        }
    };
    let ids: Vec<String> = models.iter().map(|model| model.id.clone()).collect();
    let mut provider = toml::Table::new();
    provider.insert("type".into(), "copilot".into());
    provider.insert("base_url".into(), api.into());
    let mut added = crate::config::add_models(&Additions {
        name: "copilot".into(),
        ours,
        provider,
        models,
        comment: "GitHub Copilot, signed in with `killi login copilot`.",
    })?;
    let config = Config::load()?;
    let keep = crate::config::kept_models(&config, &added.provider, &ids);
    added.dropped = crate::config::remove_models(&added.path, &added.provider, &keep)?;
    println!("{}", added.report());
    Ok(())
}

pub(super) async fn logout() -> Result<()> {
    let path = credentials_path();
    let mut credentials = Credentials::load(&path)?.unwrap_or_default();
    if !credentials.signed_in() {
        println!("killi isn't signed in to GitHub Copilot.");
        return Ok(());
    }
    let _lock = Lock::acquire(&path, "GitHub Copilot").await?;
    credentials.sign_out();
    credentials.save(&path)?;
    println!(
        "Signed out of GitHub Copilot. You can also revoke killi's GitHub access at https://github.com/settings/applications."
    );
    Ok(())
}

#[derive(Debug, Deserialize)]
struct Device {
    device_code: String,
    user_code: String,
    verification_uri: String,
    #[serde(default)]
    verification_uri_complete: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    interval: Option<u64>,
}

async fn request_device(http: &reqwest::Client, device_url: &str) -> Result<Device> {
    let response = http
        .post(device_url)
        .header(reqwest::header::ACCEPT, "application/json")
        .form(&[("client_id", CLIENT_ID), ("scope", SCOPES)])
        .send()
        .await
        .context("could not reach GitHub's sign-in")?;
    let status = response.status();
    let body = response.bytes().await?;
    if !status.is_success() {
        bail!(
            "GitHub's sign-in answered HTTP {status}: {}",
            String::from_utf8_lossy(&body)
                .chars()
                .take(300)
                .collect::<String>()
        );
    }
    serde_json::from_slice(&body).context("GitHub's sign-in sent no device code")
}

async fn poll(
    http: &reqwest::Client,
    token_url: &str,
    device: &Device,
    second: Duration,
) -> Result<Value> {
    let mut interval = device.interval.filter(|n| *n > 0).unwrap_or(5);
    let lifetime = device.expires_in.filter(|n| *n > 0).unwrap_or(900);
    let deadline = tokio::time::Instant::now() + second * u32::try_from(lifetime).unwrap_or(900);
    let form = [
        ("grant_type", DEVICE_GRANT),
        ("client_id", CLIENT_ID),
        ("device_code", device.device_code.as_str()),
    ];
    loop {
        tokio::time::sleep(second * u32::try_from(interval).unwrap_or(5)).await;
        if tokio::time::Instant::now() >= deadline {
            bail!("the code expired before it was confirmed; run `killi login copilot` again");
        }
        let response = http
            .post(token_url)
            .header(reqwest::header::ACCEPT, "application/json")
            .form(&form)
            .send()
            .await
            .context("could not reach GitHub's sign-in")?;
        let status = response.status();
        let body: Value = serde_json::from_slice(&response.bytes().await?).unwrap_or_default();
        if body["access_token"]
            .as_str()
            .is_some_and(|token| !token.is_empty())
        {
            return Ok(body);
        }
        match body["error"].as_str().unwrap_or_default() {
            "authorization_pending" => {}
            "slow_down" => {
                interval = body["interval"]
                    .as_u64()
                    .filter(|n| *n > 0)
                    .unwrap_or(interval + 5);
            }
            "access_denied" | "authorization_denied" => bail!("the sign-in was declined"),
            "expired_token" => {
                bail!("the code expired before it was confirmed; run `killi login copilot` again")
            }
            code if status.is_server_error() => {
                bail!("GitHub's sign-in answered HTTP {status} {code}; run `killi login copilot` again")
            }
            code if !status.is_success() => {
                bail!("GitHub turned the sign-in away (HTTP {status} {code})")
            }
            code => bail!("GitHub's sign-in answered {code} with no token"),
        }
    }
}

async fn exchange_token(
    http: &reqwest::Client,
    exchange_url: &str,
    github_token: &str,
) -> Result<Value> {
    let response = http
        .get(exchange_url)
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {github_token}"))
        .header("user-agent", EXCHANGE_USER_AGENT)
        .header("editor-version", EDITOR_VERSION)
        .header("editor-plugin-version", EDITOR_PLUGIN_VERSION)
        .header("copilot-integration-id", INTEGRATION_ID)
        .send()
        .await
        .context("could not reach GitHub's Copilot token service")?;
    let status = response.status();
    let body = response.bytes().await?;
    let value: Value = serde_json::from_slice(&body).unwrap_or_default();
    if !status.is_success() {
        bail!(
            "GitHub's Copilot token service answered HTTP {status}: {}",
            body_excerpt(&body)
        );
    }
    let mut credentials = Credentials::default();
    credentials.take_tokens(&value, now())?;
    Ok(value)
}

async fn user_info(http: &reqwest::Client, user_url: &str, github_token: &str) -> Result<Value> {
    let response = http
        .get(user_url)
        .header("accept", "application/json")
        .header("authorization", format!("Bearer {github_token}"))
        .header("user-agent", EXCHANGE_USER_AGENT)
        .header("x-github-api-version", USER_API_VERSION)
        .send()
        .await?
        .error_for_status()?;
    Ok(serde_json::from_slice(&response.bytes().await?)?)
}

fn endpoints_api(body: &Value) -> Option<String> {
    body["endpoints"]["api"]
        .as_str()
        .map(str::trim)
        .map(|url| url.trim_end_matches('/'))
        .filter(|url| !url.is_empty())
        .map(String::from)
}

fn entitlement_error(user: &Value) -> Option<&'static str> {
    if user["chat_enabled"].as_bool() != Some(false) {
        return None;
    }
    if user["can_signup_for_limited"].as_bool() == Some(true) {
        Some("this GitHub account isn't signed up for GitHub Copilot; sign up at https://github.com/features/copilot/plans, then run `killi login copilot` again")
    } else {
        Some("this GitHub account has no GitHub Copilot access; it needs an active Copilot subscription or a seat from an organization. See https://github.com/features/copilot/plans")
    }
}

#[cfg(test)]
mod tests;
