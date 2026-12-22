use super::*;
use crate::agent::{BgFuture, BgState, BgTask, MAX_BACKGROUND};
use picker::PickerChoice;

pub(super) const MAX_WAKES: usize = 10;

const SHOWN: usize = 4;

pub(super) async fn next_work(
    rx: &mut Option<mpsc::UnboundedReceiver<BgFuture>>,
) -> Option<BgFuture> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

impl App {
    pub(super) fn background_working(&self) -> usize {
        self.controls.background.borrow().working()
    }

    pub(super) fn background_ticking(&self) -> bool {
        let registry = self.controls.background.borrow();
        registry.working() > 0 || (registry.undelivered() > 0 && self.wakes_allowed())
    }

    pub(super) fn on_background_work(&mut self, work: BgFuture) {
        self.bg_running.push(work);
        self.live_tasks();
    }

    pub(super) fn on_background_done(&mut self, id: u32) {
        self.live_tasks();
        let line = {
            let registry = self.controls.background.borrow();
            let Some(task) = registry.tasks.get(&id) else {
                return;
            };
            let took = clock(task.started.elapsed());
            let label = clip(&text::sanitize_row(&task.label), 48);
            match (task.state, &task.report) {
                (BgState::Done, Some((_, false))) => {
                    format!("{LAGOON}✓{RESET} {DIM}task {id} · {label} · finished in {took}{RESET}")
                }
                (BgState::Done, _) => {
                    format!("{WARN}✗{RESET} {DIM}task {id} · {label} · failed after {took}{RESET}")
                }
                _ => format!(
                    "{FAINT}■{RESET} {DIM}task {id} · {label} · stopped after {took}{RESET}"
                ),
            }
        };

        if self.busy.is_some() && self.last_kind == Kind::Text && !self.held_blank {
            self.held_asides.push(Line::Fit(line));
        } else {
            self.begin(Kind::Tool);
            self.emit(Line::Fit(line));
        }
        let waiting = self.controls.background.borrow().undelivered();
        if self.busy.is_none() && waiting > 0 && !self.wakes_allowed() {
            let why = if let Some(status) = self.goal_pause_reason() {
                format!("the session goal is {status}")
            } else if self.wake_held {
                "you interrupted the last turn".to_string()
            } else {
                format!("background work started {MAX_WAKES} turns since your last message")
            };
            self.notice(&format!(
                "{} waiting: {why}, so the agent reads {} with your next message.",
                tools_count(waiting, "report"),
                if waiting == 1 { "it" } else { "them" }
            ));
        }
    }

    fn goal_pause_reason(&self) -> Option<&'static str> {
        self.controls
            .goal
            .borrow()
            .as_ref()
            .and_then(|goal| match goal.status {
                crate::goal::GoalStatus::Resting => Some("resting"),
                crate::goal::GoalStatus::Blocked => Some("blocked"),
                _ => None,
            })
    }

    fn wakes_allowed(&self) -> bool {
        self.wakes < MAX_WAKES && !self.wake_held && self.goal_pause_reason().is_none()
    }

    pub(super) fn take_wake(&mut self) -> Option<Input> {
        let waiting = self.controls.background.borrow().undelivered() > 0;
        if !(waiting && self.wakes_allowed() && self.schedule_ready()) {
            return None;
        }
        self.recap = None;
        Some(Input::Wake)
    }

    pub(super) fn background_rows(&self, width: usize) -> Vec<String> {
        let registry = self.controls.background.borrow();
        let working: Vec<(&u32, &BgTask)> = registry
            .tasks
            .iter()
            .filter(|(_, task)| !task.ended())
            .collect();
        let mut rows = Vec::new();
        for (id, task) in working.iter().take(SHOWN) {
            let label = clip(&text::sanitize_row(&task.label), 40);
            let row = match task.state {
                BgState::Queued => format!(
                    "  {FAINT}○{RESET} {DIM}task {id} · {label} · waiting for a slot ({MAX_BACKGROUND} run at once){RESET}"
                ),
                _ => {
                    let frame = QUARTER[self.spinner % QUARTER.len()];
                    let members = if task.members > 1 {
                        format!(" · {}/{} done", task.finished_members, task.members)
                    } else {
                        String::new()
                    };
                    let last = task
                        .last
                        .as_deref()
                        .map(|last| format!(" · {}", gist(last)))
                        .unwrap_or_default();
                    format!(
                        "  {LAGOON}{frame}{RESET} {DIM}task {id} · {label} · {}{members} · {}{last}{RESET}",
                        clock(task.started.elapsed()),
                        tools_count(task.calls as usize, "call")
                    )
                }
            };
            rows.push(fit(&row, width));
        }
        if working.len() > SHOWN {
            rows.push(fit(
                &format!(
                    "  {DIM}… {} more in the background{RESET}",
                    working.len() - SHOWN
                ),
                width,
            ));
        }
        rows
    }

    pub(super) fn pause_background(&mut self) {
        let working = self.background_working();
        self.bg_running = FuturesUnordered::new();

        if let Some(rx) = &mut self.bg_rx {
            while rx.try_recv().is_ok() {}
        }
        self.controls.background.borrow_mut().clear();
        self.wakes = 0;
        self.wake_held = false;
        self.live_tasks();
        if working > 0 {
            self.notice(&format!(
                "Paused {} working in the background; resuming that session continues {}.",
                tools_count(working, "subagent task"),
                if working == 1 { "it" } else { "them" }
            ));
        }
    }

    pub(super) fn resume_background(&mut self, agent: &mut Agent) {
        let resumed = agent.resume_background();
        if resumed > 0 {
            self.live_tasks();
            self.notice(&format!(
                "Continuing {} paused when this session stopped.",
                tools_count(resumed, "background subagent task")
            ));
        }
    }

    pub(super) fn background_since(&self, since: Option<u64>) -> Vec<String> {
        let Some(since) = since else {
            return Vec::new();
        };
        self.controls
            .background
            .borrow()
            .worked_since(since)
            .into_iter()
            .map(|id| format!("background task {id}"))
            .collect()
    }

    pub(super) fn open_quit_picker(&mut self) {
        let working = self.background_working();
        let options = vec![
            (
                "Pause them".to_string(),
                "quit; resuming this session continues them".to_string(),
                PickerChoice::Quit(true),
            ),
            (
                "Stop them".to_string(),
                "quit and drop their work".to_string(),
                PickerChoice::Quit(false),
            ),
            (
                "Stay".to_string(),
                "keep the session open".to_string(),
                PickerChoice::Stay,
            ),
        ];
        self.picker = Some(Picker::new(
            format!(
                "{} still working in the background",
                tools_count(working, "subagent task")
            ),
            options,
            0,
        ));
    }
}

fn tools_count(n: usize, what: &str) -> String {
    crate::tools::count(n, what)
}
