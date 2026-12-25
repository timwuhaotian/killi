use std::collections::HashMap;
use std::fmt::Display;
use std::io::{self, Write};
use std::rc::Rc;

use tokio::sync::Notify;

use crate::agent::Event;
use crate::llm;

#[derive(Debug)]
pub struct Closed;

impl Display for Closed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("stdout was closed")
    }
}

impl std::error::Error for Closed {}

pub const CLOSED_EXIT: u8 = 141;

pub fn out(text: &str) -> Result<(), Closed> {
    let mut stdout = io::stdout().lock();
    stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
        .map_err(|_| Closed)
}

pub fn say(text: impl Display) -> anyhow::Result<()> {
    Ok(out(&format!("{text}\n"))?)
}

pub fn err(text: &str) {
    let mut stderr = io::stderr().lock();
    let _ = stderr.write_all(text.as_bytes());
    let _ = stderr.flush();
}

#[derive(Clone, Copy, PartialEq)]
enum Last {
    Nothing,
    Text,
    Tool,
}

#[derive(Clone, Copy)]
struct Mark {
    last: Last,
    line_open: bool,
    held_newlines: usize,
}

pub struct Printer {
    cwd: String,
    last: Last,

    mark: Option<Mark>,

    attempt: String,

    line_open: bool,

    held_newlines: usize,

    tool_open: Option<String>,

    tools: HashMap<String, String>,
    stdout: Box<dyn Write>,
    stderr: Box<dyn Write>,

    closed: bool,

    halt: Option<Rc<Notify>>,
    pub dim: &'static str,
    accent: &'static str,
    pub red: &'static str,
    pub reset: &'static str,
}

impl Printer {
    pub fn new(cwd: &std::path::Path, halt: Rc<Notify>) -> Self {
        use std::io::IsTerminal;
        let color = io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none();
        let mut printer = Self::to(cwd, Box::new(io::stdout()), Box::new(io::stderr()), color);
        printer.halt_on(halt);
        printer
    }

    pub fn halt_on(&mut self, halt: Rc<Notify>) {
        self.halt = Some(halt);
    }

    pub fn to(
        cwd: &std::path::Path,
        stdout: Box<dyn Write>,
        stderr: Box<dyn Write>,
        color: bool,
    ) -> Self {
        let pick = |code: &'static str| if color { code } else { "" };
        Self {
            cwd: cwd.display().to_string(),
            last: Last::Nothing,
            mark: None,
            attempt: String::new(),
            line_open: false,
            held_newlines: 0,
            tool_open: None,
            tools: HashMap::new(),
            stdout,
            stderr,
            closed: false,
            halt: None,
            dim: pick("\x1b[2m"),
            accent: pick("\x1b[34m"),
            red: pick("\x1b[31m"),
            reset: pick("\x1b[0m"),
        }
    }

    pub fn closed(&self) -> bool {
        self.closed
    }

    pub fn event(&mut self, event: Event) {
        match event {
            Event::Text(text) => {
                let text = if self.last == Last::Text {
                    text.as_str()
                } else {
                    text.trim_start()
                };
                let body = text.trim_end_matches('\n');
                if body.is_empty() && self.last != Last::Text {
                    return;
                }
                self.mark.get_or_insert(Mark {
                    last: self.last,
                    line_open: self.line_open,
                    held_newlines: self.held_newlines,
                });
                if body.is_empty() {
                    self.held_newlines += text.len();
                    return;
                }
                if self.last == Last::Tool {
                    self.attempt.push('\n');
                }
                self.attempt.push_str(&"\n".repeat(self.held_newlines));
                self.attempt.push_str(body);
                self.held_newlines = text.len() - body.len();
                self.line_open = true;
                self.last = Last::Text;
            }
            Event::Retry {
                attempt,
                wait,
                reason,
            } => {
                self.close_tool_line();
                let dropped = self.drop_attempt();
                self.note(&format!(
                    "{}retry {attempt} in {:.1}s: {}{}",
                    self.dim,
                    wait.as_secs_f32(),
                    llm::truncate(&reason, 300),
                    self.reset
                ));
                if dropped {
                    self.note(&format!(
                        "{}the partial reply was discarded; retrying …{}",
                        self.dim, self.reset
                    ));
                }
            }
            Event::Discard { reason } => {
                self.close_tool_line();
                if self.drop_attempt() {
                    self.note(&format!(
                        "{}the partial reply was discarded; {reason}{}",
                        self.dim, self.reset
                    ));
                }
            }

            Event::Settled => self.flush_attempt(),
            Event::ToolStart { id, summary, .. } => {
                if self.last == Last::Text {
                    self.end_text();
                    self.out("\n");
                }
                self.close_tool_line();
                let summary = summary
                    .replace(&format!("{}/", self.cwd), "")
                    .replace(&self.cwd, ".");
                let line = format!("{}●{} {summary}", self.accent, self.reset);
                self.write_err(&line);
                self.tools.insert(id.clone(), summary);
                self.tool_open = Some(id);
                self.last = Last::Tool;
            }
            Event::ToolEnd { id, is_error, .. } => {
                let summary = self.tools.remove(&id).unwrap_or_default();
                if self.tool_open.as_ref() == Some(&id) {
                    self.tool_open = None;
                    let mark = if is_error {
                        format!(" {}✗{}", self.red, self.reset)
                    } else {
                        String::new()
                    };
                    self.write_err(&format!("{mark}\n"));
                } else if is_error {
                    self.close_tool_line();
                    self.note(&format!("{}✗{} {summary}", self.red, self.reset));
                }
            }
            Event::Notice(text) => {
                self.close_tool_line();
                self.end_text();
                self.note(&format!("{}{text}{}", self.dim, self.reset));
            }
            Event::PairTurn {
                role,
                model,
                effort,
                what,
            } => {
                self.close_tool_line();
                self.end_text();
                self.note(&format!("→ {} · {what} — {model} ({effort})", role.label()));
            }
            Event::Sub { label, event, .. } => {
                if matches!(
                    *event,
                    Event::ToolStart { .. }
                        | Event::ToolEnd { is_error: true, .. }
                        | Event::Retry { .. }
                        | Event::Finished { .. }
                ) {
                    self.close_tool_line();
                }
                let line = match *event {
                    Event::ToolStart { summary, .. } => {
                        format!("  {}↳ {label}: {summary}{}", self.dim, self.reset)
                    }
                    Event::ToolEnd {
                        is_error: true,
                        brief,
                        ..
                    } => format!("  {}↳ {label}: ✗ {brief}{}", self.red, self.reset),
                    Event::Retry {
                        attempt,
                        wait,
                        reason,
                    } => format!(
                        "  {}↳ {label}: retry {attempt} in {:.1}s: {}{}",
                        self.dim,
                        wait.as_secs_f32(),
                        llm::truncate(&reason, 300),
                        self.reset
                    ),
                    Event::Finished { is_error } => format!(
                        "  {}↳ {label}: {}{}",
                        self.dim,
                        if is_error { "failed" } else { "done" },
                        self.reset
                    ),
                    _ => return,
                };
                self.note(&line);
            }
            Event::Reasoning(_)
            | Event::ToolDelta(_)
            | Event::Usage(_)
            | Event::Todos(_)
            | Event::Ask(_)
            | Event::Advice { .. }
            | Event::Swarm { .. }
            | Event::Started
            | Event::Finished { .. }
            | Event::Detached => {}
        }
    }

    fn drop_attempt(&mut self) -> bool {
        let Some(mark) = self.mark.take() else {
            return false;
        };
        self.attempt.clear();
        self.last = mark.last;
        self.line_open = mark.line_open;
        self.held_newlines = mark.held_newlines;
        true
    }

    fn close_tool_line(&mut self) {
        if self.tool_open.take().is_some() {
            self.write_err("\n");
        }
    }

    fn flush_attempt(&mut self) {
        self.mark = None;
        if !self.attempt.is_empty() {
            let text = std::mem::take(&mut self.attempt);
            self.out(&text);
        }
    }

    fn end_text(&mut self) {
        self.flush_attempt();
        if self.line_open {
            self.out("\n");
            self.line_open = false;
        }
        self.held_newlines = 0;
    }

    pub fn finish(&mut self) {
        self.close_tool_line();
        self.end_text();
    }

    pub fn note(&mut self, line: &str) {
        self.write_err(&format!("{line}\n"));
    }

    fn out(&mut self, text: &str) {
        if self.closed {
            return;
        }
        let written = self
            .stdout
            .write_all(text.as_bytes())
            .and_then(|()| self.stdout.flush());
        if written.is_err() {
            self.closed = true;
            if let Some(halt) = &self.halt {
                halt.notify_one();
            }
        }
    }

    fn write_err(&mut self, text: &str) {
        let _ = self.stderr.write_all(text.as_bytes());
        let _ = self.stderr.flush();
    }
}
