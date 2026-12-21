use super::*;

use std::collections::BTreeMap;

use super::process::Process;

#[derive(Default)]
pub struct Tasks {
    next: u32,
    pub(super) list: BTreeMap<u32, Task>,
}

pub(super) struct Task {
    pub(super) command: String,
    pub(super) process: Process,
    pub(super) started: Instant,

    pub(super) read_to: usize,
    pub(super) reported: bool,

    pub(super) reminded: bool,
}

impl Task {
    fn named(&self, id: u32) -> String {
        format!(
            "task {id} `{}` ({}s)",
            first_line(&self.command),
            self.started.elapsed().as_secs()
        )
    }

    pub(super) fn release(&mut self) {
        let Some(exit) = self.process.exit() else {
            return;
        };
        if self.process.running() {
            return;
        }
        let mut captured = self.process.output.lock().expect("output lock");
        let read = self.read_to >= captured.dropped + captured.bytes.len();
        captured.trim(if read { 0 } else { FINISHED_KEEP });

        if read || !exit.failed() {
            captured.head = Vec::new();
        }
    }
}

impl Tasks {
    pub(super) fn add(&mut self, command: &str, process: Process, read_to: usize) -> u32 {
        self.next += 1;
        let reported = process.exit().is_some();
        let task = Task {
            command: command.to_string(),
            process,
            started: Instant::now(),
            read_to,
            reported,
            reminded: false,
        };
        self.list.insert(self.next, task);
        self.next
    }

    pub fn reserve_id(&mut self) -> u32 {
        self.next += 1;
        self.next
    }

    pub fn reserve_through(&mut self, id: u32) {
        self.next = self.next.max(id);
    }

    pub fn adopt(&mut self, other: &mut Tasks) -> Vec<(u32, String)> {
        let mut adopted = Vec::new();
        for (_, task) in std::mem::take(&mut other.list) {
            if !task.process.running() {
                continue;
            }
            self.next += 1;
            adopted.push((self.next, first_line(&task.command).to_string()));
            self.list.insert(self.next, task);
        }
        adopted
    }

    pub fn left_running(&mut self) -> Vec<String> {
        let mut left = Vec::new();
        for (id, task) in &mut self.list {
            if !task.reminded && task.process.running() {
                task.reminded = true;
                left.push(task.named(*id));
            }
        }
        left
    }

    pub fn running(&self) -> Vec<String> {
        self.list
            .iter()
            .filter(|(_, task)| task.process.running())
            .map(|(id, task)| task.named(*id))
            .collect()
    }

    pub fn stop_all(&mut self) -> Vec<String> {
        let mut stopped = Vec::new();
        for task in self.list.values() {
            if task.process.running() {
                task.process.kill();
                stopped.push(first_line(&task.command).to_string());
            }
        }
        stopped
    }

    pub fn newly_finished(&mut self) -> Vec<String> {
        let mut lines = Vec::new();
        for (id, task) in &mut self.list {
            task.release();
            if let Some(exit) = task.process.exit().filter(|_| !task.reported) {
                task.reported = true;
                lines.push(format!(
                    "Background task {id} (`{}`) {}.",
                    first_line(&task.command),
                    exit.describe()
                ));
            }
        }
        lines
    }
}
