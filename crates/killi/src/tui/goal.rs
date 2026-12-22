use super::*;

pub(super) fn goal_command(app: &mut App, agent: &mut Agent, arg: &str) {
    let arg = arg.trim();
    let (verb, rest) = arg.split_once(char::is_whitespace).unwrap_or((arg, ""));
    let rest = rest.trim();
    let Some(current) = agent.goal() else {
        if arg.is_empty() {
            app.notice(crate::goal::EMPTY);
        } else if matches!(
            verb,
            "pause" | "resume" | "done" | "clear" | "off" | "deadline"
        ) {
            app.notice("No session goal. Set one with /goal <text>.");
        } else {
            let text = if verb == "edit" { rest } else { arg };
            match agent.set_goal(text) {
                Ok(()) => app.notice(&format!(
                    "Session goal: {}",
                    agent.goal().expect("set").text
                )),
                Err(e) => app.error_report(&e),
            }
        }
        return;
    };
    if arg.is_empty() {
        app.notice(&current.describe(crate::goal::now_ms()));
        return;
    }
    if verb == "resume" && !rest.is_empty() {
        app.error("Use /goal resume without an argument.");
        return;
    }
    let result = match verb {
        "edit" => agent.edit_goal(rest),
        "pause" => agent.pause_goal(rest),
        "resume" => agent.resume_goal(),
        "done" => agent.finish_goal(rest),
        "clear" | "off" => agent.clear_goal_with_reason(rest),
        "deadline" if rest == "off" => agent.set_goal_deadline(None),
        "deadline" => match crate::goal::deadline_at(rest, crate::goal::now_ms()) {
            Ok(deadline) => agent.set_goal_deadline(Some(deadline)),
            Err(e) => {
                app.error(&e);
                return;
            }
        },
        _ => agent.set_goal(arg),
    };
    match result {
        Ok(()) => match verb {
            "resume" => {
                app.notice(&format!("Goal working: {}", current.text));
                app.next_input = Some(Input::GoalResume);
            }
            "clear" | "off" => app.notice(&format!("Goal cleared: {}", current.text)),
            "deadline" => app.notice(
                &agent
                    .goal()
                    .expect("a goal remains")
                    .describe(crate::goal::now_ms()),
            ),
            "edit" => app.notice(&format!("Goal replaced: {} → {}", current.text, rest)),
            "pause" => app.notice(&format!("Goal resting: {}", current.text)),
            "done" => app.notice(&format!("Goal done: {}", current.text)),
            _ => app.notice(&format!("Goal replaced: {} → {arg}", current.text)),
        },
        Err(e) => app.error_report(&e),
    }
}

pub(super) fn goal_expired(app: &mut App, expired: Result<bool>) {
    match expired {
        Ok(true) => app.notice("The session goal passed its deadline and is blocked. Extend or remove the deadline, then /goal resume."),
        Ok(false) => {}
        Err(e) => app.error_report(&e),
    }
}

fn changes_goal(app: &App, arg: &str) -> bool {
    let arg = arg.trim();
    if arg.is_empty() {
        return false;
    }
    let (verb, rest) = arg.split_once(char::is_whitespace).unwrap_or((arg, ""));
    let rest = rest.trim();
    let goal = app.controls.goal.borrow();
    let goal = goal.as_ref();
    match verb {
        "resume" => {
            rest.is_empty()
                && goal.is_some_and(|goal| {
                    matches!(
                        goal.status,
                        crate::goal::GoalStatus::Resting | crate::goal::GoalStatus::Blocked
                    ) && goal
                        .deadline_ms
                        .is_none_or(|deadline| deadline > crate::goal::now_ms())
                })
        }
        "edit" => !rest.is_empty(),
        "deadline"
            if rest == "off" || crate::goal::deadline_at(rest, crate::goal::now_ms()).is_ok() =>
        {
            goal.is_some_and(|goal| {
                goal.status != crate::goal::GoalStatus::Done
                    && (rest != "off" || goal.deadline_ms.is_some())
            })
        }
        "deadline" => false,
        "done" => goal.is_some_and(|goal| goal.status != crate::goal::GoalStatus::Done),
        "pause" => goal.is_some_and(|goal| {
            !matches!(
                goal.status,
                crate::goal::GoalStatus::Done | crate::goal::GoalStatus::Resting
            )
        }),
        "clear" | "off" => goal.is_some(),
        _ => true,
    }
}

pub(super) fn interrupt_for_goal(app: &mut App, event: &TermEvent) -> bool {
    if app.asking.is_some() {
        return false;
    }
    let TermEvent::Key(key) = event else {
        return false;
    };
    let submit = (key.code == KeyCode::Enter && !newline_key(key))
        || (key.code == KeyCode::Char('s') && key.modifiers.contains(KeyModifiers::CONTROL));
    if !submit {
        return false;
    }
    let text = app.editor.text().trim();
    let Some(command) = text.strip_prefix('/') else {
        return false;
    };
    let (name, arg) = command
        .split_once(char::is_whitespace)
        .unwrap_or((command, ""));
    if name != "goal" || !changes_goal(app, arg) {
        return false;
    }
    let arg = arg.trim().to_string();
    app.editor.take();
    app.next_input = Some(Input::Command("goal".into(), arg, Vec::new()));
    true
}
