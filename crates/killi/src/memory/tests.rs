use super::*;
use crate::test_temp::TempDir;

#[test]
fn facts_are_saved_once_listed_in_order_and_forgotten_by_number() {
    let dir = TempDir::new("killi-memory");
    let file = dir.join("memory.md");
    assert!(list_in(&file).is_empty());
    assert_eq!(
        add_in(&file, "  Uses pnpm,  not npm ").unwrap(),
        Saved::Added(1)
    );
    assert_eq!(
        add_in(&file, "Prefers terse replies").unwrap(),
        Saved::Added(2)
    );
    assert_eq!(
        add_in(&file, "uses pnpm, not npm").unwrap(),
        Saved::Already(1)
    );
    assert_eq!(
        list_in(&file),
        ["Uses pnpm, not npm", "Prefers terse replies"]
    );
    assert_eq!(
        forget_in(&file, 1).unwrap(),
        ("Uses pnpm, not npm".to_string(), 1)
    );
    assert_eq!(forget_in(&file, 1).unwrap().1, 0);
    assert!(
        forget_in(&file, 2)
            .unwrap_err()
            .to_string()
            .contains("no memory 2")
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "");
}

#[test]
fn an_edit_finds_its_entry_by_text_and_leaves_the_others_in_place() {
    let dir = TempDir::new("killi-memory-edit");
    let file = dir.join("memory.md");
    add_in(&file, "Uses pnpm").unwrap();
    add_in(&file, "Prefers terse replies").unwrap();
    add_in(&file, "Runs cargo fmt before commits").unwrap();
    assert_eq!(
        edit_in(&file, "prefers  Terse replies", "Prefers short answers").unwrap(),
        Edited::Replaced {
            at: 2,
            old: "Prefers terse replies".to_string(),
            new: "Prefers short answers".to_string(),
        }
    );
    assert_eq!(
        edit_in(&file, "Uses pnpm", "").unwrap(),
        Edited::Removed {
            at: 1,
            old: "Uses pnpm".to_string()
        }
    );
    assert_eq!(
        list_in(&file),
        ["Prefers short answers", "Runs cargo fmt before commits"]
    );
    let missing = edit_in(&file, "Uses npm", "").unwrap_err().to_string();
    assert!(missing.contains("no memory matches"), "{missing}");
    assert!(missing.contains("1. Prefers short answers"), "{missing}");
    assert!(
        edit_in(&file, "", "anything")
            .unwrap_err()
            .to_string()
            .contains("`old` needs")
    );
}

#[test]
fn the_limits_keep_the_memory_small_enough_to_send_every_time() {
    let dir = TempDir::new("killi-memory-limits");
    let file = dir.join("memory.md");
    let long = "x".repeat(MAX_CHARS + 1);
    assert!(
        add_in(&file, &long)
            .unwrap_err()
            .to_string()
            .contains("over the")
    );
    let full: String = (0..MAX_ITEMS).map(|n| format!("- fact {n}\n")).collect();
    fs::write(&file, full).unwrap();
    assert!(
        add_in(&file, "one more")
            .unwrap_err()
            .to_string()
            .contains("full")
    );
    let near: String = (0..16)
        .map(|n| format!("- {}\n", "y".repeat(MAX_CHARS - 5 + n)))
        .collect();
    fs::write(&file, near).unwrap();
    assert!(
        add_in(&file, &"z".repeat(MAX_CHARS))
            .unwrap_err()
            .to_string()
            .contains("bytes")
    );
}

#[test]
fn a_hand_edited_file_past_the_limits_sends_only_what_fits() {
    let dir = TempDir::new("killi-memory-load");
    let file = dir.join("memory.md");
    let many: String = (0..MAX_ITEMS + 5)
        .map(|n| format!("- fact {n}\n"))
        .collect();
    fs::write(&file, many).unwrap();
    let loaded = for_prompt_in(&file);
    assert_eq!(loaded.total, MAX_ITEMS + 5);
    assert_eq!(loaded.items.len(), MAX_ITEMS);
    assert_eq!(loaded.items[0], "fact 0");
    let big: String = (0..MAX_ITEMS)
        .map(|_| format!("- {}\n", "w".repeat(MAX_CHARS)))
        .collect();
    fs::write(&file, big).unwrap();
    let loaded = for_prompt_in(&file);
    // Each entry takes 243 bytes, so 16 fit under 4096 and the 17th would pass it.
    assert_eq!(loaded.items.len(), 16);
    assert_eq!(loaded.total, MAX_ITEMS);
    let bytes: usize = loaded.items.iter().map(|item| entry_bytes(item)).sum();
    assert!(bytes <= MAX_BYTES, "{bytes}");
}

#[test]
fn the_tool_lists_adds_edits_and_removes_entries() {
    let dir = TempDir::new("killi-memory-tool");
    let file = dir.join("memory.md");
    let saved = run_in(
        &file,
        &serde_json::json!({"add": "Runs cargo fmt before commits"}),
    );
    let again = run_in(
        &file,
        &serde_json::json!({"add": "runs cargo fmt before commits"}),
    );
    let listed = run_in(&file, &serde_json::json!({}));
    let replaced = run_in(
        &file,
        &serde_json::json!({"old": "Runs cargo fmt before commits", "new": "Runs cargo fmt --all"}),
    );
    let removed = run_in(
        &file,
        &serde_json::json!({"old": "Runs cargo fmt --all", "new": ""}),
    );
    let missing = run_in(&file, &serde_json::json!({"old": "Runs npm"}));
    let both = run_in(
        &file,
        &serde_json::json!({"add": "Something", "old": "Runs cargo fmt --all"}),
    );
    let empty = run_in(&file, &serde_json::json!({}));
    assert!(!saved.is_error, "{}", saved.text);
    assert!(saved.text.contains("memory 1 of 1"), "{}", saved.text);
    assert!(saved.text.contains("1. Runs cargo fmt"), "{}", saved.text);
    assert!(
        again.text.contains("Already saved as memory 1"),
        "{}",
        again.text
    );
    assert!(listed.text.contains("Memory holds 1"), "{}", listed.text);
    assert!(
        replaced.text.contains("Replaced memory 1"),
        "{}",
        replaced.text
    );
    assert!(
        replaced.text.contains("Runs cargo fmt --all"),
        "{}",
        replaced.text
    );
    assert!(
        removed.text.contains("Removed memory 1"),
        "{}",
        removed.text
    );
    assert!(
        removed.text.contains("0 saved") || removed.text.contains("holds 0"),
        "{}",
        removed.text
    );
    assert!(
        missing.is_error && missing.text.contains("no memory matches"),
        "{}",
        missing.text
    );
    assert!(
        both.is_error && both.text.contains("not both"),
        "{}",
        both.text
    );
    assert!(empty.text.contains("empty"), "{}", empty.text);
}

#[test]
fn learned_notes_are_marked_capped_and_give_way_before_the_users_own() {
    let dir = TempDir::new("killi-memory-learned");
    let file = dir.join("memory.md");
    add_in(&file, "Uses pnpm").unwrap();
    assert_eq!(
        learn_in(&file, "uses PNPM").unwrap(),
        (Saved::Already(1), Vec::new()),
        "a learned note doesn't repeat the user's own"
    );
    for n in 0..MAX_LEARNED {
        assert_eq!(
            learn_in(&file, &format!("(learned) Prefers style {n}")).unwrap(),
            (Saved::Added(n + 2), Vec::new())
        );
    }
    assert_eq!(
        list_in(&file)[1],
        "(learned) Prefers style 0",
        "one mark, not two"
    );
    assert_eq!(
        learn_in(&file, "Prefers style new").unwrap(),
        (
            Saved::Added(MAX_LEARNED + 1),
            vec!["Prefers style 0".to_string()]
        )
    );
    let items = list_in(&file);
    assert_eq!(items[0], "Uses pnpm", "the user's own entry stays");
    assert_eq!(items.iter().filter(|i| is_learned(i)).count(), MAX_LEARNED);
    // Copying the displayed note into /remember makes it theirs, in place.
    assert_eq!(
        add_in(&file, "(learned) prefers style 1").unwrap(),
        Saved::Added(2)
    );
    assert_eq!(list_in(&file)[1], "prefers style 1");
    // The reserved mark on an ordinary add is text syntax, not ownership.
    add_in(&file, "(learned) (learned) User-owned preference").unwrap();
    assert_eq!(list_in(&file).last().unwrap(), "User-owned preference");
    // Rewording a learned note keeps it learned, found with or without its mark.
    edit_in(&file, "Prefers style 2", "Prefers style two").unwrap();
    assert!(list_in(&file).contains(&"(learned) Prefers style two".to_string()));
    assert!(edit_in(&file, "(learned) Prefers style two", "").is_ok());
    // The user's own entry can't be turned into one that gives way.
    edit_in(&file, "Uses pnpm", "(learned) Uses pnpm, never npm").unwrap();
    assert_eq!(list_in(&file)[0], "Uses pnpm, never npm");
}

#[test]
fn legacy_learned_text_stays_user_owned() {
    let dir = TempDir::new("killi-memory-learned-legacy");
    let file = dir.join("memory.md");
    fs::write(
        &file,
        "- (learned) (learned) Keep this user fact\n- Uses pnpm\n",
    )
    .unwrap();
    assert_eq!(list_in(&file), ["Keep this user fact", "Uses pnpm"]);
    for n in 0..MAX_LEARNED {
        learn_in(&file, &format!("Learned {n}")).unwrap();
    }
    learn_in(&file, "One too many").unwrap();
    let items = list_in(&file);
    assert_eq!(items[0], "Keep this user fact");
    assert_eq!(items[1], "Uses pnpm");
    assert!(fs::read_to_string(&file).unwrap().starts_with(FORMAT));
}

#[test]
fn a_memory_full_of_the_users_own_refuses_a_learned_note() {
    let dir = TempDir::new("killi-memory-learned-full");
    let file = dir.join("memory.md");
    for n in 0..MAX_ITEMS {
        add_in(&file, &format!("Fact {n}")).unwrap();
    }
    assert!(
        learn_in(&file, "Prefers tabs")
            .unwrap_err()
            .to_string()
            .contains("memory is full")
    );
    let tool = run_in(
        &file,
        &serde_json::json!({"add": "Prefers tabs", "learned": true}),
    );
    assert!(tool.is_error, "{}", tool.text);
    let dir = TempDir::new("killi-memory-learned-tool");
    let file = dir.join("memory.md");
    let saved = run_in(
        &file,
        &serde_json::json!({"add": "Replies in Chinese", "learned": true}),
    );
    assert!(
        saved.text.starts_with("Learned, as memory 1"),
        "{}",
        saved.text
    );
    assert_eq!(list_in(&file), ["(learned) Replies in Chinese"]);
    assert!(learns(&serde_json::json!({"add": "x", "learned": true})));
    assert!(!learns(&serde_json::json!({"add": "x"})));
}
