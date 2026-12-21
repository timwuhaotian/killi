use super::*;

pub(super) const UNFINISHED: &str = "<system-reminder>Your reply ends with a colon, so something was meant to follow it, but nothing did. If you meant to look something up or run something, do it now with a tool call. If you had nothing more to say, answer in one short sentence. Don't repeat your last reply.</system-reminder>";

pub(super) const ANNOUNCED: &str = "<system-reminder>Your reply says what you will do next, but the turn ended without a tool call. If you meant to do it, do it now with a tool call. If it is already done or nothing more is needed, answer in one short sentence. Don't repeat your last reply.</system-reminder>";

pub(super) const MAX_UNFINISHED: u32 = 2;

pub(super) const ANNOUNCED_AGAIN: &str = "<system-reminder>You stopped short again: your reply announces the next step instead of taking it, after being asked once already. Do not announce it again. Make the tool call for that step in this reply, or, if something blocks you or the work is actually done, say exactly that in one short sentence as your final answer.</system-reminder>";

pub(super) const UNSTARTED: &str = "<system-reminder>This turn has made no tool call yet, and your reply ended it. If the request needs work — looking something up, running something, changing something — start it now with a tool call. If your reply already answers it in full, or it asked you to wait, answer in one short sentence. Don't repeat your last reply.</system-reminder>";

pub(super) const CUT_THINKING: &str = "<system-reminder>Your last reply hit the output token limit while you were still thinking, before any text or tool call, so nothing of it was kept. Don't think that long again: settle the next step in a few sentences, then make the tool call or give your answer.</system-reminder>";

pub(super) fn thought_only(reply: &Reply) -> bool {
    reply.text.trim().is_empty() && reply.tool_calls.is_empty()
}

pub(super) fn answer(held: String, last: String) -> String {
    if held.is_empty() || last.contains(held.as_str()) {
        last
    } else if last.trim().is_empty() {
        held
    } else {
        format!("{held}\n\n{last}")
    }
}

pub(super) fn bookkeeping(call: &ToolCall) -> bool {
    matches!(
        call.name.as_str(),
        "todo_write" | "later" | "task_stop" | "task_output"
    )
}

pub(super) fn ends_with_question(text: &str) -> bool {
    last_line_ends_with(text, &['?', '？'])
}

pub(super) fn ends_with_colon(text: &str) -> bool {
    last_line_ends_with(text, &[':', '：'])
}

pub(super) fn unfinished(text: &str, unstarted: bool) -> Option<(&'static str, &'static str)> {
    if ends_with_colon(text) {
        Some((
            "The reply ended on a colon with nothing after it. Asked the agent to go on.",
            UNFINISHED,
        ))
    } else if ends_with_intent(text) {
        Some((
            "The reply announced a next step and stopped. Asked the agent to go on.",
            ANNOUNCED,
        ))
    } else if unstarted && is_short(text) && !ends_with_question(text) {
        Some((
            "The reply ended the turn before any tool ran. Asked the agent to go on.",
            UNSTARTED,
        ))
    } else {
        None
    }
}

const INTENT_MAX_CHARS: usize = 200;

fn is_short(text: &str) -> bool {
    text.trim().chars().count() <= INTENT_MAX_CHARS
}

const INTENT_OPENERS: &[&str] = &[
    "let me",
    "let's",
    "i'll",
    "i will",
    "i'm going to",
    "now i'll",
    "next i'll",
    "on it",
    "我来",
    "让我",
    "我先",
    "我去",
    "接下来我",
];

const NOT_STEPS: &[&str] = &[
    "according",
    "assuming",
    "awaiting",
    "bring",
    "deferring",
    "during",
    "evening",
    "existing",
    "failing",
    "holding",
    "keeping",
    "leaving",
    "matching",
    "missing",
    "morning",
    "outstanding",
    "passing",
    "pausing",
    "pending",
    "remaining",
    "skipping",
    "standing",
    "stopping",
    "string",
    "using",
    "waiting",
    "working",
];

pub(super) fn ends_with_intent(text: &str) -> bool {
    let text = text.trim();
    if ends_with_question(text) {
        return false;
    }
    let short = is_short(text);
    let Some(line) = text.lines().rev().find(|line| !line.trim().is_empty()) else {
        return false;
    };
    let line = line.trim_end_matches(['.', '。', '…', '!', '！', ' ']);
    let clause = [
        ". ", "! ", "; ", ": ", "— ", "– ", "。", "；", "：", "！", "，",
    ]
    .iter()
    .filter_map(|mark| line.rfind(mark).map(|at| at + mark.len()))
    .max()
    .map_or(line, |at| &line[at..])
    .trim()
    .to_lowercase();
    if clause.starts_with("let me know") {
        return false;
    }
    let sentence = [". ", "! ", "; ", "。", "；", "！"]
        .iter()
        .filter_map(|mark| line.rfind(mark).map(|at| at + mark.len()))
        .max()
        .map_or(line, |at| &line[at..])
        .trim()
        .to_lowercase();
    if !short {
        return names_a_coming_phase(&sentence)
            || opens_with_gerund(&clause)
            || opens_with_zh_step(&sentence)
            || ends_with_zh_sequence(&sentence)
            || ["let me", "let's", "now i'll", "next i'll"]
                .iter()
                .any(|opener| clause.starts_with(opener))
            || INTENT_OPENERS
                .iter()
                .filter(|opener| !opener.is_ascii())
                .any(|opener| clause.starts_with(opener));
    }
    names_a_coming_phase(&sentence)
        || opens_with_gerund(&clause)
        || opens_with_zh_step(&sentence)
        || ends_with_zh_sequence(&sentence)
        || INTENT_OPENERS.iter().any(|opener| {
            clause.strip_prefix(opener).is_some_and(|rest| {
                rest.is_empty() || !opener.is_ascii() || rest.starts_with([' ', ','])
            })
        })
}

fn names_a_coming_phase(sentence: &str) -> bool {
    let words: Vec<&str> = sentence
        .split(|c: char| !c.is_ascii_alphanumeric() && c != ':' && c != ',')
        .filter(|word| !word.is_empty())
        .collect();
    if words
        .iter()
        .any(|word| word.trim_end_matches([':', ',']) == "you")
        || sentence.contains('你')
    {
        return false;
    }
    let next = words.iter().enumerate().any(|(at, word)| match *word {
        "next" => at + 1 == words.len(),
        "next:" | "next," => true,
        _ => false,
    });
    next || words
        .iter()
        .any(|word| word.trim_end_matches([':', ',']) == "starting")
        || sentence.contains("接下来")
        || sentence.contains("下一步")
}

fn opens_with_gerund(clause: &str) -> bool {
    let clause = ["now ", "then "]
        .iter()
        .find_map(|lead| clause.strip_prefix(lead))
        .unwrap_or(clause)
        .trim_start();
    let word = clause
        .split(|c: char| !c.is_ascii_alphabetic())
        .next()
        .unwrap_or_default();
    let rest = &clause[word.len()..];
    word.len() >= 5
        && word.ends_with("ing")
        && !word.ends_with("thing")
        && !NOT_STEPS.contains(&word)
        && (rest.is_empty() || rest.starts_with([' ', ',']))
}

const ZH_STEPS: &[&str] = &["正在", "正做", "最后一轮"];

const ZH_NOT_STEPS: &[&str] = &["正在运行", "正在等待", "正在使用", "正在占用", "正在挂起"];

const ZH_SEQUENCE: &[&str] = &["现在", "然后", "接着", "随后"];

fn ends_with_zh_sequence(sentence: &str) -> bool {
    let clause = sentence.rsplit('，').next().unwrap_or(sentence).trim();
    !clause.contains('你')
        && !clause.contains("应")
        && !clause.contains("建议")
        && ZH_SEQUENCE.iter().any(|step| clause.starts_with(step))
}

fn opens_with_zh_step(sentence: &str) -> bool {
    sentence.split('，').any(|clause| {
        let clause = clause.trim_start();
        !ZH_NOT_STEPS.iter().any(|state| clause.starts_with(state))
            && ZH_STEPS.iter().any(|step| clause.starts_with(step))
    })
}

fn last_line_ends_with(text: &str, marks: &[char]) -> bool {
    text.lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .is_some_and(|line| line.trim_end().ends_with(marks))
}

pub(super) fn interrupted_note(
    messages: &[Value],
    todos: &[Todo],
    failed_on: Option<&str>,
) -> String {
    let (cut, after) = match failed_on {
        None => ("The user interrupted your previous turn", String::new()),
        Some(error) => {
            let error = error.split_whitespace().collect::<Vec<_>>().join(" ");
            let error = neutralize_reminder_tags(truncate(&error, 200)).into_owned();
            (
                "Your previous turn stopped on an error",
                format!("; the user didn't interrupt it (the error: {error})"),
            )
        }
    };
    let mut note = format!("{cut}{after}.");
    let prompts = crate::session::user_prompts(messages);
    let Some(request) = prompts.last() else {
        return note;
    };
    let request = request.split_whitespace().collect::<Vec<_>>().join(" ");
    let request = neutralize_reminder_tags(truncate(&request, 300)).into_owned();
    note = format!("{cut} while it worked on “{request}”{after}.");
    let open: Vec<&str> = todos
        .iter()
        .filter(|t| t.status != "completed")
        .map(|t| t.content.as_str())
        .collect();
    if !open.is_empty() {
        let list = neutralize_reminder_tags(truncate(&open.join("; "), 400)).into_owned();
        note.push_str(&format!(
            " Its task list still has {} open: {list}.",
            open.len()
        ));
    }
    note.push_str(" That work isn't finished. Do what the message below asks first; unless it drops or replaces the interrupted request, carry on with what is left of it afterwards, keeping its open items on your task list until they are done.");
    note
}

impl Agent {
    pub(super) fn hold_reply(&self, held: &mut String, reply: &str) {
        let reply = reply.trim();
        if self.controls.interactive || reply.is_empty() {
            return;
        }
        if !held.is_empty() {
            held.push_str("\n\n");
        }
        held.push_str(reply);
    }

    pub(super) fn drop_cut_thought(&mut self, reply: &Reply) -> Result<()> {
        self.pending_prompt = None;
        self.session.record(&json!({
            "type": "warn",
            "message": format!(
                "A reply hit the output token limit while still thinking ({} characters of reasoning, no text or tool call), so it was not kept in the conversation.",
                reply.reasoning.chars().count()
            ),
        }))?;
        (self.sink)(Event::Discard {
            reason: "it hit the output token limit while the model was still thinking".into(),
        });
        Ok(())
    }

    pub(super) fn goal_check_note(&self) -> Option<String> {
        if self.depth > 0
            || !self.controls.interactive
            || self.controls.plan.get()
            || self.background_working()
        {
            return None;
        }
        let goal = self.controls.goal.borrow().clone()?;
        Some(crate::goal::check_note(&goal))
    }
}
