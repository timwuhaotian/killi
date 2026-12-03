use super::*;

mod child;
mod crew;
mod group;
mod swarm;

pub(super) use crew::{Child, ChildDone, Crew, Job, Unfinished, add_stats, tag};
pub(super) use swarm::swarm_work;

use background::{BgStart, BgWork, Partial, Route, moved_note};
use dispatch::neutralize_in_place;

pub(super) const MAX_SWARM_AGENTS_PER_TURN: usize = crate::swarm::MAX_ITEMS;

/// What an item that never started is told: the provider limited one of the group's members,
/// and every one after it would fail the same way.
fn not_run_note(hit: usize, kind: ErrorKind) -> String {
    let limit = match kind {
        ErrorKind::Quota => "has spent its quota",
        _ => "is rate-limiting requests",
    };
    format!(
        "Not run: the provider {limit} (subagent #{} failed on it), so the rest of this group was not run into the same limit. Run the remaining work again once it clears.",
        hit + 1
    )
}

pub(super) const CHILD_REMINDER: &str = "<system-reminder>You are a subagent and cannot start other subagents. Do not call agent or agent_swarm, even if earlier instructions or a mode such as swarm or orchestrate ask you to delegate. Do the assigned work yourself, without waiting on anything in the background, and report any blockers to your parent.</system-reminder>";

/// Plan mode as a child hears it: the limits of `plan::ON`, but its plan goes in its final
/// message, since `exit_plan_mode` is the main session's tool (`child_tools`).
pub(super) const CHILD_PLAN_ON: &str = "<system-reminder>Plan mode is on. Research and plan only: write and edit are blocked, and bash runs only read-only commands. When your plan is ready, write it in your final message instead of calling exit_plan_mode.</system-reminder>";

fn child_prompt(prompt: &str) -> String {
    format!("{}\n\n{CHILD_REMINDER}", subagent_prompt(prompt))
}

/// The task prompt with its reporting convention: the parent tells a real result from a
/// stuck subagent by the final line, without parsing free text in code. A task another session
/// sent reports the same way.
pub(crate) fn subagent_prompt(prompt: &str) -> String {
    format!(
        "{prompt}\n\nEnd your final message with one line: `Status: ready` when the work is done, `blocked` (say what you need), `failed` (say what failed), or `waiting` (say what you wait on)."
    )
}

/// A subagent's log file name in the session folder.
fn log_name(agent: &Agent) -> String {
    agent
        .session
        .log_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub(super) fn reserve_swarm(used: usize, requested: usize) -> Result<(), String> {
    let remaining = MAX_SWARM_AGENTS_PER_TURN.saturating_sub(used);
    if requested > remaining {
        return Err(format!(
            "This turn's swarm budget has {remaining} subagents left, but this call needs {requested}. Use fewer items or finish with the existing reports; the total limit is {MAX_SWARM_AGENTS_PER_TURN}."
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_task_overrides_inherited_delegation_instructions() {
        let prompt = child_prompt("Do the task.");
        assert!(prompt.starts_with("Do the task."));
        assert!(prompt.contains("Status: ready"));
        assert!(prompt.ends_with(CHILD_REMINDER));
        assert!(CHILD_REMINDER.contains("agent_swarm"));
        assert!(
            CHILD_REMINDER.starts_with("<system-reminder>")
                && CHILD_REMINDER.ends_with("</system-reminder>")
        );
        assert!(!subagent_prompt("Do the task.").contains(CHILD_REMINDER));
    }
}
