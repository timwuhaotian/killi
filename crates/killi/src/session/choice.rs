use super::*;

fn choice_path() -> PathBuf {
    killi_home().join("last-model.json")
}

pub fn last_choice() -> Choice {
    read_choice(&choice_path())
}

pub fn save_choice(choice: &Choice) -> Result<()> {
    write_choice(&choice_path(), choice)
}

pub(super) fn read_choice(path: &Path) -> Choice {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub(super) fn write_choice(path: &Path, choice: &Choice) -> Result<()> {
    crate::fs_atomic::write(path, serde_json::to_string(choice)?.as_bytes(), None)
        .with_context(|| format!("could not write {}", path.display()))
}
