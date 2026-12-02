//! Whether an interactive session was quit or cut off. The TUI notes `open` in a log when it
//! takes the session up and `exit` when the user leaves it, so a log whose last note is `open`
//! lost its process another way: a closed terminal or tab, an agent manager or the computer
//! restarting, a kill or a crash. A bare `killi` continues such a session.

use super::*;

use std::io::{BufRead, BufReader};

const OPEN: &[u8] = br#"{"type":"open""#;
const EXIT: &[u8] = br#"{"type":"exit""#;

impl Session {
    /// Notes that an interactive session has this log open. Best effort: a log that can't take
    /// the note is only not continued by itself.
    pub fn mark_open(&mut self) {
        let _ = self.record(&serde_json::json!({"type": "open"}));
    }

    /// Notes that the user left this session.
    pub fn mark_exit(&mut self) {
        let _ = self.record(&serde_json::json!({"type": "exit"}));
    }
}

/// Whether the log's last `open` or `exit` note is `open`. Each note is a whole line of its
/// own, so a message quoting one never starts a line with it. A log from before these notes
/// has neither and reads as quit.
pub(super) fn cut_off(path: &Path) -> bool {
    let Ok(file) = File::open(path) else {
        return false;
    };
    let mut open = false;
    for line in BufReader::new(file).split(b'\n') {
        let Ok(line) = line else {
            return false;
        };
        if line.starts_with(OPEN) {
            open = true;
        } else if line.starts_with(EXIT) {
            open = false;
        }
    }
    open
}

/// The log `-r` names: a path, or else the id of one of this folder's sessions (the log's file
/// name, which hooks get as `session_id`), so a tool that keeps that id can resume it with
/// `killi --resume <id>`.
pub fn named(cwd: &Path, arg: &Path) -> PathBuf {
    named_in(&project_dir(cwd), arg)
}

fn named_in(dir: &Path, arg: &Path) -> PathBuf {
    if arg.exists() || arg.components().count() != 1 {
        return arg.to_path_buf();
    }
    let by_id = dir.join(arg).with_extension("jsonl");
    if by_id.is_file() {
        by_id
    } else {
        arg.to_path_buf()
    }
}

/// The session a bare `killi` continues: this folder's newest log with a typed prompt that no
/// running session holds, when it was cut off rather than quit. A newer session the user quit,
/// or one from `-p`, means the cut-off one is not what they came back to.
pub fn cut_off_latest(cwd: &Path) -> Option<PathBuf> {
    cut_off_latest_in(&project_dir(cwd))
}

fn cut_off_latest_in(dir: &Path) -> Option<PathBuf> {
    let mut logs: Vec<(PathBuf, SystemTime)> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "jsonl"))
        .filter_map(|path| {
            let modified = fs::metadata(&path).and_then(|m| m.modified()).ok()?;
            Some((path, modified))
        })
        .collect();
    logs.sort_by_key(|(_, modified)| std::cmp::Reverse(*modified));
    let (path, _) = logs
        .into_iter()
        .find(|(path, _)| !is_locked(path) && scan_prompts(path).is_some())?;
    cut_off(&path).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A log with a typed prompt, then `notes` (`open`/`exit`/`signal`), last changed at `secs`.
    fn log(dir: &Path, name: &str, notes: &[&str], secs: u64) -> PathBuf {
        let path = dir.join(format!("{name}.jsonl"));
        let mut text = String::new();
        for entry in [
            json!({"type": "message", "message": {"role": "system", "content": "sys"}}),
            json!({"type": "message", "message": {"role": "user", "content": "fix it"}}),
        ] {
            text.push_str(&format!("{entry}\n"));
        }
        for note in notes {
            text.push_str(&format!("{{\"type\":\"{note}\",\"ts\":1}}\n"));
        }
        fs::write(&path, text).unwrap();
        let when = UNIX_EPOCH + Duration::from_secs(secs);
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(when)
            .unwrap();
        path
    }

    #[test]
    fn a_log_is_cut_off_when_its_last_note_is_open() {
        let dir = crate::test_temp::TempDir::new("killi-cut-off");
        assert!(cut_off(&log(&dir, "a", &["open"], 1)));
        assert!(cut_off(&log(&dir, "b", &["open", "signal"], 1)));
        assert!(cut_off(&log(&dir, "c", &["open", "exit", "open"], 1)));
        assert!(!cut_off(&log(&dir, "d", &["open", "exit"], 1)));
        // From before the notes, or from `-p`: quit, whatever ended it.
        assert!(!cut_off(&log(&dir, "e", &[], 1)));
        assert!(!cut_off(&log(&dir, "f", &["signal"], 1)));
    }

    #[test]
    fn resume_takes_a_session_id_as_well_as_a_path() {
        let dir = crate::test_temp::TempDir::new("killi-named");
        let path = log(&dir, "1796000000-42", &[], 1);
        assert_eq!(named_in(&dir, Path::new("1796000000-42")), path);
        assert_eq!(named_in(&dir, &path), path);
        // An id with no log here, and a path, stay as given, so the error names them.
        assert_eq!(named_in(&dir, Path::new("nope")), PathBuf::from("nope"));
        assert_eq!(named_in(&dir, Path::new("a/b")), PathBuf::from("a/b"));
    }

    #[test]
    fn the_notes_a_session_writes_are_read_back() {
        let dir = crate::test_temp::TempDir::new("killi-cut-off-written");
        let path = log(&dir, "a", &[], 1);
        let mut session = Session::open(&path).unwrap();
        session.mark_open();
        assert!(cut_off(&path));
        session.mark_exit();
        assert!(!cut_off(&path));
    }

    #[test]
    fn a_note_quoted_in_a_message_is_not_a_note() {
        let dir = crate::test_temp::TempDir::new("killi-cut-off-quoted");
        let path = log(&dir, "a", &["open"], 1);
        let quoted = json!({"type": "message", "message": {"role": "user", "content": "{\"type\":\"exit\"}\n{\"type\":\"exit\"}"}});
        let mut file = File::options().append(true).open(&path).unwrap();
        writeln!(file, "{quoted}").unwrap();
        assert!(cut_off(&path));
    }

    #[test]
    fn the_newest_session_is_continued_only_when_it_was_cut_off() {
        let dir = crate::test_temp::TempDir::new("killi-cut-off-latest");
        let older = log(&dir, "1", &["open"], 1_000);
        let newest = log(&dir, "2", &["open", "signal"], 2_000);
        assert_eq!(cut_off_latest_in(&dir), Some(newest.clone()));

        // A running session holds the newest: the one before it is next.
        let held = Session::open(&newest).unwrap();
        assert_eq!(cut_off_latest_in(&dir), Some(older));
        drop(held);
        crate::test_temp::await_unlocked(&newest);

        // A log with no prompt yet is passed over.
        fs::write(dir.join("3.jsonl"), "{\"type\":\"open\"}\n").unwrap();
        assert_eq!(cut_off_latest_in(&dir), Some(newest));

        // A newer session the user quit means none is continued.
        log(&dir, "4", &["open", "exit"], 4_000_000_000);
        assert_eq!(cut_off_latest_in(&dir), None);
    }
}
