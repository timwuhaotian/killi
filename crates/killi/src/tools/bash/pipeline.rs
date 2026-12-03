//! Which program each stage of a command's last pipeline runs, so a stage whose exit 1 only
//! reports what it found (`grep` matching nothing, `diff` finding a difference) doesn't fail
//! the command it ends in.

/// Programs whose exit 1 is an answer, not a failure: grep's "no line matched", diff's "the
/// files differ", `which`'s and `pgrep`'s "nothing by that name". 2 and above still mean
/// trouble for each of them.
const ANSWERS_WITH_ONE: &[&str] = &[
    "grep", "egrep", "fgrep", "zgrep", "rg", "ag", "ack", "diff", "cmp", "which", "pgrep",
];

/// How a stage killed by SIGPIPE shows in `PIPESTATUS`; `yes | head` always ends that way.
const SIGPIPE: i32 = 128 + libc::SIGPIPE;

/// Whether `program`, as `last_stages` named it, exiting with `code` only reported a result.
pub(super) fn answered(program: &str, code: i32) -> bool {
    code == 1 && ANSWERS_WITH_ONE.contains(&program)
}

/// What `program`'s exit 1 says.
pub(super) fn answer(program: &str) -> String {
    match program {
        "diff" | "cmp" => format!("`{program}` found a difference"),
        "which" | "pgrep" => format!("`{program}` found none"),
        _ => format!("`{program}` matched nothing"),
    }
}

/// The exit code of the first stage but the last that ended badly, when the last stage
/// exited 0 and so hid it from the shell (`false | true`). `stages` is the pipeline as
/// written when it has as many stages as `codes` and so names each one's program, else
/// None, when no exit 1 can be known for an answer.
pub(super) fn hidden_failure(stages: Option<&[String]>, codes: &[i32]) -> Option<i32> {
    let (last, earlier) = codes.split_last()?;
    if *last != 0 {
        return None;
    }
    earlier.iter().enumerate().find_map(|(stage, &code)| {
        (!ended_well(stages.map(|stages| stages[stage].as_str()), code)).then_some(code)
    })
}

/// The program of the last stage when the shell's exit 1 is its answer rather than a failure:
/// the program is one `ANSWERS_WITH_ONE` names, the stage isn't negated (`! grep x f` is 1
/// after a match) and every stage before it ended well. `stages` has one entry per code.
pub(super) fn last_answer(stages: &[String], codes: &[i32]) -> Option<&'static str> {
    let (last, earlier) = codes.split_last()?;
    let stage = stages.last()?;
    let name = ANSWERS_WITH_ONE
        .iter()
        .copied()
        .find(|name| *name == program(stage))?;
    (answered(name, *last)
        && !negated(stage)
        && earlier
            .iter()
            .enumerate()
            .all(|(stage, &code)| ended_well(stages.get(stage).map(String::as_str), code)))
        .then_some(name)
}

/// Whether a stage before the last ended as it should.
fn ended_well(stage: Option<&str>, code: i32) -> bool {
    code == 0
        || code == SIGPIPE
        || stage.is_some_and(|stage| answered(&program(stage), code))
}

/// The stages of the last pipeline that runs anything, each as the text that runs it. Quotes,
/// escapes, `$(…)` and `(…)` are kept within one stage, and `;`, `&`, `&&`, `||` and newlines
/// end a pipeline. This reads text, not what bash ran: a pipeline in a loop or after a heredoc
/// can come out wrong, so the caller only trusts it when it has as many stages as `PIPESTATUS`.
pub(super) fn last_stages(command: &str) -> Vec<String> {
    pipelines(command)
        .into_iter()
        .rev()
        .find(|p| p.iter().any(|stage| !stage.trim().is_empty()))
        .unwrap_or_default()
}

/// Whether `command` is one pipeline and nothing else, so the shell's exit code is its last
/// stage's.
pub(super) fn one_pipeline(command: &str) -> bool {
    pipelines(command)
        .into_iter()
        .filter(|p| p.iter().any(|stage| !stage.trim().is_empty()))
        .count()
        == 1
}

fn pipelines(command: &str) -> Vec<Vec<String>> {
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

/// Whether a stage opens with `!`, which turns its program's status around: its 1 then means
/// the program did what was asked.
fn negated(stage: &str) -> bool {
    stage.split_whitespace().next() == Some("!")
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
            assert_eq!(
                last_stages(command)
                    .iter()
                    .map(|stage| program(stage))
                    .collect::<Vec<_>>(),
                stages,
                "{command}"
            );
        }
    }

    #[test]
    fn only_a_search_or_compare_answers_with_one() {
        assert!(answered("grep", 1));
        assert!(answered("diff", 1));
        assert!(answered("which", 1));
        assert!(!answered("grep", 2));
        assert!(!answered("npm", 1));
    }

    #[test]
    fn the_last_stage_answers_only_when_it_is_not_negated_and_nothing_failed_before_it() {
        let stages = |command: &str| last_stages(command);
        assert_eq!(
            last_answer(&stages("cargo test 2>&1 | grep -A3 panicked"), &[0, 0, 1]),
            Some("grep")
        );
        assert_eq!(last_answer(&stages("which nope"), &[1]), Some("which"));
        assert_eq!(last_answer(&stages("! which nope"), &[1]), None);
        assert_eq!(last_answer(&stages("sh -c 'exit 3' | tail -1"), &[3, 0]), None);
        assert_eq!(last_answer(&stages("false | grep x | tail"), &[1, 1, 0]), None);
        assert_eq!(last_answer(&stages("grep x | tail"), &[1, 1]), None);
        assert_eq!(last_answer(&stages("false | grep x"), &[1, 1]), None);
        assert_eq!(last_answer(&stages("grep a | grep x"), &[1, 1]), Some("grep"));
        assert_eq!(last_answer(&stages("grep x"), &[0]), None);
        assert_eq!(hidden_failure(Some(&stages("false | true")), &[1, 0]), Some(1));
        assert_eq!(hidden_failure(Some(&stages("grep x | head")), &[1, 0]), None);
        assert_eq!(hidden_failure(Some(&stages("yes | head")), &[SIGPIPE, 0]), None);
        assert_eq!(hidden_failure(Some(&stages("false | grep x")), &[1, 1]), None);
        // Stages that don't match `PIPESTATUS` name no program, so no 1 is an answer.
        assert_eq!(hidden_failure(None, &[1, 0]), Some(1));
        assert_eq!(hidden_failure(Some(&stages("exit")), &[1, 0]), Some(1));
    }

    #[test]
    fn a_command_that_is_one_pipeline_is_told_from_one_that_runs_more() {
        for (command, one) in [
            ("which nope", true),
            ("  /usr/bin/which -a nope > out 2>&1 # find it\n", true),
            ("time grep x f", true),
            ("which nope | head", true),
            ("", false),
            ("cd d && which nope", false),
            ("which nope; echo after", false),
            ("which nope || echo none", false),
            ("if which nope; then echo yes; fi", false),
        ] {
            assert_eq!(one_pipeline(command), one, "{command:?}");
        }
    }
}
