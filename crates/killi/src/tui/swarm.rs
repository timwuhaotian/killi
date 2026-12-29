use std::time::{Duration, Instant};

use super::banner;
use super::text::{self, BOLD, DANGER, DIM, FAINT, LAGOON, RESET};
use super::{QUARTER, clip, clock, fit, gist, tool_text};

const NAME_MAX: usize = 24;

const STRIP_ROWS: usize = 3;

const METER: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Queued,
    Running,
    Done,
    Failed,
}

struct Member {
    item: String,
    state: State,
    started: Option<Instant>,
    ended: Option<Instant>,

    calls: usize,
    doing: String,
    retry: Option<String>,
}

pub struct Swarm {
    pub id: String,
    description: String,
    started: Instant,
    paused_at: Option<Instant>,
    members: Vec<Member>,
}

impl Swarm {
    pub fn new(id: String, description: String, items: Vec<String>) -> Self {
        let members = items
            .iter()
            .map(|item| Member {
                item: text::sanitize_row(item)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
                state: State::Queued,
                started: None,
                ended: None,
                calls: 0,
                doing: String::new(),
                retry: None,
            })
            .collect();
        Self {
            id,
            description: text::sanitize_row(&description).into_owned(),
            started: Instant::now(),
            paused_at: None,
            members,
        }
    }

    pub fn start(&mut self, index: usize) {
        if let Some(member) = self
            .members
            .get_mut(index)
            .filter(|m| m.state == State::Queued)
        {
            member.state = State::Running;
            member.started = Some(Instant::now());
        }
    }

    pub fn call(&mut self, index: usize, summary: &str) {
        self.start(index);
        if let Some(member) = self.members.get_mut(index) {
            member.calls += 1;
            member.doing = tool_text(summary);
            member.retry = None;
        }
    }

    pub fn retry(&mut self, index: usize, attempt: u32, wait: Duration, reason: &str) {
        self.start(index);
        if let Some(member) = self.members.get_mut(index) {
            member.retry = Some(format!(
                "⚠ retry {attempt} in {} · {}",
                clock(wait),
                clip(&text::sanitize_row(&gist(reason)), 32)
            ));
        }
    }

    pub fn finish(&mut self, index: usize, failed: bool) -> Option<(String, usize, Duration)> {
        self.start(index);
        let member = self.members.get_mut(index)?;
        let now = Instant::now();
        member.state = if failed { State::Failed } else { State::Done };
        member.ended = Some(now);
        let took = now.duration_since(member.started.unwrap_or(now));
        Some((member.item.clone(), member.calls, took))
    }

    fn count(&self, state: State) -> usize {
        self.members.iter().filter(|m| m.state == state).count()
    }

    pub fn unfinished(&self) -> bool {
        self.members.iter().any(|m| m.state != State::Done)
    }

    pub fn pause(&mut self) {
        let paused_at = *self.paused_at.get_or_insert_with(Instant::now);
        for member in &mut self.members {
            if member.state == State::Running {
                member.ended = Some(paused_at);
                member.retry = None;
            }
        }
    }

    pub fn rows(&self, width: usize, frame: usize, budget: usize) -> Vec<String> {
        let active = if self.paused_at.is_some() {
            'Ⅱ'
        } else {
            QUARTER[frame % QUARTER.len()]
        };
        let mut rows = vec![self.header(width, active)];
        let mut room = budget.saturating_sub(1);
        let name = self
            .members
            .iter()
            .map(|m| text::width(&m.item))
            .max()
            .unwrap_or(0)
            .clamp(6, NAME_MAX)
            .min(width.saturating_sub(26) / 2)
            .max(6);
        if self.members.len() <= room {
            rows.extend(
                self.members
                    .iter()
                    .map(|m| member_row(m, width, active, name)),
            );
            return rows;
        }
        let strip = self.strip(width, active);
        room = room.saturating_sub(strip.len());
        rows.extend(strip);
        let working: Vec<&Member> = self
            .members
            .iter()
            .filter(|m| m.state == State::Running)
            .collect();
        let shown = if working.len() <= room {
            working.len()
        } else {
            room.saturating_sub(1)
        };
        rows.extend(
            working
                .iter()
                .take(shown)
                .map(|m| member_row(m, width, active, name)),
        );
        if working.len() > shown {
            let status = if self.paused_at.is_some() {
                "paused"
            } else {
                "working"
            };
            let more = working.len() - shown;
            rows.push(fit(&format!("  {DIM}… {more} more {status}{RESET}"), width));
        }
        rows
    }

    fn header(&self, width: usize, active: char) -> String {
        let (total, running, waiting, failed) = (
            self.members.len(),
            self.count(State::Running),
            self.count(State::Queued),
            self.count(State::Failed),
        );
        let finished = total - running - waiting;
        let counts = |with_waiting: bool| {
            let mut parts = vec![format!("{finished}/{total} done")];
            if running > 0 && self.paused_at.is_none() {
                parts.push(format!("{running} running"));
            }
            if with_waiting && waiting > 0 {
                parts.push(format!("{waiting} queued"));
            }
            if failed > 0 {
                parts.push(format!("{DANGER}{failed} failed{RESET}{DIM}"));
            }
            let end = self.paused_at.unwrap_or_else(Instant::now);
            parts.push(clock(end.duration_since(self.started)));
            format!(
                "{DIM}{}{RESET}",
                parts.join(&format!(" {FAINT}·{RESET}{DIM} "))
            )
        };
        let meter = banner::bar(finished as f32 / total.max(1) as f32, METER);
        let label = if self.paused_at.is_some() {
            "swarm paused · /swarm resume ·"
        } else {
            "swarm"
        };
        let lead = format!("{BOLD}{LAGOON}{active}{RESET} {BOLD}{LAGOON}{label}{RESET} ");
        let tails = [
            format!(" {meter} {}", counts(true)),
            format!(" {meter} {}", counts(false)),
            format!(" {}", counts(false)),
        ];
        let wanted = text::width(&self.description).min(NAME_MAX + 4);
        let left = |tail: &String| width.saturating_sub(text::width(&lead) + text::width(tail));

        let tail = if left(&tails[0]) >= wanted {
            &tails[0]
        } else if left(&tails[1]) >= wanted.min(10) {
            &tails[1]
        } else {
            &tails[2]
        };
        if self.paused_at.is_some() && left(tail) < 8 {
            return fit(&format!("{lead}{}", tail.trim_start()), width);
        }
        let room = left(tail).max(8);
        fit(
            &format!("{lead}{}{tail}", clip(&self.description, room)),
            width,
        )
    }

    fn strip(&self, width: usize, active: char) -> Vec<String> {
        let cells: Vec<String> = self
            .members
            .iter()
            .map(|m| glyph(m.state, active))
            .collect();
        cells
            .chunks(width.saturating_sub(4).max(1))
            .take(STRIP_ROWS)
            .map(|row| format!("  {}", row.concat()))
            .collect()
    }
}

fn clip_middle(text: &str, max: usize) -> String {
    if text::width(text) <= max {
        return text.to_string();
    }
    let max = max.max(2);
    let tail_room = (max - 1) * 2 / 3;
    let head_room = max - 1 - tail_room;
    let mut head = String::new();
    for c in text.chars() {
        if text::width(&head) + text::width(c.encode_utf8(&mut [0; 4])) > head_room {
            break;
        }
        head.push(c);
    }
    let mut tail: Vec<char> = Vec::new();
    for c in text.chars().rev() {
        let used: usize = tail
            .iter()
            .map(|c| text::width(c.encode_utf8(&mut [0; 4])))
            .sum();
        if used + text::width(c.encode_utf8(&mut [0; 4])) > tail_room {
            break;
        }
        tail.push(c);
    }
    format!("{head}…{}", tail.iter().rev().collect::<String>())
}

fn glyph(state: State, active: char) -> String {
    match state {
        State::Queued => format!("{FAINT}○{RESET}"),
        State::Running => format!("{BOLD}{LAGOON}{active}{RESET}"),
        State::Done => format!("{LAGOON}✓{RESET}"),
        State::Failed => format!("{BOLD}{DANGER}✗{RESET}"),
    }
}

fn member_row(member: &Member, width: usize, active: char, name: usize) -> String {
    let item = clip_middle(&member.item, name);
    let item = format!(
        "{item}{}",
        " ".repeat(name.saturating_sub(text::width(&item)))
    );
    let item = match member.state {
        State::Running | State::Failed => item,
        State::Queued | State::Done => format!("{DIM}{item}{RESET}"),
    };
    let stats = member.started.map_or(String::new(), |started| {
        let took = member
            .ended
            .unwrap_or_else(Instant::now)
            .duration_since(started);
        format!(
            "  {DIM}{:>5} {FAINT}·{RESET}{DIM} {:<8}{RESET}",
            clock(took),
            crate::tools::count(member.calls, "call")
        )
    });
    let action = member.retry.as_ref().unwrap_or(&member.doing);
    let doing = if member.state == State::Running && !action.is_empty() {
        format!("  {DIM}{action}{RESET}")
    } else {
        String::new()
    };
    fit(
        &format!("  {} {item}{stats}{doing}", glyph(member.state, active)),
        width,
    )
}

pub fn finished_row(
    item: &str,
    failed: bool,
    calls: usize,
    took: Duration,
    width: usize,
) -> String {
    let glyph = glyph(if failed { State::Failed } else { State::Done }, QUARTER[0]);
    let note = format!(
        " {DIM}· {} · {}{RESET}",
        clock(took),
        crate::tools::count(calls, "call")
    );
    let note = if failed {
        format!(" {DANGER}failed{RESET}{note}")
    } else {
        note
    };
    let room = width.saturating_sub(text::width(&note) + 6).max(8);
    fit(
        &format!("  {DIM}↳{RESET} {glyph} {}{note}", clip_middle(item, room)),
        width,
    )
}

#[cfg(test)]
mod tests;
