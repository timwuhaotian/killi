use super::*;
use crate::config::SkydiveInput;
use std::fs::{File, OpenOptions};
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdout, Command as Process};

#[derive(Debug, PartialEq)]
pub(super) enum Heard {
    Ready(String),
    Say(String),
    Stop,
    Failed(String),
    Closed,
}

pub(super) struct Panel {
    _child: Child,
    lines: Lines<BufReader<ChildStdout>>,
    states: mpsc::UnboundedSender<String>,
    sent: String,
    host: i32,
    pub(super) acted: bool,
    pub(super) reply: String,
    _only: File,
}

pub(super) async fn next_heard(panel: &mut Option<Panel>) -> Heard {
    match panel {
        Some(panel) => panel.next().await,
        None => std::future::pending().await,
    }
}

#[derive(Debug, PartialEq)]
enum Command<'a> {
    Open(SkydiveInput, &'a str),
    Default(SkydiveInput),
    Close,
}

fn command(arg: &str, default: SkydiveInput, open: bool) -> Option<Command<'_>> {
    use SkydiveInput::{Audio, Text};
    let mut words = arg.split_whitespace();
    Some(match (words.next(), words.next(), words.next()) {
        (None, _, _) if open => Command::Close,
        (None, _, _) => Command::Open(default, ""),
        (Some("default"), Some("text"), None) => Command::Default(Text),
        (Some("default"), Some("audio"), None) => Command::Default(Audio),
        (Some("text"), None, _) => Command::Open(Text, ""),
        (Some("audio"), None, _) => Command::Open(Audio, ""),
        (Some("off"), None, _) => Command::Close,
        (Some("audio"), Some(locale), None) | (Some(locale), None, _) if valid_language(locale) => {
            Command::Open(Audio, locale)
        }
        _ => return None,
    })
}

fn valid_language(language: &str) -> bool {
    let mut parts = language.split(['-', '_']);
    let base = parts.next().unwrap_or_default();
    language.len() <= 32
        && (2..=3).contains(&base.len())
        && base.bytes().all(|b| b.is_ascii_alphabetic())
        && parts.all(|p| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

fn parse(line: &str) -> Option<Heard> {
    let event: Value = serde_json::from_str(line).ok()?;
    let text = event["text"].as_str().unwrap_or_default().trim();
    match event["event"].as_str()? {
        "ready" if !text.is_empty() => Some(Heard::Ready(text.into())),
        "say" if !text.is_empty() => Some(Heard::Say(text.into())),
        "stop" => Some(Heard::Stop),
        "error" => Some(Heard::Failed(text.into())),
        _ => None,
    }
}

impl Panel {
    pub(super) fn start(command: Process, lock: &Path, host: i32) -> Result<Self> {
        let only = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(lock)?;
        let mut waited = 0;
        loop {
            match only.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) if waited < 120 => {
                    std::thread::sleep(std::time::Duration::from_millis(15));
                    waited += 15;
                }
                Err(std::fs::TryLockError::WouldBlock) => {
                    anyhow::bail!("Skydive is already open in another killi session.");
                }
                Err(std::fs::TryLockError::Error(error)) => return Err(error.into()),
            }
        }
        let mut command = command;
        #[cfg(unix)]
        let command = command.process_group(0);
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let mut stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");
        let (states, mut queue) = mpsc::unbounded_channel::<String>();
        tokio::spawn(async move {
            while let Some(state) = queue.recv().await {
                if stdin.write_all(state.as_bytes()).await.is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            _child: child,
            lines: BufReader::new(stdout).lines(),
            states,
            sent: String::new(),
            host,
            acted: false,
            reply: String::new(),
            _only: only,
        })
    }

    pub(super) async fn next(&mut self) -> Heard {
        while let Ok(Some(line)) = self.lines.next_line().await {
            if let Some(heard) = parse(&line) {
                return heard;
            }
        }
        Heard::Closed
    }

    fn show(&mut self, working: bool, text: &str) {
        let state = format!("{}\n", json!({"working": working, "text": text}));
        if state != self.sent {
            let _ = self.states.send(state.clone());
            self.sent = state;
        }
    }
}

impl App {
    #[cfg(target_os = "macos")]
    pub(super) fn skydive_command(&mut self, arg: &str) {
        let (mode, locale) = match command(arg, self.skydive_input, self.skydive.is_some()) {
            Some(Command::Close) => {
                self.end_skydive();
                return self.notice("Skydive closed. App control is off.");
            }
            Some(Command::Default(input)) => {
                let path = crate::config::killi_home().join("config.toml");
                return self.save_skydive_input(&path, input);
            }
            Some(Command::Open(mode, locale)) => (mode, locale),
            None => return self.error(&format!(
                "Use /skydive text, /skydive audio [locale] or /skydive default text|audio. Default: {}.",
                self.skydive_input.as_str()
            )),
        };
        if !self.sees_images {
            return self.error("Skydive needs a model that accepts images; pick one with /model.");
        }
        if self.needs_provider {
            return self.error("Set up the selected model with /provider before opening Skydive.");
        }
        if self.controls.plan.get() {
            return self.error("Plan mode blocks app control. Turn it off with /plan first.");
        }
        let language = if mode == SkydiveInput::Text {
            "text"
        } else {
            locale
        };
        if let Some(panel) = &self.skydive {
            if panel
                .states
                .send(format!("{}\n", json!({"input": language})))
                .is_err()
            {
                self.end_skydive();
                self.error("Skydive disconnected. Reopen it with /skydive.");
            }
            return;
        }
        let host = crate::tools::skydive::host();
        if host == 0 {
            return self.error("Skydive can't identify the host app. Start killi directly in a Mac terminal and try again.");
        }
        for missing in crate::tools::skydive::missing_access() {
            self.notice(&format!(
                "Skydive can't act in apps yet: allow your terminal in System Settings > Privacy & Security > {missing}, then restart it."
            ));
        }
        let started = std::env::current_exe()
            .map_err(anyhow::Error::from)
            .and_then(|exe| {
                let mut command = Process::new(exe);
                command.args(["skydive-panel", language]);
                let lock = crate::config::killi_home().join("skydive.lock");
                Panel::start(command, &lock, host)
            });
        match started {
            Ok(panel) => {
                self.drop_suggestion();
                self.recap = None;
                self.skydive = Some(panel);
                self.notice(&format!(
                    "Opening Skydive · {} · {}…",
                    self.status.model_alias,
                    mode.as_str()
                ));
            }
            Err(e) => self.error_from("/skydive", &e),
        }
    }

    fn save_skydive_input(&mut self, path: &Path, input: SkydiveInput) {
        match crate::config::set_skydive_input(path, input) {
            Ok(()) => {
                self.skydive_input = input;
                self.notice(&format!("Skydive will open in {} mode.", input.as_str()));
            }
            Err(e) => self.error_from("/skydive default", &e),
        }
    }

    pub(super) fn check_skydive_model(&mut self) {
        if self.skydive.is_some() && (!self.sees_images || self.needs_provider) {
            self.end_skydive();
            self.notice(
                "Skydive closed. Select a configured model that accepts images with /model.",
            );
        }
    }

    pub(super) fn sync_skydive(&mut self) {
        let Some(mut panel) = self.skydive.take() else {
            return;
        };
        let text = match (&self.asking, self.busy) {
            (Some(asking), _) if asking.internal || asking.secret || asking.question.plan => {
                "Answer in the terminal to continue.".into()
            }
            (Some(asking), _) => {
                let question = first_line(&asking.question.text, 120);
                let choices = asking.question.options.join(" / ");
                if choices.is_empty() {
                    question
                } else {
                    format!("{question}  {choices}")
                }
            }
            (None, None) if self.picker.is_some() => "Finish choosing in the terminal.".into(),
            (None, Some(_)) => self
                .running
                .last()
                .and_then(|running| running.summary.strip_prefix("skydive "))
                .map(|summary| first_line(summary, 120))
                .unwrap_or_default(),
            (None, None) if panel.reply.is_empty() => self.status.model_alias.clone(),
            (None, None) => panel.reply.clone(),
        };
        panel.show(
            self.busy.is_some() && self.asking.is_none(),
            crate::llm::truncate(&text, 300),
        );
        self.skydive = Some(panel);
    }

    pub(super) fn end_skydive(&mut self) -> bool {
        self.controls.skydive.set(None);
        self.skydive.take().is_some_and(|panel| panel.acted)
    }

    fn track_panel(&mut self, heard: &Heard) -> bool {
        match heard {
            Heard::Ready(how) => {
                let Some(panel) = &self.skydive else {
                    return false;
                };
                let first = self.controls.skydive.replace(Some(panel.host)).is_none();
                if how == "text" {
                    self.notice("Skydive · Text. Type in the panel and press Return. Mic off.");
                } else {
                    self.notice(&format!("Skydive · Audio. Listening ({how})."));
                }
                if first {
                    self.notice(
                        "Stop or Esc twice interrupts the task. /skydive closes the panel.",
                    );
                }
                false
            }
            Heard::Failed(why) => {
                let acted = self.end_skydive();
                self.error(&format!("Skydive closed: {why}"));
                acted
            }
            Heard::Closed => {
                let acted = self.end_skydive();
                self.notice("Skydive closed; the agent can't control apps.");
                acted
            }
            Heard::Say(_) | Heard::Stop => false,
        }
    }

    pub(super) fn on_heard_idle(&mut self, heard: Heard) -> Option<Input> {
        self.track_panel(&heard);
        let Heard::Say(text) = heard else {
            return None;
        };
        if self.picker.is_some() || self.asking.is_some() || self.needs_provider {
            self.notice("Skydive input not sent. Finish the prompt in the terminal first.");
            return None;
        }
        self.recap = None;
        if let Some(panel) = &mut self.skydive {
            panel.acted = true;
        }
        Some(Input::Skydive(text))
    }

    pub(super) fn on_heard_busy(&mut self, heard: Heard) -> bool {
        if self.track_panel(&heard) {
            return true;
        }
        match heard {
            Heard::Stop => true,
            Heard::Say(text) => {
                if let Some(asking) = &self.asking {
                    if asking.internal || asking.secret || asking.question.plan {
                        self.notice("Skydive input not sent. Answer in the terminal first.");
                        return false;
                    }
                    self.answer(Some(text));
                } else {
                    self.controls
                        .steer
                        .borrow_mut()
                        .push_back((text.clone(), Vec::new()));
                    self.queued.push(text);
                }
                if let Some(panel) = &mut self.skydive {
                    panel.acted = true;
                }
                false
            }
            _ => false,
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    mod controls;

    use super::super::tests::test_app;
    use super::*;

    fn fake(script: &str, lock: &Path) -> Result<Panel> {
        let mut command = Process::new("/bin/sh");
        command.args(["-c", script]);
        Panel::start(command, lock, 7)
    }

    #[tokio::test(flavor = "current_thread")]
    async fn the_panel_reports_speech_and_its_end_and_only_one_opens() {
        let dir = crate::test_temp::TempDir::new("killi-skydive-panel");
        let lock = dir.join("skydive.lock");
        let script = r#"echo '{"event":"ready","text":"en-US"}'; echo junk; echo '{"event":"say","text":" "}'
            read state; echo "{\"event\":\"say\",\"text\":\"$(echo "$state" | tr -d '\"')\"}"; echo '{"event":"stop"}'"#;
        let mut panel = Some(fake(script, &lock).unwrap());
        assert!(fake("true", &lock).is_err());
        assert_eq!(next_heard(&mut panel).await, Heard::Ready("en-US".into()));
        panel.as_mut().unwrap().show(true, "click");
        assert_eq!(
            next_heard(&mut panel).await,
            Heard::Say("{text:click,working:true}".into())
        );
        assert_eq!(next_heard(&mut panel).await, Heard::Stop);
        assert_eq!(next_heard(&mut panel).await, Heard::Closed);
        drop(panel);
        assert!(fake("true", &lock).is_ok());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn the_open_panel_is_the_grant_and_closing_it_revokes() {
        let dir = crate::test_temp::TempDir::new("killi-skydive-grant");
        let lock = dir.join("skydive.lock");
        for end in [Heard::Closed, Heard::Failed("denied".into())] {
            for acted in [true, false] {
                let mut app = test_app();
                app.busy = Some(Instant::now());
                app.skydive = Some(fake("cat", &lock).unwrap());
                assert_eq!(app.controls.skydive.get(), None);
                let ready = if acted { "text" } else { "en-US" };
                assert!(!app.on_heard_busy(Heard::Ready(ready.into())));
                assert_eq!(app.controls.skydive.get(), Some(7));
                app.skydive.as_mut().unwrap().acted = acted;
                let end = match &end {
                    Heard::Failed(why) => Heard::Failed(why.clone()),
                    _ => Heard::Closed,
                };
                assert_eq!(app.on_heard_busy(end), acted);
                assert!(app.skydive.is_none() && app.controls.skydive.get().is_none());
            }
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn speech_and_stop_reach_a_running_turn() {
        let dir = crate::test_temp::TempDir::new("killi-skydive-turn");
        let script =
            r#"echo '{"event":"say","text":"the left one"}'; echo '{"event":"stop"}'; cat"#;
        let mut app = test_app();
        app.busy = Some(Instant::now());
        app.skydive = Some(fake(script, &dir.join("skydive.lock")).unwrap());
        let (_events, mut rx) = mpsc::unbounded_channel();
        let mut keys = futures_util::stream::pending();
        let turn = run_turn(&mut app, &mut keys, &mut rx, std::future::pending());
        let ended = tokio::time::timeout(Duration::from_secs(5), turn).await;
        assert!(matches!(ended, Ok(Ok(Ended::Interrupted))));
        assert_eq!(app.controls.steer.borrow()[0].0, "the left one");
        assert!(app.skydive.is_some(), "stop keeps the panel open");
    }

    #[test]
    fn speech_starts_a_turn_steers_a_running_one_and_answers_questions() {
        let mut app = test_app();
        app.editor.insert("draft");
        assert!(matches!(
            app.on_heard_idle(Heard::Say("/exit now".into())),
            Some(Input::Skydive(text)) if text == "/exit now"
        ));
        assert!(app.on_heard_idle(Heard::Stop).is_none());
        app.needs_provider = true;
        assert!(app.on_heard_idle(Heard::Say("hi".into())).is_none());

        app.busy = Some(Instant::now());
        assert!(!app.on_heard_busy(Heard::Say("the left one".into())));
        assert_eq!(app.queued, ["the left one"]);
        assert_eq!(app.controls.steer.borrow()[0].0, "the left one");
        assert!(app.on_heard_busy(Heard::Stop));

        let (reply, mut answer) = oneshot::channel();
        app.asking = Some(Asking {
            question: Question {
                text: "Which?".into(),
                options: vec!["a".into()],
                plan: false,
                reply,
            },
            selected: 0,
            internal: false,
            secret: false,
        });
        assert!(!app.on_heard_busy(Heard::Say("b".into())));
        assert_eq!(answer.try_recv().unwrap(), "b");
        assert_eq!(app.queued.len(), 1);
        assert_eq!(app.editor.text(), "draft");
    }

    #[test]
    fn languages_are_plain_locale_names() {
        for good in ["es", "zh-CN", "en_US", "yue-Hant-HK"] {
            assert!(valid_language(good), "{good}");
        }
        for bad in [
            "",
            "zh CN",
            "../x",
            "--help",
            "zh--CN",
            "default",
            &"a".repeat(33),
        ] {
            assert!(!valid_language(bad), "{bad}");
        }
    }
}
