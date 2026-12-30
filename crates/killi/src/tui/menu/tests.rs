use super::fuzzy::fuzzy_match;
use super::*;

fn entry(name: &str, aliases: &[&str], description: &str) -> Entry {
    Entry {
        name: name.into(),
        aliases: aliases.iter().map(|a| a.to_string()).collect(),
        description: description.into(),
    }
}

fn values(s: &Suggestions) -> Vec<&str> {
    s.items.iter().map(|i| i.value.as_str()).collect()
}

fn entries() -> Vec<Entry> {
    vec![
        entry("model", &[], "Switch model"),
        entry("effort", &["thinking"], "Switch thinking effort"),
        entry("new", &["clear"], "Start a fresh session"),
        entry("exit", &["quit"], "Quit killi"),
        entry("code-review", &[], "Review the diff for bugs"),
        entry("pdf", &[], "Read and write PDF files"),
        entry("make-pdf-report", &[], "Reports"),
    ]
}

#[test]
fn a_slash_alone_lists_everything_in_order() {
    let s = suggest("/", &entries(), |_| Vec::new()).unwrap();
    assert_eq!(
        values(&s),
        [
            "model",
            "effort",
            "new",
            "exit",
            "code-review",
            "pdf",
            "make-pdf-report"
        ]
    );
    assert_eq!(s.fill, Fill::Command);
}

#[test]
fn fuzzy_matches_anywhere_in_the_name_and_ranks_tight_matches_first() {
    let s = suggest("/rev", &entries(), |_| Vec::new()).unwrap();
    assert_eq!(values(&s)[0], "code-review");
    let s = suggest("/pd", &entries(), |_| Vec::new()).unwrap();
    assert_eq!(values(&s)[..2], ["pdf", "make-pdf-report"]);
    let s = suggest("/cr", &entries(), |_| Vec::new()).unwrap();
    assert_eq!(values(&s)[0], "code-review");
}

#[test]
fn a_query_with_its_halves_swapped_still_matches() {
    let skills = vec![
        entry("pr-resolve", &[], ""),
        entry("review-resolve", &[], ""),
        entry("resolvere", &[], ""),
    ];
    let s = suggest("/resolvere", &skills, |_| Vec::new());
    assert!(s.is_none(), "a complete name gets no menu");
    let s = suggest("/resolvere", &skills[..2], |_| Vec::new()).unwrap();
    assert_eq!(values(&s), ["review-resolve"]);
    let s = suggest("/zq", &skills, |_| Vec::new());
    assert!(s.is_none());
}

#[test]
fn an_alias_shows_under_its_own_name() {
    let s = suggest("/clea", &entries(), |_| Vec::new()).unwrap();
    assert_eq!(values(&s), ["clear"]);
    let s = suggest("/think", &entries(), |_| Vec::new()).unwrap();
    assert_eq!(values(&s)[0], "thinking");
}

#[test]
fn descriptions_match_after_names() {
    let s = suggest("/bugs", &entries(), |_| Vec::new()).unwrap();
    assert_eq!(values(&s), ["code-review"]);
    assert!(suggest("/zzz", &entries(), |_| Vec::new()).is_none());
}

#[test]
fn a_name_typed_in_full_gets_no_menu_so_enter_sends() {
    let none = |_: &str| Vec::new();
    assert!(
        suggest("/pdf", &entries(), none).is_none(),
        "a skill typed in full sends"
    );
    assert!(
        suggest("/exit", &entries(), none).is_none(),
        "a command typed in full sends"
    );
    assert!(
        suggest("/clear", &entries(), none).is_none(),
        "an alias typed in full sends"
    );
    assert!(suggest("use /pdf now", &entries(), none).is_none());
    assert!(
        suggest("/pd", &entries(), none).is_some(),
        "a prefix still completes"
    );
    assert!(
        suggest("/pdf ", &entries(), none).is_none(),
        "a skill has no argument choices"
    );
}

#[test]
fn arguments_complete_after_the_command() {
    let efforts = |name: &str| match name {
        "effort" => ["off", "low", "medium", "high"]
            .iter()
            .map(|e| Item {
                value: e.to_string(),
                description: String::new(),
            })
            .collect(),
        _ => Vec::new(),
    };
    let s = suggest("/effort h", &entries(), efforts).unwrap();
    assert_eq!(values(&s), ["high"]);
    assert_eq!((s.start, s.fill), (8, Fill::Argument));
    assert_eq!(
        values(&suggest("/effort ", &entries(), efforts).unwrap()).len(),
        4
    );
    assert!(suggest("/effort high", &entries(), efforts).is_none());
    assert!(suggest("/model x", &entries(), efforts).is_none());
    assert!(suggest("/effort high now", &entries(), efforts).is_none());
}

#[test]
fn subcommands_are_discoverable_and_fuzzy_complete_without_blocking_arguments() {
    let entries = ["swarm", "goal", "later"].map(|name| entry(name, &[], ""));
    let none = |_: &str| Vec::new();
    assert_eq!(
        values(&suggest("/swarm ", &entries, none).unwrap()),
        ["on", "off", "resume"]
    );
    assert_eq!(
        values(&suggest("/swarm res", &entries, none).unwrap()),
        ["resume"]
    );
    assert!(suggest("/swarm resume", &entries, none).is_none());
    assert!(suggest("/swarm resume writing", &entries, none).is_none());
    assert_eq!(
        values(&suggest("/goal ", &entries, none).unwrap()),
        [
            "edit", "deadline", "off", "pause", "resume", "done", "clear"
        ]
    );
    assert_eq!(
        values(&suggest("/later ", &entries, none).unwrap()),
        ["done"]
    );
    assert!(suggest("/later done 3", &entries, none).is_none());
    assert!(suggest("/goal write documentation", &entries, none).is_none());
    assert!(suggest("/swarm ", &[], none).is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn skydive_input_choices_do_not_keep_enter_from_sending() {
    let entries = [entry("skydive", &[], "")];
    let none = |_: &str| Vec::new();
    let choices = suggest("/skydive ", &entries, none).unwrap();
    assert_eq!(
        values(&choices),
        [
            "text",
            "audio",
            "default text",
            "default audio",
            "en-US",
            "zh-CN"
        ]
    );
    for arg in values(&choices).into_iter().chain(["audio zh-CN"]) {
        let before = format!("/skydive {arg}");
        assert!(suggest(&before, &entries, none).is_none(), "{before}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn skydive_default_completes_only_the_input_after_the_space() {
    let entries = [entry("skydive", &[], "")];
    let none = |_: &str| Vec::new();
    let prefix = "/skydive default ";
    let choices = suggest(prefix, &entries, none).unwrap();
    assert_eq!(values(&choices), ["text", "audio"]);
    assert_eq!(
        (choices.start, choices.fill),
        (prefix.len(), Fill::Argument)
    );
    let audio = suggest("/skydive default a", &entries, none).unwrap();
    assert_eq!(values(&audio), ["audio"]);
    assert!(suggest(prefix, &[], none).is_none());
    assert!(suggest("/skydive default audio ", &entries, none).is_none());
}

#[test]
fn a_later_slash_offers_commands_where_it_stands() {
    let none = |_: &str| Vec::new();
    let s = suggest("use /pdf and /rev", &entries(), none).unwrap();
    assert_eq!(values(&s), ["code-review"]);
    assert_eq!((s.start, s.fill), (13, Fill::Command));
    assert_eq!(suggest("/pdf then /", &entries(), none).unwrap().start, 10);
    assert_eq!(suggest("héllo /pd", &entries(), none).unwrap().start, 7);
    assert!(suggest("see src/pdf", &entries(), none).is_none());
    assert!(suggest("hello /zzz", &entries(), none).is_none());
    assert!(suggest("hello ", &entries(), none).is_none());
}

#[test]
fn an_at_word_offers_the_files_that_match_it() {
    let paths: Vec<String> = ["README.md", "src/main.rs", "src/tui/", "src/tui/mod.rs"]
        .iter()
        .map(|p| p.to_string())
        .collect();
    let s = files("see @", &paths).unwrap();
    assert_eq!((values(&s).len(), s.start, s.fill), (4, 4, Fill::File));
    assert_eq!(
        values(&files("@tuimod", &paths).unwrap()),
        ["src/tui/mod.rs"]
    );
    assert_eq!(values(&files("@tui/", &paths).unwrap())[0], "src/tui/");
    assert!(
        files("@src/main.rs", &paths).is_none(),
        "the path typed in full needs no menu"
    );
    assert!(files("@zzz", &paths).is_none());
    assert!(
        files("mail me@", &paths).is_none(),
        "an @ inside a word is not a mention"
    );
    assert!(files("hello", &paths).is_none());
}

#[test]
fn nbsp_and_ideographic_space_after_a_command() {
    let efforts = |name: &str| match name {
        "effort" => ["off", "high"]
            .iter()
            .map(|e| Item {
                value: e.to_string(),
                description: String::new(),
            })
            .collect(),
        _ => Vec::new(),
    };
    for space in ['\u{a0}', '\u{3000}'] {
        let before = format!("/effort{space}hig");
        let s = suggest(&before, &entries(), efforts).unwrap();
        assert_eq!(values(&s), ["high"]);
        assert_eq!(
            (s.start, s.fill),
            (before.len() - "hig".len(), Fill::Argument)
        );
    }
}

#[test]
fn pi_tui_scores() {
    assert!(fuzzy_match("abc", "xaxbxc").is_some());
    assert!(fuzzy_match("abd", "abc").is_none());
    assert!(fuzzy_match("model", "model").unwrap() < fuzzy_match("model", "models").unwrap());
    assert!(fuzzy_match("v26", "mimo-v2.6-pro").is_some());
    assert!(fuzzy_match("2v", "v2").is_some());
}
