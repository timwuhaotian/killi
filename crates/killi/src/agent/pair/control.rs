//! The pair the session holds: ending it, stopping it and what the terminal reads about
//! the one that stands.

use super::*;

impl Agent {
    /// Ends the standing pair as stopped, from `/pair stop`.
    pub fn pair_stop(&mut self) {
        if self.pair_active() {
            self.pair_finish(Outcome::Stopped);
        }
    }

    /// Ends the pair, keeping each role's counts and noting the run in the session's log.
    /// Unknown entry types don't disturb a resume, so the note is only ever read by people.
    pub(super) fn pair_finish(&mut self, outcome: Outcome) {
        let Some(pair) = self.pair.as_mut() else {
            return;
        };
        if pair.outcome.is_some() {
            return;
        }
        let log_name = |child: &Agent| {
            child
                .session
                .log_path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let logs: Vec<String> = [&pair.mentor, &pair.executor]
            .iter()
            .filter_map(|child| child.as_ref().map(|child| log_name(child)))
            .collect();
        let mentor_stats = pair
            .mentor
            .take()
            .map(|mut mentor| std::mem::take(&mut mentor.stats));
        let executor_stats = pair
            .executor
            .take()
            .map(|mut executor| std::mem::take(&mut executor.stats));
        if let (Some(mentor), Some(executor)) = (mentor_stats, executor_stats) {
            pair.stats = Some((mentor, executor));
        }
        let entry = json!({
            "type": "pair",
            "task": pair.task_first_line(),
            "rounds": pair.rounds,
            "outcome": outcome.label(),
            "mentor": pair.config.mentor_model,
            "executor": pair.config.executor_model,
            "logs": logs,
        });
        let _ = self.session.record(&entry);
        if let Some(pair) = self.pair.as_mut() {
            pair.outcome = Some(outcome);
        }
    }

    /// Whether a pair stands that hasn't ended: driving now, or paused.
    pub fn pair_active(&self) -> bool {
        self.pair
            .as_ref()
            .is_some_and(|pair| pair.outcome.is_none())
    }

    /// The terminal's handles to the running pair, if one stands.
    pub fn pair_ctl(&self) -> Option<PairControls> {
        self.pair.as_ref().map(|pair| pair.ctl.clone())
    }

    /// One line on the pair that stands: its models, rounds and where it is.
    pub fn pair_status(&self) -> Option<String> {
        let pair = self.pair.as_ref()?;
        let config = &pair.config;
        let where_at = match pair.outcome {
            Some(outcome) => format!("ended {}", outcome.label()),
            None => pair.ctl.progress.borrow().clone(),
        };
        let where_at = if where_at.is_empty() {
            "starting".to_string()
        } else {
            where_at
        };
        // The live progress counts the round in flight as round 1, so an active pair never
        // shows 0 rounds; an ended pair shows exactly what ran.
        let rounds = if pair.outcome.is_none() {
            pair.rounds.max(1)
        } else {
            pair.rounds
        };
        Some(format!(
            "Pair · mentor {} ({}) + executor {} ({}) · {} round{} · {where_at}",
            config.mentor_model,
            config.mentor_effort,
            config.executor_model,
            config.executor_effort,
            rounds,
            if rounds == 1 { "" } else { "s" },
        ))
    }

    /// Each role's counts for the split `/usage` shows. Reads the running agents, or what
    /// the ended pair kept.
    pub fn pair_split(&self) -> Option<[RoleCounts; 2]> {
        let pair = self.pair.as_ref()?;
        let counts = |stats: &Stats| RoleCounts {
            requests: stats.requests,
            tool_calls: stats.tool_calls,
            prompt: stats.usage.prompt,
            cached: stats.usage.cached,
            completion: stats.usage.completion,
        };
        match (&pair.mentor, &pair.executor, &pair.stats) {
            (Some(mentor), Some(executor), _) => {
                Some([counts(&mentor.stats), counts(&executor.stats)])
            }
            (_, _, Some((mentor, executor))) => Some([counts(mentor), counts(executor)]),
            _ => None,
        }
    }

    /// How the pair that stands ended, if it did.
    pub fn pair_outcome(&self) -> Option<Outcome> {
        self.pair.as_ref().and_then(|pair| pair.outcome)
    }
}
