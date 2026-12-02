use super::*;
use serde_json::json;

fn run(text: &str, args: Value) -> Result<String, String> {
    apply(text, &parse_edits(&args)?, "f").map(|applied| applied.text)
}

#[test]
fn the_diff_shows_only_changed_lines_with_context_and_numbers() {
    let old = "a\nb\nc\nd\ne\nf\ng\n";
    let new = "a\nb\nc\nD\ne\nf\ng\nh\n";
    let (diff, added, removed) = line_diff(old, new, 10, 10);
    assert_eq!((added, removed), (2, 1));
    assert_eq!(
        diff,
        "⋮\n 11\tb\n 12\tc\n-13\td\n+13\tD\n 14\te\n 15\tf\n 16\tg\n+17\th\n"
    );
}

#[test]
fn exact_multi_edit_against_the_original() {
    let out = run(
        "a b c",
        json!({"edits": [
            {"old_string": "a", "new_string": "b"},
            {"old_string": "b", "new_string": "x"}
        ]}),
    );
    assert_eq!(out.unwrap(), "b x c");
}

#[test]
fn ambiguous_and_missing_matches_are_errors() {
    assert!(
        run("x x", json!({"old_string": "x", "new_string": "y"}))
            .unwrap_err()
            .contains("Found 2 matches")
    );
    assert_eq!(
        run(
            "x x",
            json!({"old_string": "x", "new_string": "y", "replace_all": true})
        )
        .unwrap(),
        "y y"
    );
    assert!(
        run("abc", json!({"old_string": "zzz", "new_string": "y"}))
            .unwrap_err()
            .contains("Could not find")
    );
}

#[test]
fn an_ambiguous_match_names_the_lines_it_was_found_on() {
    let err = |text: &str| run(text, json!({"old_string": "x", "new_string": "y"})).unwrap_err();
    assert_eq!(
        err("a\nx\nb\nx\nx\n"),
        "Found 3 matches for old_string in f at lines 2, 4 and 5. Include more surrounding lines to make it unique, or set replace_all."
    );
    assert!(
        err("x x\n").contains("in f, all on line 1."),
        "{}",
        err("x x")
    );
    let many = "x\n".repeat(11);
    assert!(
        err(&many).contains("at lines 1, 2, 3, 4, 5, 6, 7, 8 and 3 more."),
        "{}",
        err(&many)
    );
    // A match found only after normalizing (a trailing space) is located in the original.
    let loose = run(
        "a\nx  \nb\nx\n",
        json!({"edits": [{"old_string": "x \n", "new_string": "y"}, {"old_string": "a", "new_string": "c"}]}),
    )
    .unwrap_err();
    assert!(
        loose.contains("edits[0].old_string in f at lines 2 and 4."),
        "{loose}"
    );
}

#[test]
fn a_missing_match_points_at_the_closest_line() {
    let text = "fn main() {\n    let credits_balance = 0;\n}\n";
    let err = run(
        text,
        json!({"old_string": "\tlet credits_balanc = 0;", "new_string": "x"}),
    )
    .unwrap_err();
    assert!(err.contains("closest line is line 2"), "{err}");
    let far = run(
        text,
        json!({"old_string": "something unrelated entirely", "new_string": "x"}),
    )
    .unwrap_err();
    assert!(!far.contains("closest line"), "{far}");
}

#[test]
fn a_missing_match_names_the_line_that_contains_it() {
    // The first line of the old string was taken from the middle of one long line: no
    // line is close in edit distance, but one contains it.
    let text = "fn main() {\n    render(<div className=\"h-full bg-primary transition-all\">\n}\n";
    let err = run(
        text,
        json!({
            "old_string": "h-full bg-primary transition-all\">\n    render()",
            "new_string": "h-full bg-muted transition-all\">\n",
        }),
    )
    .unwrap_err();
    assert!(err.contains("starts at line 2"), "{err}");
}

#[test]
fn a_missing_block_points_at_the_later_difference_in_the_best_window() {
    let text = "fn a() {\n    let x = 0;\n    let y = 2;\n}\nfn a() {\n    let x = 1;\n    let y = 3;\n}\n";
    let err = run(
        text,
        json!({"old_string": "fn a() {\n    let x = 1;\n    let y = 4;\n}", "new_string": "x"}),
    )
    .unwrap_err();
    assert!(err.contains("closest block starts at line 5; first differing line is line 7: the file has \"    let y = 3;\"."), "{err}");
}

#[test]
fn a_missing_block_can_point_at_end_of_file() {
    let err = run(
        "first\nsecond\n",
        json!({"old_string": "first\nsecond\nthird", "new_string": "x"}),
    )
    .unwrap_err();
    assert!(
        err.contains("first differing line is line 3: the file ends there."),
        "{err}"
    );
}

#[test]
fn each_change_in_the_diff_carries_its_own_line_number() {
    let edits = [Edit {
        old: "foo".into(),
        new: "bar".into(),
        all: true,
    }];
    let applied = apply("a\nfoo\nb\nfoo\n", &edits, "f").unwrap();
    assert_eq!(applied.text, "a\nbar\nb\nbar\n");
    assert_eq!(applied.diff, "-2\tfoo\n+2\tbar\n⋮\n-4\tfoo\n+4\tbar\n");
}

#[test]
fn replace_all_over_many_matches_is_one_pass_and_its_diff_is_short() {
    let text = "let foo = 1;\n".repeat(100_000);
    let edits = [Edit {
        old: "foo".into(),
        new: "bar".into(),
        all: true,
    }];
    let started = std::time::Instant::now();
    let applied = apply(&text, &edits, "f").unwrap();
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "took {:?}",
        started.elapsed()
    );
    assert_eq!(applied.text, text.replace("foo", "bar"));
    assert_eq!(
        (applied.count, applied.added, applied.removed),
        (100_000, 100_000, 100_000)
    );
    assert!(applied.diff.ends_with("⋮\n99900 more changes not shown\n"));
    assert!(applied.diff.len() < 20_000, "{} bytes", applied.diff.len());
}

#[test]
fn overlapping_edits_are_rejected() {
    let err = run(
        "abcdef",
        json!({"edits": [
            {"old_string": "abcd", "new_string": "1"},
            {"old_string": "cdef", "new_string": "2"}
        ]}),
    );
    assert!(err.unwrap_err().contains("overlap"));
}

#[test]
fn overlap_error_names_the_line() {
    let err = run(
        "one\ntwo\nthree\n",
        json!({"edits": [
            {"old_string": "two\nthree", "new_string": "1"},
            {"old_string": "three", "new_string": "2"}
        ]}),
    );
    assert!(err.unwrap_err().contains("at line 3"));
}

#[test]
fn a_malformed_edits_string_says_to_send_a_list() {
    let err = run("abc", json!({"edits": "[{\"old_string\">abc"}));
    let err = err.unwrap_err();
    assert!(err.contains("not valid JSON"), "{err}");
    assert!(
        err.contains("list of {old_string, new_string} objects"),
        "{err}"
    );
}

#[test]
fn fuzzy_match_ignores_trailing_space_and_smart_quotes() {
    let text = "let s = \u{201C}hi\u{201D};   \nnext\n";
    let out = run(
        text,
        json!({"old_string": "let s = \"hi\";\nnext", "new_string": "let s = \"yo\";\nnext"}),
    );
    assert_eq!(out.unwrap(), "let s = \"yo\";\nnext\n");
}

#[test]
fn edits_sent_as_a_json_string_are_accepted() {
    let out = run(
        "one",
        json!({"edits": "[{\"old_string\":\"one\",\"new_string\":\"two\"}]"}),
    );
    assert_eq!(out.unwrap(), "two");
}

#[test]
fn a_latin1_file_is_left_untouched() {
    let dir = crate::test_temp::TempDir::new("killi-edit");
    let file = dir.join("latin1.txt");
    fs::write(&file, b"caf\xe9 au lait\n").unwrap();
    let ctx = Context::new(dir.path().to_path_buf(), dir.join("spill"));
    let out = edit(
        &ctx,
        &json!({"path": "latin1.txt", "old_string": "caf", "new_string": "tea"}),
    );
    assert!(out.is_error, "{}", out.text);
    assert_eq!(
        out.text,
        "latin1.txt isn't valid UTF-8 (first bad byte at offset 3); edit would rewrite bytes it can't show. Use bash (e.g. iconv) or write."
    );
    assert_eq!(fs::read(&file).unwrap(), b"caf\xe9 au lait\n");
}

#[test]
fn a_miss_on_a_huge_file_returns_fast() {
    let started = std::time::Instant::now();
    let rows = "csv,row of values\n".repeat(200_000);
    let err = run(
        &rows,
        json!({"old_string": "row of values = nothing more;", "new_string": "x"}),
    )
    .unwrap_err();
    assert!(!err.contains("closest line"), "{err}");
    let mut text = rows;
    text.push_str("let balance = 7;\n");
    let err = run(
        &text,
        json!({"old_string": "let balancx = 7;", "new_string": "x"}),
    )
    .unwrap_err();
    assert!(
        err.contains("closest line is line 200001"),
        "a line with the same shape is still found: {err}"
    );
    // Generous, so the bound holds under a busy test run; a full Levenshtein scan over
    // 200k lines takes far longer than this in a debug build.
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "took {:?}",
        started.elapsed()
    );
}

#[test]
fn only_regular_files_of_readable_size_are_edited() {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let dir = crate::test_temp::TempDir::new("killi-edit-files");
    let ctx = Context::new(dir.path().to_path_buf(), dir.join("spill"));
    let big = dir.join("big.txt");
    fs::File::create(&big)
        .unwrap()
        .set_len(MAX_READ + 1)
        .unwrap();
    let out = edit(
        &ctx,
        &json!({"path": "big.txt", "old_string": "a", "new_string": "b"}),
    );
    assert!(
        out.is_error && out.text.contains("too large to edit whole"),
        "{}",
        out.text
    );
    let pipe = dir.join("pipe");
    let name = CString::new(pipe.as_os_str().as_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let out = edit(
        &ctx,
        &json!({"path": "pipe", "old_string": "a", "new_string": "b"}),
    );
    assert!(
        out.is_error && out.text.contains("not a regular file"),
        "{}",
        out.text
    );
}
