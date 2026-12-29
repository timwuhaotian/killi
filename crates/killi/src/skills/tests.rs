use super::*;

#[test]
fn discovers_parses_and_searches() {
    let root = std::env::temp_dir().join(format!("killi-skills-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join(".git")).unwrap();
    for (dir, front) in [
        (
            "ios-shots",
            "name: ios-shots\ndescription: Capture App Store screenshots on iOS simulators",
        ),
        (
            "pdf",
            "name: pdf\ndescription: >-\n  Read and fill PDF forms\n  and merge files",
        ),
    ] {
        fs::create_dir_all(root.join(".agents/skills").join(dir)).unwrap();
        fs::write(
            root.join(".agents/skills").join(dir).join("SKILL.md"),
            format!("---\n{front}\n---\nBody of {dir}."),
        )
        .unwrap();
    }
    let skills = Skills::discover(&root, &["/nonexistent".to_string()]);
    assert_eq!(skills.len(), 3);
    assert!(
        skills
            .prompt_section()
            .contains("Available: ios-shots, pdf, update-config.")
    );
    assert_eq!(
        skills.find("pdf").unwrap().description,
        "Read and fill PDF forms and merge files"
    );
    let found = skills.run(&json!({"query": "screenshots simulator"}));
    assert!(found.text.starts_with("- ios-shots:"), "{}", found.text);
    assert!(
        skills
            .run(&json!({"name": "pdf"}))
            .text
            .contains("Body of pdf.")
    );
    assert!(
        skills
            .invocation("pdf", "merge a.pdf b.pdf")
            .unwrap()
            .ends_with("merge a.pdf b.pdf")
    );
    assert_eq!(
        typed(&skills.invocation("pdf", "merge a.pdf b.pdf").unwrap()).as_deref(),
        Some("/pdf merge a.pdf b.pdf")
    );
    assert_eq!(
        typed(&skills.invocation("pdf", "").unwrap()).as_deref(),
        Some("/pdf")
    );
    assert_eq!(
        typed(&format!(
            "{}\n[… 900 characters cut]",
            &skills.invocation("pdf", "merge").unwrap()[..60]
        ))
        .as_deref(),
        Some("/pdf")
    );
    assert_eq!(typed("Use the pdf skill for this.\n\nmerge them"), None);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn discovery_reads_only_the_head_of_each_skill_file() {
    let root = std::env::temp_dir().join(format!("killi-skills-head-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join(".git")).unwrap();
    let dir = root.join(".agents/skills/big");
    fs::create_dir_all(&dir).unwrap();
    let mut bytes = b"---\nname: big\ndescription: Read from the head only\n---\n".to_vec();
    bytes.extend("body ".repeat(2000).bytes());

    bytes.extend([0xff; 64]);
    fs::write(dir.join("SKILL.md"), &bytes).unwrap();
    assert!(bytes.len() > HEAD);
    let skills = Skills::discover(&root, &["/nonexistent".to_string()]);
    let skill = skills
        .find("big")
        .expect("front matter sits inside the head");
    assert_eq!(skill.description, "Read from the head only");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn sub_commands_are_skills_that_load_parent_and_playbook() {
    let root = std::env::temp_dir().join(format!("killi-skills-sub-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join(".git")).unwrap();
    let design = root.join(".agents/skills/design");
    fs::create_dir_all(design.join("reference")).unwrap();
    fs::create_dir_all(design.join("scripts")).unwrap();
    fs::write(
        design.join("SKILL.md"),
        "---\nname: design\ndescription: Improve interfaces\n---\nParent body.\n\n\
         ## Commands\n\n\
         | Command | Category | Description | Reference |\n|---|---|---|---|\n\
         | `polish [target]` | Refine | Final quality pass | [reference/polish.md](reference/polish.md) |\n\
         | `distill [target]` | Refine | Strip to essence | [reference/distill.md](reference/distill.md) |\n\
         | `gone [target]` | Refine | Missing playbook | [reference/gone.md](reference/gone.md) |",
    )
    .unwrap();
    fs::write(
        design.join("scripts/command-metadata.json"),
        r#"{"polish": {"description": "Performs a final quality pass before shipping."}, "clarify": {"description": "Improve unclear UX copy and labels."}, "bogus": {"description": "No playbook."}}"#,
    )
    .unwrap();
    for (file, body) in [
        ("polish.md", "Polish playbook."),
        ("distill.md", "Distill playbook."),
        ("clarify.md", "Clarify playbook."),
        ("notes.md", "Undeclared reference."),
    ] {
        fs::write(design.join("reference").join(file), body).unwrap();
    }

    let distill = root.join(".agents/skills/distill");
    fs::create_dir_all(&distill).unwrap();
    fs::write(
        distill.join("SKILL.md"),
        "---\nname: distill\ndescription: Standalone\n---\nStandalone body.",
    )
    .unwrap();

    let skills = Skills::discover(&root, &["/nonexistent".to_string()]);
    let names: Vec<&str> = skills.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        ["design", "distill", "polish", "clarify", "update-config"]
    );
    assert_eq!(
        skills.find("polish").unwrap().description,
        "Performs a final quality pass before shipping."
    );
    let loaded = skills.run(&json!({"name": "polish"})).text;
    assert!(
        loaded.starts_with("<skill name=\"polish\" folder=\""),
        "{loaded}"
    );
    assert!(loaded.contains("Parent body."), "{loaded}");
    assert!(loaded.contains("Polish playbook."), "{loaded}");
    for name in ["design/polish", "design:polish", "design polish", "$polish"] {
        assert!(
            skills
                .run(&json!({"name": name}))
                .text
                .contains("Polish playbook."),
            "{name}"
        );
    }
    assert!(
        skills
            .run(&json!({"name": "distill"}))
            .text
            .contains("Standalone body.")
    );
    let found = skills.run(&json!({"query": "unclear copy labels"}));
    assert!(found.text.starts_with("- clarify:"), "{}", found.text);
    assert_eq!(
        typed(&skills.invocation("polish", "src/app").unwrap()).as_deref(),
        Some("/polish src/app")
    );
    assert!(
        skills
            .run(&json!({"name": "notes"}))
            .text
            .contains("No skill named")
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn siblings_share_parent_instructions_only_within_one_prompt() {
    let root = std::env::temp_dir().join(format!("killi-skills-shared-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join(".git")).unwrap();
    for (name, children) in [
        ("design", ["polish", "clarify"]),
        ("docs", ["revise", "proof"]),
    ] {
        let dir = root.join(".agents/skills").join(name);
        fs::create_dir_all(&dir).unwrap();
        let mut parent = format!("---\nname: {name}\n---\nShared {name} rules.\n");
        for child in children {
            parent.push_str(&format!("| `{child}` | [playbook]({child}.md) |\n"));
            fs::write(
                dir.join(format!("{child}.md")),
                format!("{child} playbook."),
            )
            .unwrap();
        }
        fs::write(dir.join("SKILL.md"), parent).unwrap();
    }
    let skills = Skills::discover(&root, &["/nonexistent".to_string()]);

    let prompt = skills
        .invocation("polish", "src/app /clarify labels")
        .unwrap();
    assert_eq!(prompt.matches("Shared design rules.").count(), 1);
    assert!(prompt.contains("polish playbook.\n</skill>\n\nsrc/app"));
    assert!(prompt.ends_with("clarify playbook.\n</skill>\n\nlabels"));
    assert_eq!(
        typed(&prompt).as_deref(),
        Some("/polish src/app\n/clarify labels")
    );

    let standalone = skills.invocation("clarify", "labels").unwrap();
    let loaded = skills.run(&json!({"name": "clarify"})).text;
    assert!(loaded.contains("Shared design rules."));
    assert!(standalone.contains(&loaded));

    let mixed = skills
        .invocation("polish", "/revise intro /clarify /proof text")
        .unwrap();
    assert_eq!(mixed.matches("Shared design rules.").count(), 1);
    assert_eq!(mixed.matches("Shared docs rules.").count(), 1);
    assert!(mixed.contains("`design` instructions"));
    assert!(mixed.contains("`docs` instructions"));
    assert!(mixed.contains("revise playbook.\n</skill>\n\nintro"));
    assert!(mixed.ends_with("proof playbook.\n</skill>\n\ntext"));
    assert_eq!(
        typed(&mixed).as_deref(),
        Some("/polish\n/revise intro\n/clarify\n/proof text")
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn one_prompt_can_invoke_several_skills() {
    let root = std::env::temp_dir().join(format!("killi-skills-more-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join(".git")).unwrap();
    for (dir, front) in [
        (
            "ios-shots",
            "name: ios-shots\ndescription: Capture screenshots",
        ),
        ("pdf", "name: pdf\ndescription: Read PDF files"),
    ] {
        fs::create_dir_all(root.join(".agents/skills").join(dir)).unwrap();
        fs::write(
            root.join(".agents/skills").join(dir).join("SKILL.md"),
            format!("---\n{front}\n---\nBody of {dir}."),
        )
        .unwrap();
    }
    let skills = Skills::discover(&root, &["/nonexistent".to_string()]);

    let prompt = skills.invocation("ios-shots", "one\n/pdf two").unwrap();
    assert!(
        prompt.starts_with("Use the ios-shots skill for this."),
        "{prompt}"
    );
    assert!(
        prompt.contains("Body of ios-shots.\n</skill>\n\none\n\nUse the pdf skill for this."),
        "{prompt}"
    );
    assert!(
        prompt.ends_with("Body of pdf.\n</skill>\n\ntwo"),
        "{prompt}"
    );
    assert_eq!(typed(&prompt).as_deref(), Some("/ios-shots one\n/pdf two"));

    let prompt = skills.invocation("ios-shots", "/pdf merge").unwrap();
    assert!(
        prompt.contains("Follow the skill.\n\nUse the pdf skill for this."),
        "{prompt}"
    );
    assert_eq!(typed(&prompt).as_deref(), Some("/ios-shots\n/pdf merge"));

    let prompt = skills.invocation("pdf", "see src/pdf and /zzz").unwrap();
    assert!(prompt.ends_with("see src/pdf and /zzz"), "{prompt}");
    assert_eq!(typed(&prompt).as_deref(), Some("/pdf see src/pdf and /zzz"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn update_config_is_built_in_and_a_folder_skill_of_that_name_wins() {
    let root = std::env::temp_dir().join(format!("killi-builtin-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join(".git")).unwrap();
    let skills = Skills::discover(&root, &["/nonexistent".to_string()]);
    assert_eq!(skills.len(), 1);
    let builtin = skills
        .run(&json!({"name": "update-config"}))
        .text
        .replace("\r\n", "\n");
    assert!(
        builtin.starts_with("<skill name=\"update-config\">\n---\nname: update-config"),
        "{}",
        builtin
    );
    assert!(builtin.contains("~/.killi/config.toml"));
    assert!(
        skills
            .invocation("update-config", "where is my config?")
            .is_some()
    );

    let dir = root.join(".agents/skills/update-config");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("SKILL.md"),
        "---\nname: update-config\ndescription: Mine\n---\nMy own.",
    )
    .unwrap();
    let skills = Skills::discover(&root, &["/nonexistent".to_string()]);
    assert_eq!(skills.len(), 1);
    assert!(
        skills
            .run(&json!({"name": "update-config"}))
            .text
            .contains("My own.")
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn update_config_names_every_config_key() {
    let words: HashSet<&str> = UPDATE_CONFIG
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .collect();
    let sources = [
        include_str!("../config.rs"),
        include_str!("../hooks.rs"),
        include_str!("../mcp.rs"),
    ];
    let keys: Vec<String> = sources
        .iter()
        .flat_map(|source| keys_read_by(source))
        .collect();
    for expected in [
        "default_model",
        "compact_at",
        "type",
        "matcher",
        "mcpServers",
        "toolTimeoutMs",
    ] {
        assert!(
            keys.iter().any(|k| k == expected),
            "the key scanner missed `{expected}` in {keys:?}"
        );
    }
    let missing: Vec<&String> = keys
        .iter()
        .filter(|key| !words.contains(key.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "skills/update-config.md doesn't mention: {missing:?}"
    );
}

fn keys_read_by(source: &str) -> Vec<String> {
    let source = source
        .split("#[cfg(test)]\nmod tests")
        .next()
        .unwrap_or_default();
    let mut keys = Vec::new();
    let (mut deserialize, mut camel, mut inside, mut skip, mut rename) =
        (false, false, false, false, None::<String>);
    for line in source.lines().map(str::trim) {
        if !inside {
            if line.starts_with("#[derive(") {
                deserialize = line.contains("Deserialize");
            } else if line.starts_with("#[serde(") {
                camel = line.contains("camelCase");
            } else if line.contains("struct ") {
                inside = deserialize && line.ends_with('{');
                deserialize = false;
            }
            continue;
        }
        if line == "}" {
            (inside, camel) = (false, false);
        } else if let Some(attr) = line.strip_prefix("#[serde(") {
            skip |= attr.starts_with("skip");
            rename = attr
                .strip_prefix("rename = \"")
                .and_then(|r| r.split('"').next())
                .map(String::from)
                .or(rename);
        } else if let Some((field, _)) = line.strip_prefix("pub ").unwrap_or(line).split_once(':') {
            let field = field.trim();
            if field.chars().all(|c| c.is_alphanumeric() || c == '_') && !std::mem::take(&mut skip)
            {
                keys.push(rename.take().unwrap_or_else(|| {
                    if camel {
                        camel_case(field)
                    } else {
                        field.to_string()
                    }
                }));
            }
            rename = None;
        }
    }
    keys
}

fn camel_case(snake: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for c in snake.chars() {
        match c {
            '_' => upper = true,
            c if upper => {
                out.extend(c.to_uppercase());
                upper = false;
            }
            c => out.push(c),
        }
    }
    out
}
