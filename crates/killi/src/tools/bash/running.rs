use super::*;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use super::process::Captured;

#[derive(Default)]
pub struct Running {
    next: u32,
    list: BTreeMap<u32, Wait>,
}

struct Wait {
    what: String,
    started: Instant,
    output: Arc<Mutex<Captured>>,
}

pub struct Waiting<'a> {
    running: &'a RefCell<Running>,
    id: u32,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.running.borrow_mut().list.remove(&self.id);
    }
}

pub(super) fn waiting<'a>(
    ctx: &'a Context,
    what: String,
    output: Arc<Mutex<Captured>>,
) -> Waiting<'a> {
    let mut running = ctx.running.borrow_mut();
    running.next += 1;
    let id = running.next;
    running.list.insert(
        id,
        Wait {
            what,
            started: Instant::now(),
            output,
        },
    );
    Waiting {
        running: &ctx.running,
        id,
    }
}

impl Running {
    pub fn describe(&self) -> Option<String> {
        let entries: Vec<String> = self.list.values().map(Wait::describe).collect();
        (!entries.is_empty()).then(|| entries.join("\n"))
    }
}

impl Wait {
    fn describe(&self) -> String {
        let captured = self.output.lock().expect("output lock");
        let quiet = match captured.last {
            Some(at) => format!("last output {} ago", span(at.elapsed())),
            None => "no output yet".to_string(),
        };
        let from = captured.bytes.len().saturating_sub(2048);
        let recent = String::from_utf8_lossy(&captured.bytes[from..]);
        let mut lines: Vec<&str> = recent.trim_end().lines().rev().take(5).collect();
        lines.reverse();
        let lines: String = lines
            .iter()
            .map(|line| format!("\n  {}", crate::llm::truncate(line, 160)))
            .collect();
        format!(
            "{} has run {}, {quiet}.{lines}",
            self.what,
            span(self.started.elapsed())
        )
    }
}

fn span(elapsed: Duration) -> String {
    let secs = elapsed.as_secs();
    if secs < 60 {
        format!("{secs}s")
    } else {
        format!("{}m{:02}s", secs / 60, secs % 60)
    }
}
