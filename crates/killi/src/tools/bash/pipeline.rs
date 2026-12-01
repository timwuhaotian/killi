//! Which program each stage of a command's last pipeline runs, so a stage whose exit 1 only
//! reports what it found (`grep` matching nothing, `diff` finding a difference) doesn't fail
//! the command it ends in.

/// Programs whose exit 1 is an answer, not a failure: grep's "no line matched" and diff's
/// "the files differ". 2 and above still mean trouble for each of them.
const ANSWERS_WITH_ONE: &[&str] = &[
    "grep", "egrep", "fgrep", "zgrep", "rg", "ag", "ack", "diff", "cmp",
];

/// Whether `program`, as `last_pipeline` named it, exiting with `code` only reported a result.
pub(super) fn answered(program: &str, code: i32) -> bool {
    code == 1 && ANSWERS_WITH_ONE.contains(&program)
}

/// The program each stage of the last pipeline written in `command` runs, by its file name
/// (`/usr/bin/grep` is `grep`). Quotes, escapes, `$(…)` and `(…)` are kept within one stage,
/// and `;`, `&`, `&&`, `||` and newlines end a pipeline. This reads text, not what bash ran:
/// a pipeline in a loop or after a heredoc can come out wrong, so the caller only trusts it
/// when it has as many stages as `PIPESTATUS`.
pub(super) fn last_pipeline(command: &str) -> Vec<String> {
    let mut pipelines: Vec<Vec<String>> = vec![vec![String::new()]];
    let mut chars = command.chars().peekable();
    let (mut single, mut double, mut depth) = (false, false, 0usize);
    let mut prev = ' ';
    while let Some(c) = chars.next() {
        let stage = pipelines
            .last_mut()
            .and_then(|p| p.last_mut())
            .expect("a stage");
        if single {
            single = c != '\'';
        } else if c == '\\' {
            stage.push(c);
            if let Some(next) = chars.next() {
                stage.push(next);
            }
            prev = 'a';
            continue;
        } else if double {
            double = c != '"';
        } else if c == '#' && prev.is_whitespace() && depth == 0 {
            while chars.next_if(|&c| c != '\n').is_some() {}
            continue;
        } else {
            match c {
                '\'' => single = true,
                '"' => double = true,
                '(' => depth += 1,
                ')' => depth = depth.saturating_sub(1),
                _ if depth > 0 => {}
                '|' if chars.next_if_eq(&'|').is_some() => {
                    pipelines.push(vec![String::new()]);
                    prev = ' ';
                    continue;
                }
                '|' => {
                    chars.next_if_eq(&'&');
                    if let Some(p) = pipelines.last_mut() {
                        p.push(String::new());
                    }
                    prev = ' ';
                    continue;
                }
                // `2>&1`, `>&2` and `&>` are redirections, not the end of a pipeline.
                '&' if matches!(prev, '>' | '<') || chars.peek() == Some(&'>') => {}
                ';' | '&' | '\n' => {
                    chars.next_if_eq(&'&');
                    pipelines.push(vec![String::new()]);
                    prev = ' ';
                    continue;
                }
                _ => {}
            }
        }
        stage.push(c);
        prev = c;
    }
    pipelines
        .into_iter()
        .rev()
        .find(|p| p.iter().any(|stage| !stage.trim().is_empty()))
        .unwrap_or_default()
        .iter()
        .map(|stage| program(stage))
        .collect()
}

/// The file name of the program `stage` runs, past `VAR=value` assignments and the `command`,
/// `env`, `exec`, `time` and `!` that only run what follows.
fn program(stage: &str) -> String {
    stage
        .split_whitespace()
        .find(|word| {
            !word.contains('=') && !matches!(*word, "command" | "env" | "exec" | "time" | "!")
        })
        .map(|word| word.rsplit('/').next().unwrap_or(word))
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_each_stage_of_the_last_pipeline() {
        for (command, stages) in [
            ("grep x f | head", vec!["grep", "head"]),
            (
                "cd d && /usr/bin/grep -n 'a|b' f | head -3",
                vec!["grep", "head"],
            ),
            (
                "npm test 2>&1 | grep -E \"✖|fail\" | tail",
                vec!["npm", "grep", "tail"],
            ),
            ("a | b; echo done\n", vec!["echo"]),
            ("x | y\ngrep q f |& head # a | b c", vec!["grep", "head"]),
            (
                "echo \"$(ls | wc -l)\" | LC_ALL=C sort",
                vec!["echo", "sort"],
            ),
            ("(false | true) | cat", vec!["(false", "cat"]),
            ("a | b || c", vec!["c"]),
            ("cmd &> log | tee x", vec!["cmd", "tee"]),
            ("echo a\\|b | rg a", vec!["echo", "rg"]),
        ] {
            assert_eq!(last_pipeline(command), stages, "{command}");
        }
    }

    #[test]
    fn only_a_search_or_compare_answers_with_one() {
        assert!(answered("grep", 1));
        assert!(answered("diff", 1));
        assert!(!answered("grep", 2));
        assert!(!answered("npm", 1));
    }
}
