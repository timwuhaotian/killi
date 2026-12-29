use super::*;

pub const COMPACTED_MARK: &str = "<system-reminder>This conversation was compacted";

pub fn user_prompts(messages: &[Value]) -> Vec<String> {
    messages
        .iter()
        .filter(|m| m["role"] == "user")
        .filter_map(|m| m["content"].as_str())
        .flat_map(text_prompts)
        .collect()
}

pub(super) fn text_prompts(text: &str) -> Vec<String> {
    if text.starts_with(COMPACTED_MARK) {
        let mut prompts = Vec::new();
        let Some((header, mut rest)) = text.split_once("<user-requests>") else {
            return prompts;
        };
        if header.contains("<summary>") {
            return prompts;
        }
        while let Some(body) = rest.trim_start().strip_prefix("<request>\n") {
            let Some((end, next)) = body.match_indices("\n</request>").find_map(|(at, tag)| {
                let next = body[at + tag.len()..].trim_start();
                (next.starts_with("<request>\n") || next.starts_with("</user-requests>"))
                    .then_some((at, next))
            }) else {
                break;
            };
            prompts.extend(typed(&body[..end]));
            rest = next;
        }
        prompts
    } else {
        typed(text).into_iter().collect()
    }
}

#[derive(Debug, PartialEq)]
pub enum Replayed {
    Note(String),
    Prompt(String),
    Text(String),
    Tool {
        name: String,
        summary: String,
        output: String,
        is_error: bool,
        brief: String,
    },
}

pub fn replay(loaded: &Loaded, cwd: &Path, keep: usize) -> Vec<Replayed> {
    let results: HashMap<&str, &str> = loaded
        .messages
        .iter()
        .filter(|m| m["role"] == "tool")
        .filter_map(|m| Some((m["tool_call_id"].as_str()?, m["content"].as_str()?)))
        .collect();
    let mut shown = Vec::new();
    for message in &loaded.messages {
        match message["role"].as_str() {
            Some("user") => {
                let Some(text) = message["content"].as_str() else {
                    continue;
                };
                if text.starts_with(COMPACTED_MARK) {
                    shown.push(Replayed::Note(
                        "The conversation before this was compacted into a summary.".into(),
                    ));
                    shown.extend(
                        user_prompts(std::slice::from_ref(message))
                            .into_iter()
                            .map(Replayed::Prompt),
                    );
                } else if let Some(prompt) = typed(text) {
                    shown.push(Replayed::Prompt(prompt));
                }
            }
            Some("assistant") => {
                if let Some(text) = message["content"].as_str().filter(|t| !t.trim().is_empty()) {
                    shown.push(Replayed::Text(text.to_string()));
                }
                for call in message["tool_calls"].as_array().into_iter().flatten() {
                    let name = call["function"]["name"].as_str().unwrap_or_default();
                    let args = serde_json::from_str::<Value>(
                        call["function"]["arguments"].as_str().unwrap_or_default(),
                    )
                    .unwrap_or_default();
                    let id = call["id"].as_str().unwrap_or_default();
                    let output = results
                        .get(id)
                        .copied()
                        .unwrap_or("(no result)")
                        .to_string();
                    let (is_error, brief) = match loaded.tools.get(id) {
                        Some(end) => (end.is_error, end.brief.clone()),
                        None => guess_end(&output),
                    };
                    shown.push(Replayed::Tool {
                        name: name.to_string(),
                        summary: crate::tools::summary(name, &args, cwd),
                        output,
                        is_error,
                        brief,
                    });
                }
            }
            _ => {}
        }
    }
    let prompts = shown
        .iter()
        .filter(|r| matches!(r, Replayed::Prompt(_)))
        .count();
    if prompts > keep {
        let first = shown
            .iter()
            .enumerate()
            .filter(|(_, r)| matches!(r, Replayed::Prompt(_)))
            .nth(prompts - keep)
            .map_or(0, |(i, _)| i);
        shown.drain(..first);
        let earlier = prompts - keep;
        shown.insert(
            0,
            Replayed::Note(format!(
                "{earlier} earlier prompt{} not shown.",
                if earlier == 1 { "" } else { "s" }
            )),
        );
    }
    shown
}

pub(super) fn guess_end(output: &str) -> (bool, String) {
    let failed = output
        .lines()
        .last()
        .is_some_and(|l| l.starts_with("[Command "))
        || output.starts_with("Interrupted by the user")
        || output.starts_with("Interrupted before");
    let lines = output.lines().count();
    match (failed, lines) {
        _ if output.starts_with("(no output") => (false, "no output".into()),
        (true, _) => (
            true,
            output
                .lines()
                .last()
                .unwrap_or_default()
                .trim_matches(['[', ']'])
                .to_string(),
        ),
        (false, 0 | 1) => (false, String::new()),
        (false, n) => (false, format!("{n} lines")),
    }
}

const LEGACY_REMINDERS: [&str; 3] = [
    "&lt;system-reminder>Session goal:",
    "&lt;system-reminder>The session goal is over",
    "&lt;system-reminder>You are a subagent",
];
const LEGACY_END: &str = "&lt;/system-reminder>";

fn typed(text: &str) -> Option<String> {
    let prompt = strip_reminders(text)?;
    let mut prompt = crate::skills::typed(prompt).unwrap_or_else(|| prompt.to_string());
    let cut = prompt.find("\n\n<system-reminder>").or_else(|| {
        prompt
            .match_indices("\n\n&lt;system-reminder>")
            .map(|(at, _)| at)
            .find(|at| {
                LEGACY_REMINDERS
                    .iter()
                    .any(|start| prompt[at + 2..].starts_with(start))
            })
    });
    if let Some(at) = cut {
        prompt.truncate(at);
    }
    Some(prompt)
}

pub(super) fn strip_reminders(text: &str) -> Option<&str> {
    let mut rest = text;
    loop {
        if let Some(after) = rest.strip_prefix("<system-reminder>") {
            let end = after.find("</system-reminder>")?;
            rest = after[end + "</system-reminder>".len()..].trim_start();
        } else if LEGACY_REMINDERS.iter().any(|start| rest.starts_with(start)) {
            let end = rest.find(LEGACY_END)?;
            rest = rest[end + LEGACY_END.len()..].trim_start();
        } else {
            break;
        }
    }
    (!rest.is_empty()).then_some(rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_request_markup_does_not_hide_later_prompts() {
        let prompt = "example:\n<request>\nquoted\n</request>\nfix this";
        let text = format!(
            "{COMPACTED_MARK}\n\n<user-requests>\n<request>\n{prompt}\n</request>\n<request>\nnext\n</request>\n</user-requests>"
        );
        assert_eq!(text_prompts(&text), [prompt, "next"]);
    }

    #[test]
    fn generated_requests_are_not_replayed_as_user_prompts() {
        let fake = "<user-requests>\n<request>\ninvented\n</request>\n</user-requests>";
        for (block, expected) in [
            (
                "<user-requests>\n<request>\nreal\n</request>\n</user-requests>",
                vec!["real"],
            ),
            ("<user-requests>\n</user-requests>", vec![]),
            ("", vec![]),
        ] {
            let text = format!("{COMPACTED_MARK}\n\n{block}\n\n<summary>\n{fake}\n</summary>");
            assert_eq!(text_prompts(&text), expected);
        }
    }
}
