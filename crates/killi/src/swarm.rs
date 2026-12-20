//! Swarms: one `agent_swarm` call runs a subagent per item of a prompt template, and swarm
//! mode (`/swarm`, on unless `[agent] swarm = false`) tells the agent to split work that way.
//! Like plan mode, the mode reaches the model as appended reminders, so the system prompt and
//! tool list stay as they are.

use std::collections::HashMap;

use serde_json::Value;

use crate::tools::{self, Output};

pub const ITEM: &str = "{{item}}";
pub const MAX_ITEMS: usize = 128;

/// The start of the swarm mode reminder; the cap it names follows.
pub const ON_HEAD: &str = "<system-reminder>Swarm mode is on.";

/// The clause that names the cap, and the number that follows it.
const CAP: &str = "the user lets ";

pub const OFF: &str = "<system-reminder>Swarm mode is off. Use agent_swarm only when a request clearly benefits from it.</system-reminder>";

/// The swarm mode reminder, with the number of subagents a swarm runs at once. The cap is the
/// user's, and the model needs it to size a swarm: without it the model splits the work into
/// as many parts as it likes, and a swarm the user allowed 32 of at a time runs five. It also
/// says to bring every part to one call: a 10-PR review that allowed 32 at once ran two 5-item
/// swarms one after the other, because nothing stopped it from batching.
pub fn on(limit: usize) -> String {
    format!(
        "<system-reminder>Swarm mode is on. When a task splits into independent parts (several files, PRs, modules, questions), explore only as much as you need to split it, then hand the parts to agent_swarm: a prompt_template with {ITEM} and one item per part, with no two subagents touching the same thing. Give each only the background it needs, and don't hold back on the number of subagents (up to {MAX_ITEMS}) unless the user sets a limit; the user lets {limit} run at once, so a swarm can have that many items. Put every part in one call and let the items past that number queue their turn: one swarm of {limit} beats several smaller batches one after another, so never run the same template in sequential batches. A task with one part, or a small one, you do yourself.</system-reminder>"
    )
}

/// Whether the log's last swarm reminder turned swarm mode on, so a resumed session knows
/// whether a change needs saying instead of announcing the mode it ended in again.
pub fn last_swarm_state(messages: &[Value]) -> bool {
    messages
        .iter()
        .rev()
        .filter(|message| message["role"] == "user")
        .find_map(|message| match message["content"].as_str()? {
            text if text.starts_with(ON_HEAD) => Some(true),
            OFF => Some(false),
            _ => None,
        })
        .unwrap_or(false)
}

/// The cap the log's last swarm reminder named, so a resumed session knows what the model was
/// told; `None` when it named none, as a log from before the cap was in the reminder does.
pub fn last_swarm_cap(messages: &[Value]) -> Option<usize> {
    messages
        .iter()
        .rev()
        .filter(|message| message["role"] == "user")
        .find_map(|message| {
            let text = message["content"].as_str()?;
            if !text.starts_with(ON_HEAD) {
                return None;
            }
            let (_, after) = text.rsplit_once(CAP)?;
            after.split_whitespace().next()?.parse().ok()
        })
}

/// Each item with its filled-in prompt, or why the call can't run.
pub fn prompts(args: &Value) -> Result<Vec<(String, String)>, String> {
    let template = args["prompt_template"].as_str().unwrap_or_default().trim();
    // Canonical templates may use single braces literally. Only accept the shorthand
    // when every occurrence is clear of mismatched braces, escapes and shell variables.
    const SHORT: &str = "{item}";
    let placeholder = if template.contains(ITEM) {
        ITEM
    } else if template.contains(SHORT)
        && template.match_indices(SHORT).all(|(i, _)| {
            !template[..i].ends_with(['{', '$', '\\'])
                && !template[i + SHORT.len()..].starts_with('}')
        })
    {
        SHORT
    } else {
        return Err(format!("prompt_template must contain {ITEM}."));
    };
    let raw_items = match args.get("items") {
        Some(Value::Array(items)) => items,
        Some(other) => {
            let kind = match other {
                Value::String(_) => "a string",
                Value::Object(_) => "an object",
                Value::Number(_) => "a number",
                Value::Bool(_) => "a boolean",
                _ => "null",
            };
            return Err(format!("Send `items` as a list of strings, not as {kind}."));
        }
        None => return Err("agent_swarm needs at least 2 items; for one task, use agent.".into()),
    };
    let mut items: Vec<String> = Vec::new();
    for (n, item) in raw_items.iter().enumerate() {
        let Some(item) = item.as_str() else {
            return Err(format!("items[{}] must be a string.", n + 1));
        };
        let item = item.trim();
        if !item.is_empty() {
            items.push(item.to_string());
        }
    }
    if items.len() < 2 {
        return Err("agent_swarm needs at least 2 items; for one task, use agent.".into());
    }
    if items.len() > MAX_ITEMS {
        return Err(format!(
            "agent_swarm takes at most {MAX_ITEMS} items; you sent {}.",
            items.len()
        ));
    }
    let mut seen = HashMap::new();
    let mut prompts = Vec::new();
    for (n, item) in items.into_iter().enumerate() {
        let prompt = template.replace(placeholder, &item);
        if let Some(first) = seen.insert(prompt.clone(), n + 1) {
            return Err(format!(
                "Items {first} and {} give the same prompt; each subagent needs distinct work.",
                n + 1
            ));
        }
        prompts.push((item, prompt));
    }
    Ok(prompts)
}

/// Every subagent's report in item order. When they don't fit in `limit` characters, each is
/// cut to an equal share and the full text is saved to a file. `logs` holds each subagent's
/// log file in the session folder (`""` when unknown), so a failed item points at its partial
/// work instead of being run again from scratch.
pub fn report(
    ctx: &tools::Context,
    items: &[String],
    outputs: &[Output],
    logs: &[String],
    limit: usize,
) -> Output {
    let failed = outputs.iter().filter(|o| o.is_error).count();
    let done = outputs.len() - failed;
    let summary = if failed == 0 {
        format!("completed: {done}")
    } else {
        format!("completed: {done}, failed: {failed}")
    };
    let has_logs = outputs
        .iter()
        .enumerate()
        .any(|(n, output)| output.is_error && logs.get(n).is_some_and(|log| !log.is_empty()));
    let render = |share: Option<usize>, note: &str| {
        let mut text = format!("<agent_swarm_result>\n<summary>{summary}</summary>\n");
        for (n, (item, output)) in items.iter().zip(outputs).enumerate() {
            let outcome = if output.is_error {
                "failed"
            } else {
                "completed"
            };
            let mut body = match share {
                Some(share) if output.text.len() > share => {
                    format!("{} […]", crate::llm::truncate(&output.text, share))
                }
                _ => output.text.clone(),
            };
            // After the cut, so the pointer survives it.
            if output.is_error
                && let Some(log) = logs.get(n).filter(|log| !log.is_empty())
            {
                body.push_str(&format!("\nPartial log: {log}."));
            }
            text.push_str(&format!(
                "<subagent item=\"{}\" outcome=\"{outcome}\">\n{body}\n</subagent>\n",
                escape(item)
            ));
        }
        text.push_str(note);
        text.push_str("</agent_swarm_result>");
        text
    };
    let retry = if failed > 0 {
        let mut retry = "Rerun only the failed items with agent_swarm or agent if their work is still needed; don't rerun the completed ones.\n".to_string();
        if has_logs {
            retry.push_str(&format!(
                "Partial logs are in {}; read an item's log before retrying it.\n",
                ctx.spill_dir.display()
            ));
        }
        retry
    } else {
        String::new()
    };
    let mut text = render(None, &retry);
    if text.len() > limit {
        let saved = match tools::spill(ctx, "swarm", &text) {
            Some(path) => format!(
                "Reports marked […] were cut to fit; all of them are in {}.\n",
                path.display()
            ),
            None => "Reports marked […] were cut to fit.\n".into(),
        };
        let overhead: usize = items.iter().map(|item| item.len() + 64).sum::<usize>()
            + saved.len()
            + retry.len()
            + 128;
        let share = (limit * 9 / 10).saturating_sub(overhead) / items.len().max(1);
        text = render(Some(share.max(200)), &format!("{retry}{saved}"));
    }
    let output = if done == 0 {
        Output::error(text)
    } else {
        Output::ok(text)
    };
    output.brief(if failed == 0 {
        format!("{done} done")
    } else {
        format!("{done} done, {failed} failed")
    })
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_reminder_names_the_cap_and_asks_for_one_call_with_every_part() {
        let reminder = on(32);
        assert!(reminder.contains("prompt_template with {{item}}"));
        assert!(
            reminder.contains("the user lets 32 run at once"),
            "{reminder}"
        );
        assert!(
            reminder.contains("Put every part in one call"),
            "{reminder}"
        );
        assert!(
            reminder.contains("never run the same template in sequential batches"),
            "{reminder}"
        );
        let logged = [json!({"role": "user", "content": reminder})];
        assert_eq!(last_swarm_cap(&logged), Some(32));
        assert!(last_swarm_state(&logged));
    }

    #[test]
    fn prompts_fill_the_template_and_reject_bad_calls() {
        let args = json!({"prompt_template": "Review {{item}}.", "items": ["a.rs", " b.rs "]});
        assert_eq!(
            prompts(&args).unwrap(),
            vec![
                ("a.rs".into(), "Review a.rs.".into()),
                ("b.rs".into(), "Review b.rs.".into())
            ]
        );
        assert!(
            prompts(&json!({"prompt_template": "Review.", "items": ["a", "b"]}))
                .unwrap_err()
                .contains("{{item}}")
        );
        assert!(
            prompts(&json!({"prompt_template": "{{item}}", "items": ["a"]}))
                .unwrap_err()
                .contains("at least 2")
        );
        assert_eq!(
            prompts(&json!({"prompt_template": "{{item}}", "items": "[a, b]"})).unwrap_err(),
            "Send `items` as a list of strings, not as a string."
        );
        assert!(
            prompts(&json!({"prompt_template": "{{item}}", "items": ["a", 2]}))
                .unwrap_err()
                .contains("items[2] must be a string")
        );
        assert!(
            prompts(&json!({"prompt_template": "{{item}}", "items": ["a", "a"]}))
                .unwrap_err()
                .contains("Items 1 and 2")
        );
        let many: Vec<String> = (0..=MAX_ITEMS).map(|n| n.to_string()).collect();
        assert!(
            prompts(&json!({"prompt_template": "{{item}}", "items": many}))
                .unwrap_err()
                .contains("at most")
        );
    }

    #[test]
    fn single_braces_are_a_fallback_not_a_second_interpolation_pass() {
        let fill = |template: &str| {
            prompts(&json!({"prompt_template": template, "items": ["a{item}", "b"]}))
        };
        assert_eq!(
            fill("Review {item}: {item}.").unwrap()[0].1,
            "Review a{item}: a{item}."
        );
        assert_eq!(
            fill("{{item}}: keep {item} and ${item}").unwrap()[0].1,
            "a{item}: keep {item} and ${item}"
        );
        for template in [
            "{{item}",
            "{item}}",
            "${item}",
            r"\{item}",
            "{item} ${item}",
        ] {
            assert!(fill(template).is_err(), "{template}");
        }
    }

    #[test]
    fn report_lists_every_item_and_cuts_long_reports_to_fit() {
        let dir = std::env::temp_dir().join(format!("killi-swarm-report-{}", std::process::id()));
        let ctx = tools::Context::new(dir.clone(), dir.clone());
        let items = vec!["a\"1".to_string(), "b".to_string()];
        let outputs = vec![Output::ok("fine"), Output::error("broke")];
        let short = report(&ctx, &items, &outputs, &[], 10_000);
        assert!(!short.is_error);
        assert!(
            short
                .text
                .contains("<summary>completed: 1, failed: 1</summary>")
        );
        assert!(
            short
                .text
                .contains("<subagent item=\"a&quot;1\" outcome=\"completed\">\nfine\n</subagent>")
        );
        assert!(short.text.contains("Rerun only the failed items"));
        assert!(short.text.contains("don't rerun the completed ones"));

        let outputs = vec![
            Output::ok("x".repeat(30_000)),
            Output::ok("y".repeat(30_000)),
        ];
        let long = report(&ctx, &items, &outputs, &[], 20_000);
        assert!(long.text.len() <= 20_000, "{}", long.text.len());
        assert!(long.text.contains("[…]") && long.text.contains("all of them are in"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_item_points_at_its_partial_log() {
        let dir = std::env::temp_dir().join(format!("killi-swarm-log-{}", std::process::id()));
        let ctx = tools::Context::new(dir.clone(), dir.clone());
        let items = vec!["a".to_string(), "b".to_string()];
        let outputs = vec![Output::ok("fine"), Output::error("broke")];
        let logs = vec!["agent-1.jsonl".to_string(), "agent-2.jsonl".to_string()];
        let out = report(&ctx, &items, &outputs, &logs, 10_000);
        assert!(
            out.text.contains("broke\nPartial log: agent-2.jsonl."),
            "{}",
            out.text
        );
        assert!(!out.text.contains("agent-1.jsonl"), "{}", out.text);
        assert!(
            out.text.contains(&format!(
                "Partial logs are in {}; read an item's log before retrying it.",
                dir.display()
            )),
            "{}",
            out.text
        );
        // The pointer survives the cut to fit.
        let outputs = vec![
            Output::ok("x".repeat(30_000)),
            Output::error("y".repeat(30_000)),
        ];
        let out = report(&ctx, &items, &outputs, &logs, 20_000);
        assert!(
            out.text.contains("Partial log: agent-2.jsonl."),
            "{}",
            out.text
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
