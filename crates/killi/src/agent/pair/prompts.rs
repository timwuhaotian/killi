//! The prompts the pair's roles run on: the mentor's plan and review, the executor's
//! handoff and the replan an interjection brings.

use super::*;

pub fn kickoff_prompt(task: &str) -> String {
    format!(
        "You are the mentor in a mentor/executor pair working on this task:\n\n{task}\n\nPlan only: you cannot change files, and your tools are read-only. Write the plan the executor carries out: concrete steps, the files and commands each needs, and what done looks like. Do not write {DONE_MARK} in the plan.\n\nAfter each executor turn you get its report back. Then either send concrete feedback for the next round, or — only when the task is truly done — end your message with one line holding exactly `{DONE_MARK}`."
    )
}

pub fn handoff_prompt(plan: &str, marked_done: bool) -> String {
    let nudge = if marked_done {
        format!(" You wrote {DONE_MARK} last round: only the mentor ends the pair.")
    } else {
        String::new()
    };
    format!(
        "Carry out the mentor's plan. You have the full tools; the mentor reviews your report after each turn and decides what is next. You never end the pair yourself: never write {DONE_MARK}.{nudge}\n\n<plan>\n{plan}\n</plan>\n\nEnd your turn with a report: what changed, the commands you ran and their results, and what is left."
    )
}

pub fn review_prompt(round: u32, report: &str) -> String {
    format!(
        "The executor reports back on round {round}:\n\n<report>\n{report}\n</report>\n\nReview it against the plan and the task. If the task is truly done, end your message with one line holding exactly `{DONE_MARK}` and nothing else on it. Otherwise send concrete feedback and instructions for the next round."
    )
}

pub fn replan_prompt(messages: &[String]) -> String {
    format!(
        "The user interrupts with new direction:\n\n{}\n\nRe-plan from everything so far: write the revised plan the executor carries out next.",
        messages.join("\n\n")
    )
}
