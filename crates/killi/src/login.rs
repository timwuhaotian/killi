pub mod chatgpt;
mod commandcode;
pub mod copilot;
pub mod grok;
mod muse_code;
mod opencode_go;

pub(crate) use commandcode::{
    add as commandcode_add, offer as commandcode_offer, signed_in as commandcode_signed_in,
};
pub(crate) use opencode_go::{
    add as opencode_go_add, add_env as opencode_go_add_env, signed_in as opencode_go_signed_in,
};

use std::fs;
use std::io::IsTerminal;
#[cfg(unix)]
use std::os::fd::AsRawFd;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Service {
    ChatGpt,
    OpencodeGo,
    MuseCode,
    CommandCode,
    Grok,
    Copilot,
}

impl Service {
    const ALL: [Service; 6] = [
        Service::ChatGpt,
        Service::OpencodeGo,
        Service::MuseCode,
        Service::CommandCode,
        Service::Grok,
        Service::Copilot,
    ];

    fn name(self) -> &'static str {
        match self {
            Service::ChatGpt => "chatgpt",
            Service::OpencodeGo => "opencode-go",
            Service::MuseCode => "muse-code",
            Service::CommandCode => "command-code",
            Service::Grok => "grok",
            Service::Copilot => "copilot",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Service::ChatGpt => "ChatGPT: your Plus or Pro plan, signed in in the browser",
            Service::OpencodeGo => {
                "OpenCode Go: your subscription, with the API key from the OpenCode Console"
            }
            Service::MuseCode => {
                "Muse Code: Meta's subscription, with the API key from the muse CLI"
            }
            Service::CommandCode => {
                "Command Code: your subscription, signed in with commandcode.ai in the browser"
            }
            Service::Grok => "Grok: your SuperGrok or X Premium plan, signed in in the browser",
            Service::Copilot => {
                "GitHub Copilot: your Free, Pro, Pro+, Max, Business or Enterprise plan, signed in in the browser"
            }
        }
    }

    fn signed_in(self) -> bool {
        match self {
            Service::ChatGpt => chatgpt::signed_in(),
            Service::OpencodeGo => opencode_go::signed_in(),
            Service::MuseCode => muse_code::signed_in(),
            Service::CommandCode => commandcode::signed_in(),
            Service::Grok => grok::signed_in(),
            Service::Copilot => copilot::signed_in(),
        }
    }
}

pub async fn login(name: Option<&str>) -> Result<()> {
    match pick(name, &Service::ALL, "Sign in to")? {
        Service::ChatGpt => chatgpt::login().await,
        Service::OpencodeGo => opencode_go::login().await,
        Service::MuseCode => muse_code::login(),
        Service::CommandCode => commandcode::login().await,
        Service::Grok => grok::login().await,
        Service::Copilot => copilot::login().await,
    }
}

pub async fn logout(name: Option<&str>) -> Result<()> {
    let signed: Vec<Service> = Service::ALL
        .into_iter()
        .filter(|service| service.signed_in())
        .collect();
    if name.is_none() && signed.is_empty() {
        println!("killi isn't signed in to anything.");
        return Ok(());
    }
    match pick(name, &signed, "Sign out of")? {
        Service::ChatGpt => chatgpt::logout().await,
        Service::OpencodeGo => opencode_go::logout(),
        Service::MuseCode => muse_code::logout(),
        Service::CommandCode => commandcode::logout(),
        Service::Grok => grok::logout().await,
        Service::Copilot => copilot::logout().await,
    }
}

fn pick(name: Option<&str>, listed: &[Service], question: &str) -> Result<Service> {
    let names = Service::ALL.map(Service::name).join(", ");
    if let Some(name) = name {
        return choose(name, &Service::ALL)
            .ok_or_else(|| anyhow!("killi has no sign-in for `{name}`; it has: {names}"));
    }
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        bail!("name the service, one of: {names}");
    }
    if listed.is_empty() {
        bail!("no services to pick from");
    }
    let options: Vec<String> = listed
        .iter()
        .map(|service| service.about().to_string())
        .collect();
    let chosen = listed[crate::config::select(question, &options, 0)?];
    eprintln!(
        "  \x1b[32m✓\x1b[0m {question} \x1b[1m{}\x1b[0m\n",
        chosen.name()
    );
    Ok(chosen)
}

fn choose(answer: &str, listed: &[Service]) -> Option<Service> {
    let answer = answer.trim();
    listed
        .iter()
        .copied()
        .find(|service| service.name().eq_ignore_ascii_case(answer))
}

pub(crate) fn open_browser(url: &str) {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "explorer.exe"
    } else {
        "xdg-open"
    };
    let _ = Command::new(opener)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[derive(Debug)]
pub enum TokenError {
    SignIn(String),
    Transient(String),
}

pub(crate) struct Lock {
    _file: fs::File,
}

impl Lock {
    pub(crate) async fn acquire(credentials: &Path, plan: &str) -> std::io::Result<Self> {
        if let Some(dir) = credentials.parent() {
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            builder.mode(0o700);
            builder.create(dir)?;
        }
        let mut options = fs::OpenOptions::new();
        options.create(true).truncate(false).write(true);
        #[cfg(unix)]
        options.mode(0o600);
        let file = options.open(credentials.with_extension("lock"))?;
        for _ in 0..600 {
            #[cfg(unix)]
            {
                // SAFETY: the descriptor belongs to `file`, which stays open for the call.
                if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
                    return Ok(Self { _file: file });
                }
            }
            #[cfg(windows)]
            if file.try_lock().is_ok() {
                return Ok(Self { _file: file });
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Err(std::io::Error::other(format!(
            "another killi kept the {plan} sign-in locked for 30 s"
        )))
    }
}

fn http_client() -> Result<reqwest::Client> {
    let builder = reqwest::Client::builder().user_agent(crate::llm::USER_AGENT);
    Ok(builder
        .connect_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(60))
        .build()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_picks_a_service_case_insensitively() {
        assert_eq!(
            choose(" OpenCode-Go ", &Service::ALL),
            Some(Service::OpencodeGo)
        );
        assert_eq!(choose("muse-code", &Service::ALL), Some(Service::MuseCode));
        assert_eq!(choose("Copilot", &Service::ALL), Some(Service::Copilot));
        assert_eq!(
            choose("Command-Code", &Service::ALL),
            Some(Service::CommandCode)
        );
        assert_eq!(choose("2", &Service::ALL), None);
        assert_eq!(choose("zen", &Service::ALL), None);
        let one = [Service::OpencodeGo];
        assert_eq!(
            choose("chatgpt", &one),
            None,
            "a name must be on the list shown"
        );
        assert_eq!(choose("", &[]), None);
    }

    #[test]
    fn a_named_service_needs_no_list() {
        assert_eq!(pick(Some("chatgpt"), &[], "").unwrap(), Service::ChatGpt);
        let error = pick(Some("zen"), &Service::ALL, "")
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("chatgpt, opencode-go, muse-code, command-code, grok, copilot"),
            "{error}"
        );
    }
}
