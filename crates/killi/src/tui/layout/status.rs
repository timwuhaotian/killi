use super::super::*;
use super::status_layout;

impl App {
    pub(in crate::tui) fn status_line(&self, width: usize) -> String {
        if self.needs_provider {
            let mut head = vec!["no provider".to_string()];
            if self.controls.plan.get() {
                head.push(format!("{LAGOON}plan mode{RESET}{DIM}"));
            }
            if self.controls.swarm.get() {
                head.push(format!("{LAGOON}swarm{RESET}{DIM}"));
            }
            if self.controls.mode.get() == Mode::Orchestrate {
                head.push(format!("{LAGOON}orchestrate{RESET}{DIM}"));
            }
            if self.controls.verbosity.get() == Verbosity::UltraConcise {
                head.push(format!("{LAGOON}concise{RESET}{DIM}"));
            }
            if let Some(goal) = self.controls.goal.borrow().as_ref() {
                head.push(format!("{LAGOON}goal:{}{RESET}{DIM}", goal.status.as_str()));
            }
            return format!("{DIM}{}{RESET}", fit(&head.join(&dot()), width));
        }
        let mut head = vec![self.status.model.clone()];
        if let Some((word, value)) = thinking_parts(&self.status.thinking) {
            let value = tint(EFFORT, value);
            head.push(if word.is_empty() {
                value
            } else {
                format!("{word} {value}")
            });
        }
        if let Some(backup) = self
            .status
            .backup
            .as_deref()
            .filter(|backup| *backup != self.status.model.as_str())
        {
            head.push(format!("{} {}", label("backup"), backup));
        }
        if self.controls.plan.get() {
            head.push(format!("{LAGOON}plan mode{RESET}{DIM}"));
        }

        let yielding: Vec<String> = [
            self.controls
                .swarm
                .get()
                .then(|| format!("{LAGOON}swarm{RESET}{DIM}")),
            (self.controls.mode.get() == Mode::Orchestrate)
                .then(|| format!("{LAGOON}orchestrate{RESET}{DIM}")),
            (self.controls.verbosity.get() == Verbosity::UltraConcise)
                .then(|| format!("{LAGOON}concise{RESET}{DIM}")),
            self.controls
                .goal
                .borrow()
                .as_ref()
                .map(|goal| format!("{LAGOON}goal:{}{RESET}{DIM}", goal.status.as_str())),
        ]
        .into_iter()
        .flatten()
        .collect();
        let with = |from: usize| {
            let parts: Vec<_> = head.iter().chain(&yielding[from..]).cloned().collect();
            parts.join(&dot())
        };
        for from in 0..=yielding.len() {
            if let Some(line) = status_layout(&with(from), &self.status, width) {
                return line;
            }
        }
        format!("{DIM}{}{RESET}", fit(&with(0), width))
    }
}
