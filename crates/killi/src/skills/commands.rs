use std::fs;
use std::path::PathBuf;

use serde_json::Value;

use super::{Parent, Skill};

pub(super) fn declared(parent: &Skill) -> Vec<Skill> {
    let Some(folder) = parent.path.parent() else {
        return Vec::new();
    };
    let Ok(text) = fs::read_to_string(&parent.path) else {
        return Vec::new();
    };
    let mut found: Vec<Skill> = Vec::new();
    let push = |found: &mut Vec<Skill>, name: String, description: String, path: PathBuf| {
        if valid(&name)
            && !name.eq_ignore_ascii_case(&parent.name)
            && path.is_file()
            && !found.iter().any(|s| s.name.eq_ignore_ascii_case(&name))
        {
            found.push(Skill {
                name,
                description,
                path,
                builtin: None,
                parent: Some(Parent {
                    name: parent.name.clone(),
                    path: parent.path.clone(),
                }),
            });
        }
    };
    for (name, description, target) in table(&text) {
        push(&mut found, name, description, folder.join(target));
    }
    for (name, description) in metadata(folder) {
        match found
            .iter_mut()
            .find(|s| s.name.eq_ignore_ascii_case(&name))
        {
            Some(skill) if !description.is_empty() => skill.description = description,
            Some(_) => {}
            None => {
                let path = ["reference", "references"]
                    .iter()
                    .map(|dir| folder.join(dir).join(format!("{name}.md")))
                    .find(|p| p.is_file())
                    .unwrap_or_else(|| folder.join("reference").join(format!("{name}.md")));
                push(&mut found, name, description, path);
            }
        }
    }
    found
}

fn valid(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn table(text: &str) -> Vec<(String, String, String)> {
    let mut rows = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if !line.starts_with('|') {
            continue;
        }
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        let Some((name, target)) = cells.first().and_then(|first| {
            let inside = first.strip_prefix('`')?.split('`').next()?;
            let name = inside
                .split_whitespace()
                .next()?
                .trim_start_matches(['$', '/']);
            Some((name.to_string(), link(line)?))
        }) else {
            continue;
        };
        let description = cells
            .iter()
            .rposition(|cell| cell.contains("]("))
            .and_then(|at| at.checked_sub(1).map(|at| cells[at]))
            .unwrap_or_default()
            .replace('`', "");
        rows.push((name, description, target));
    }
    rows
}

fn link(line: &str) -> Option<String> {
    let mut rest = line;
    while let Some((_, tail)) = rest.split_once("](") {
        let target = tail
            .split([')', ' '])
            .next()
            .unwrap_or_default()
            .trim_matches(['<', '>']);
        let target = target.split('#').next().unwrap_or_default();
        if target.ends_with(".md") && !target.contains("://") {
            return Some(target.to_string());
        }
        rest = tail;
    }
    None
}

fn metadata(folder: &std::path::Path) -> Vec<(String, String)> {
    let text = [
        folder.join("command-metadata.json"),
        folder.join("scripts/command-metadata.json"),
    ]
    .iter()
    .find_map(|path| fs::read_to_string(path).ok());
    let Some(text) = text else {
        return Vec::new();
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    map.iter()
        .map(|(name, info)| {
            (
                name.clone(),
                info["description"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}
