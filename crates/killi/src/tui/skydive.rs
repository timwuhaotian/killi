use super::*;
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
    child: Child,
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

fn valid_language(language: &str) -> bool {
    language.len() <= 32
        && language
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn parse(line: &str) -> Option<Heard> {
    let event: Value = serde_json::from_str(line).ok()?;
    let text = event["text"].as_str().unwrap_or_default().trim();
    match event["event"].as_str()? {
        "ready" => Some(Heard::Ready(text.into())),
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
            child,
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
    pub(super) fn skydive_command(&mut self, language: &str) {
        if let Some(panel) = &mut self.skydive
            && language.is_empty()
        {
            self.controls.skydive.set(None);
            let _ = panel.child.start_kill();
            return;
        }
        if !valid_language(language) {
            return self.error("Name a language such as zh-CN or en-US: /skydive zh-CN.");
        }
        if !self.sees_images {
            return self.error("Skydive needs a model that accepts images; pick one with /model.");
        }
        self.controls.skydive.set(None);
        self.skydive = None;
        let host = crate::tools::skydive::host();
        if host == 0 {
            return self.error("Skydive can't tell which window is your terminal; bring it to the front and run /skydive again.");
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
                self.skydive = Some(panel);
                self.notice("Opening Skydive…");
            }
            Err(e) => self.error_from("/skydive", &e),
        }
    }

    pub(super) fn sync_skydive(&mut self) {
        let Some(mut panel) = self.skydive.take() else {
            return;
        };
        let asked = self.asking.as_ref().filter(|asking| !asking.internal);
        let text = match (asked, self.busy) {
            (Some(asking), _) => first_line(&asking.question.text, 120),
            (None, Some(_)) => self.running.last().map_or_else(String::new, |running| {
                let summary = &running.summary;
                summary
                    .strip_prefix("skydive ")
                    .unwrap_or(summary)
                    .to_string()
            }),
            (None, None) => panel.reply.clone(),
        };
        panel.show(self.busy.is_some() && asked.is_none(), &text);
        self.skydive = Some(panel);
    }

    fn end_skydive(&mut self) -> bool {
        self.controls.skydive.set(None);
        self.skydive.take().is_some_and(|panel| panel.acted)
    }

    fn track_panel(&mut self, heard: &Heard) -> bool {
        match heard {
            Heard::Ready(how) => {
                if let Some(panel) = &self.skydive {
                    self.controls.skydive.set(Some(panel.host));
                }
                if how == "text" {
                    self.notice("Skydive is open without voice: type instructions in the panel or in this terminal; Esc twice stops the task, /skydive closes it.");
                } else {
                    self.notice(&format!(
                        "Skydive is listening ({how}). Say what to do in any app; Esc twice stops the task, /skydive closes it."
                    ));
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
            self.notice(&format!(
                "Skydive heard “{text}”, but the terminal waits for an answer first."
            ));
            return None;
        }
        self.recap = None;
        Some(Input::Prompt(text, Vec::new()))
    }

    pub(super) fn on_heard_busy(&mut self, heard: Heard) -> bool {
        if self.track_panel(&heard) {
            return true;
        }
        match heard {
            Heard::Stop => true,
            Heard::Say(text) if self.asking.as_ref().is_some_and(|asking| !asking.internal) => {
                self.answer(Some(text));
                false
            }
            Heard::Say(text) => {
                self.steer(text, Vec::new());
                false
            }
            _ => false,
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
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
            Some(Input::Prompt(text, images)) if text == "/exit now" && images.is_empty()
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
        for good in ["", "zh-CN", "en_US", "yue-Hant-HK"] {
            assert!(valid_language(good), "{good}");
        }
        for bad in ["zh CN", "../x", "--help me", &"a".repeat(33)] {
            assert!(!valid_language(bad), "{bad}");
        }
    }
}
