use super::*;
use serde_json::json;

fn forward_slashes(text: &str) -> String {
    text.replace('\\', "/")
}

fn tree() -> crate::test_temp::TempDir {
    let dir = crate::test_temp::TempDir::new("killi-search");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    std::fs::write(dir.join("src/a.rs"), "fn alpha() {}\nfn beta() {}\n").unwrap();
    std::fs::write(dir.join("notes.txt"), "alpha notes\n").unwrap();
    std::fs::write(dir.join(".git/config"), "alpha\n").unwrap();
    dir
}

#[test]
fn grep_finds_matches_with_line_numbers_and_skips_dot_git() {
    let dir = tree();
    let out = grep_blocking(&dir, &dir, &json!({"pattern": "alpha"}));
    assert_eq!(
        forward_slashes(&out.text),
        "notes.txt:1: alpha notes\nsrc/a.rs:1: fn alpha() {}"
    );
    let out = grep_blocking(
        &dir,
        &dir,
        &json!({"pattern": "ALPHA", "ignore_case": true, "glob": "*.rs"}),
    );
    assert_eq!(forward_slashes(&out.text), "src/a.rs:1: fn alpha() {}");
}

#[test]
fn grep_pages_by_matching_file_not_occurrence() {
    let dir = tree();
    std::fs::write(dir.join("a.txt"), "alpha\nalpha\n").unwrap();
    for multiline in [false, true] {
        for (mode, first, second, last) in [
            ("files", "a.txt", "notes.txt", "src/a.rs"),
            ("count", "a.txt:2", "notes.txt:1", "src/a.rs:1"),
        ] {
            let page = |offset| {
                let args = json!({"pattern": "alpha", "output": mode, "multiline": multiline, "limit": 1, "offset": offset});
                forward_slashes(&grep_blocking(&dir, &dir, &args).text)
            };
            assert!(page(0).starts_with(&format!("{first}\n[")));
            assert!(page(0).contains("offset=1"));
            assert!(page(1).starts_with(&format!("{second}\n[")));
            assert!(page(1).contains("offset=2"));
            assert_eq!(page(2), last);
            assert_eq!(page(3), "No matches found.");
        }
    }
}

#[test]
fn grep_context_pages_do_not_replay_matches_or_shared_lines() {
    let dir = tree();
    std::fs::write(
        dir.join("x"),
        "before\nhit a\nhit b\nshared\nhit c\nafter\n",
    )
    .unwrap();
    for multiline in [false, true] {
        let page = |offset| {
            let args = json!({"pattern": "hit", "multiline": multiline, "context": 2, "limit": 1, "offset": offset});
            grep_blocking(&dir, &dir, &args).text
        };
        let first = page(0);
        assert!(first.starts_with("x-1- before\n:2: hit a\n["), "{first}");
        assert!(first.contains("offset=1"));
        let second = page(1);
        assert!(second.starts_with("x:3: hit b\n-4- shared\n["), "{second}");
        assert!(second.contains("offset=2"));
        assert_eq!(page(2), "x:5: hit c\n-6- after");
        assert_eq!(page(3), "No matches found.");
    }
}

#[test]
fn grep_multiline_offsets_count_ranges_across_files() {
    let dir = tree();
    std::fs::write(dir.join("a"), "start\nend\nstart\nend\n").unwrap();
    std::fs::write(dir.join("b"), "before\nstart\nend\n").unwrap();
    let page = |offset| {
        let args = json!({"pattern": r"start\nend", "multiline": true, "context": 1, "limit": 1, "offset": offset});
        grep_blocking(&dir, &dir, &args).text
    };
    let second = page(1);
    assert!(second.starts_with("a:3: start\n:4: end\n["), "{second}");
    assert!(second.contains("offset=2"));
    assert_eq!(page(2), "b-1- before\n:2: start\n:3: end");
    assert_eq!(page(10), "No matches found.");
}

#[test]
fn grep_byte_pages_resume_after_only_the_matches_emitted() {
    let dir = tree();
    let contents: String = (1..=220)
        .map(|n| format!("hit {n} {}\n", "x".repeat(600)))
        .collect();
    std::fs::write(dir.join("x"), contents).unwrap();
    for multiline in [false, true] {
        let mut offset = 0;
        while offset < 220 {
            let args = json!({"pattern": "hit", "multiline": multiline, "context": 2, "limit": 500, "offset": offset});
            let out = grep_blocking(&dir, &dir, &args);
            let rows: Vec<_> = out
                .text
                .lines()
                .take_while(|s| !s.starts_with('['))
                .collect();
            assert!(rows.len() > 1 && out.text.len() <= MAX_BYTES + 100);
            assert_eq!(out.brief, format!("{} matches", rows.len()));
            assert!(rows[0].starts_with("x:"));
            for line in rows {
                offset += 1;
                assert!(line.contains(&format!(":{offset}: hit {offset} ")));
            }
            if offset < 220 {
                assert!(out.text.contains("50KB limit reached"));
                assert!(out.text.contains(&format!("offset={offset} ")));
            } else {
                assert!(!out.text.contains("offset="));
            }
        }
        assert_eq!(offset, 220);
    }
}

#[test]
fn grep_byte_pages_count_only_complete_file_rows() {
    let dir = tree();
    let suffix = "x".repeat(190);
    for n in 0..280 {
        std::fs::write(dir.join(format!("{n:03}{suffix}")), "hit\nhit\n").unwrap();
    }
    for mode in ["files", "count"] {
        let page = |offset| {
            let args = json!({"pattern": "hit", "output": mode, "limit": 500, "offset": offset});
            grep_blocking(&dir, &dir, &args).text
        };
        let first = page(0);
        let (rows, note) = first.split_once("[50KB limit reached").unwrap();
        assert!(rows.len() <= MAX_BYTES);
        let shown = rows.lines().count();
        assert!(note.contains(&format!("offset={shown} ")));
        let rest = page(shown);
        assert!(rest.starts_with(&format!("{shown:03}{suffix}")));
        assert_eq!(shown + rest.lines().count(), 280);
    }
}

#[test]
fn grep_oversized_multiline_match_still_advances() {
    let dir = tree();
    let contents = format!("start\n{}end\nstart end\n", "x\n".repeat(10000));
    std::fs::write(dir.join("x"), contents).unwrap();
    let mut args = json!({"pattern": "start.*?end", "multiline": true});
    let first = grep_blocking(&dir, &dir, &args);
    assert_eq!(first.brief, "1 match");
    assert!(first.text.contains("truncated"));
    assert!(first.text.contains("offset=1"));
    args["offset"] = json!(1);
    assert_eq!(grep_blocking(&dir, &dir, &args).text, "x:10003: start end");
}

#[test]
fn grep_shows_context_and_other_output_modes() {
    let dir = tree();
    std::fs::write(
        dir.join("long.txt"),
        "a\nb\nneedle\nc\nd\ne\nf\ng\nneedle\nh\n",
    )
    .unwrap();
    let out = grep_blocking(
        &dir,
        &dir,
        &json!({"pattern": "needle", "context": 1, "glob": "long.txt"}),
    );
    assert_eq!(
        out.text,
        "long.txt-2- b\n:3: needle\n-4- c\n--\nlong.txt-8- g\n:9: needle\n-10- h"
    );
    let out = grep_blocking(&dir, &dir, &json!({"pattern": "alpha", "output": "files"}));
    assert_eq!(forward_slashes(&out.text), "notes.txt\nsrc/a.rs");
    let out = grep_blocking(&dir, &dir, &json!({"pattern": "needle", "output": "count"}));
    assert_eq!(out.text, "long.txt:2");
}

#[test]
fn a_file_names_itself_once_per_block_of_matches() {
    let dir = tree();
    std::fs::write(dir.join("blocks.txt"), "needle\na\nb\nc\nd\nneedle\ne\nf\n").unwrap();

    let out = grep_blocking(
        &dir,
        &dir,
        &json!({"pattern": "needle", "context": 4, "glob": "blocks.txt"}),
    );
    assert_eq!(
        out.text,
        "blocks.txt:1: needle\n-2- a\n-3- b\n-4- c\n-5- d\n:6: needle\n-7- e\n-8- f"
    );

    let out = grep_blocking(
        &dir,
        &dir,
        &json!({"pattern": "needle", "glob": "blocks.txt"}),
    );
    assert_eq!(out.text, "blocks.txt:1: needle\nblocks.txt:6: needle");
    let out = grep_blocking(
        &dir,
        &dir,
        &json!({"pattern": "needle", "multiline": true, "glob": "blocks.txt"}),
    );
    assert_eq!(out.text, "blocks.txt:1: needle\nblocks.txt:6: needle");
}

#[test]
fn streaming_grep_keeps_every_match_and_overlapping_context() {
    let dir = tree();
    let contents = b"before\nneedle one\nneedle two\nafter\nafter two\n";
    let mut reader = std::io::Cursor::new(contents.as_slice());
    let regex = Regex::new("needle").unwrap();
    let mut page = grep::Page::new(0, 10);
    stream_content(&mut reader, &regex, 0, "x.txt", &mut page).unwrap();
    assert_eq!(page.shown, 2);
    assert_eq!(page.out, "x.txt:2: needle one\nx.txt:3: needle two\n");

    let mut reader = std::io::Cursor::new(contents.as_slice());
    let mut page = grep::Page::new(0, 10);
    stream_content(&mut reader, &regex, 2, "x.txt", &mut page).unwrap();
    assert_eq!(
        page.out,
        "x.txt-1- before\n:2: needle one\n:3: needle two\n-4- after\n-5- after two\n"
    );
    let _ = dir;
}

#[test]
fn grep_matches_across_lines() {
    let dir = tree();
    let out = grep_blocking(
        &dir,
        &dir,
        &json!({"pattern": r"alpha\(\) \{\}\nfn beta", "multiline": true}),
    );
    assert_eq!(
        forward_slashes(&out.text),
        "src/a.rs:1: fn alpha() {}\n:2: fn beta() {}"
    );
    let out = grep_blocking(
        &dir,
        &dir,
        &json!({"pattern": "$", "multiline": true, "glob": "*.txt"}),
    );
    assert!(!out.is_error, "{}", out.text);
}

#[test]
fn grep_reports_traversal_errors_instead_of_no_matches() {
    let dir = tree();
    let missing = dir.join("missing");
    let out = grep_blocking(&dir, &missing, &json!({"pattern": "alpha"}));
    assert!(out.is_error, "{}", out.text);
    assert!(out.text.contains("No matches found."));
    assert!(
        out.text.contains("Search incomplete: 1 error"),
        "{}",
        out.text
    );
    assert!(out.text.contains("missing"), "{}", out.text);
    let out = glob_blocking(&dir, &missing, &json!({"pattern": "**/*.rs"}));
    assert!(out.is_error, "{}", out.text);
    assert!(
        out.text.contains("Search incomplete: 1 error"),
        "{}",
        out.text
    );
}

#[cfg(unix)]
#[test]
fn grep_marks_partial_results_when_a_file_cannot_be_read() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tree();
    let denied = dir.join("denied.txt");
    std::fs::write(&denied, "alpha\n").unwrap();
    std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o0)).unwrap();
    let out = grep_blocking(&dir, &dir, &json!({"pattern": "alpha"}));
    std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(!out.is_error, "{}", out.text);
    assert!(out.text.contains("notes.txt:1: alpha notes"));
    assert!(
        out.text.contains("Search incomplete: 1 error"),
        "{}",
        out.text
    );
    assert!(out.text.contains("denied.txt"), "{}", out.text);
}

#[test]
fn streaming_grep_preserves_lossy_utf8_and_binary_detection() {
    let dir = tree();
    std::fs::write(dir.join("lossy.txt"), b"alpha \xff\n").unwrap();
    std::fs::write(dir.join("binary.txt"), b"alpha\0hidden\n").unwrap();
    let out = grep_blocking(&dir, &dir, &json!({"pattern": "alpha", "glob": "*.txt"}));
    assert!(out.text.contains("lossy.txt:1: alpha �"), "{}", out.text);
    assert!(!out.text.contains("binary.txt"));
}

#[test]
fn grep_names_files_it_skipped_for_size() {
    let dir = tree();
    use std::io::Write;
    let big = dir.join("big.log");
    let mut file = File::create(&big).unwrap();
    file.write_all(b"needle\n").unwrap();
    file.set_len(MAX_FILE_SIZE + 1).unwrap();
    let out = grep_blocking(&dir, &dir, &json!({"pattern": "needle"}));
    assert!(out.is_error, "{}", out.text);
    assert!(out.text.contains("No matches found."), "{}", out.text);
    assert!(
        out.text
            .contains("Skipped 1 file over 10 MB: big.log — search them with bash (`rg`/`grep`)."),
        "{}",
        out.text
    );
    let out = grep_blocking(&dir, &dir, &json!({"pattern": "alpha"}));
    assert!(!out.is_error, "{}", out.text);
    assert!(
        out.text.contains("notes.txt:1: alpha notes"),
        "{}",
        out.text
    );
    assert!(
        out.text.ends_with(
            "[Skipped 1 file over 10 MB: big.log — search them with bash (`rg`/`grep`).]"
        ),
        "{}",
        out.text
    );
}

#[test]
fn glob_matches_relative_paths() {
    let dir = tree();
    assert_eq!(
        forward_slashes(&glob_blocking(&dir, &dir, &json!({"pattern": "**/*.rs"})).text),
        "src/a.rs"
    );
    assert!(
        glob_blocking(&dir, &dir, &json!({"pattern": "*.rs"}))
            .text
            .starts_with("No files match")
    );
}

#[test]
fn glob_stops_at_the_byte_limit_with_the_byte_wording() {
    let dir = crate::test_temp::TempDir::new("killi-glob-bytes");
    let segment = "f".repeat(200);
    for n in 0..1000 {
        let sub = dir.join(format!("d{n:04}/e{n:04}"));
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join(format!("{segment}.txt")), "x").unwrap();
    }
    let out = glob_blocking(&dir, &dir, &json!({"pattern": "**/*.txt"}));
    assert!(
        out.text.len() <= crate::tools::MAX_BYTES + 160,
        "{}",
        out.text.len()
    );
    let note = &out.text[out.text.len().saturating_sub(160)..];
    assert!(
        note.contains("[50KB limit reached; showing ") && note.contains(" of 1000 matches."),
        "{note}"
    );
    assert!(
        !out.text.contains("results limit reached"),
        "all 1000 files were found; only the output outgrew its budget: {note}"
    );
    assert_eq!(out.brief, "1000 files");
}

#[test]
fn glob_keeps_the_results_cap_wording_for_max_files() {
    let dir = crate::test_temp::TempDir::new("killi-glob-cap");
    for n in 0..1100 {
        std::fs::write(dir.join(format!("f{n:04}.txt")), "").unwrap();
    }
    let out = glob_blocking(&dir, &dir, &json!({"pattern": "*.txt"}));
    assert!(
        out.text
            .contains("[1000 results limit reached; narrow the pattern or path.]"),
        "{}",
        &out.text[out.text.len().saturating_sub(160)..]
    );
    assert!(
        !out.text.contains("50KB limit reached"),
        "the first 1000 results fit in 50KB"
    );
    assert_eq!(out.brief, "1000+ files");
}

#[test]
fn a_block_of_joined_matches_past_the_budget_still_prints_what_fits() {
    let contents: String = (0..300)
        .map(|_| format!("needle {}\n", "x".repeat(600)))
        .collect();
    let mut reader = std::io::Cursor::new(contents.as_bytes());
    let regex = Regex::new("needle").unwrap();
    let mut page = grep::Page::new(0, 1000);
    let result = stream_content(&mut reader, &regex, 1, "x.txt", &mut page).unwrap();
    let out = page.out;
    assert!(matches!(result.stop, Some(Stop::Bytes)));
    assert!(
        out.starts_with("x.txt:1: needle"),
        "{}",
        &out[..40.min(out.len())]
    );
    assert!(out.len() > crate::tools::MAX_BYTES / 2 && out.len() <= crate::tools::MAX_BYTES);
    assert!(out.ends_with('\n'));
}
