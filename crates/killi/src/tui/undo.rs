use super::*;

pub(super) fn undo_empty(snapshots: &Snapshots) -> bool {
    snapshots.last_taken().is_none() && snapshots.disabled.is_none()
}

pub(super) fn undo_paths(changes: &[String]) -> Vec<String> {
    changes
        .iter()
        .filter_map(|change| {
            let change = change.trim();
            if change.is_empty() {
                return None;
            }
            if let Some((_, path)) = change.rsplit_once('\t') {
                let path = path.trim();
                return (!path.is_empty()).then(|| path.to_string());
            }
            match change.split_once(' ') {
                Some((_, path)) => {
                    let path = path.trim();
                    (!path.is_empty()).then(|| path.to_string())
                }
                None => Some(change.to_string()),
            }
        })
        .collect()
}

pub(super) fn undo_note(before: &str, paths: &[String]) -> String {
    const MAX_PATHS: usize = 30;
    let listed = if paths.len() > MAX_PATHS {
        format!(
            "{}, and {} more",
            paths[..MAX_PATHS].join(", "),
            paths.len() - MAX_PATHS
        )
    } else {
        paths.join(", ")
    };
    format!(
        "The user ran /undo: files were restored to how they were before {before}. Changed back: {listed}. Read files again before relying on what you saw."
    )
}

impl App {
    pub(super) fn release_prompt(&mut self) {
        if let Some((prompt, _)) = self.held_prompt.take() {
            self.commit_prompt(&prompt);
        }
    }

    pub(super) fn take_back(&mut self, agent: &mut Agent) -> Result<bool> {
        if self.held_prompt.is_none()
            || self.send_now
            || !self.partial.trim().is_empty()
            || !agent.retract()?
        {
            return Ok(false);
        }
        let (prompt, images) = self.held_prompt.take().expect("a held prompt");
        self.thinking = None;
        let _ = self.reasoning.finish();
        self.end_busy();
        if let Some(panel) = &mut self.skydive {
            panel.reply = "Stopped. Prompt restored in the terminal.".into();
        }
        let typed = std::mem::take(&mut self.queued);
        let queued = agent
            .take_steered()
            .into_iter()
            .enumerate()
            .map(|(i, (expanded, images))| (typed.get(i).cloned().unwrap_or(expanded), images));
        let draft = self.editor.take_draft();
        let mut back = Vec::new();
        if let Some(id) = self.scheduled {
            self.notice(&format!(
                "Skipped scheduled task #{id}; it runs again after its interval."
            ));
        } else {
            back.push((prompt, images));
        }
        self.schedules.defer_due(tokio::time::Instant::now());
        back.extend(queued);
        back.extend(Some(draft).filter(|(text, _)| !text.is_empty()));
        restore_steered(&mut self.editor, back);
        self.last_end = None;
        Ok(true)
    }

    pub(super) fn restore_queued(&mut self, ended: &Ended) {
        if matches!(ended, Ended::Interrupted) {
            if self.send_now {
                self.notice("Cancelled to send your message now.");
                return;
            }
            self.controls.steer.borrow_mut().clear();
            self.queued.clear();
            self.notice("Cancelled.");
            return;
        }
        let typed = std::mem::take(&mut self.queued);
        let steered: Vec<Steered> = self.controls.steer.borrow_mut().drain(..).collect();
        if steered.is_empty() {
            return;
        }
        let mut back: Vec<Steered> = steered
            .into_iter()
            .enumerate()
            .map(|(i, (expanded, images))| (typed.get(i).cloned().unwrap_or(expanded), images))
            .collect();
        let draft = self.editor.take_draft();
        back.extend(Some(draft).filter(|(text, _)| !text.is_empty()));
        restore_steered(&mut self.editor, back);
        self.notice("What you sent meanwhile is back in the prompt; Enter sends it.");
    }
}

pub(super) fn restore_steered(editor: &mut Editor, steered: Vec<Steered>) {
    let mut first = editor.is_empty();
    for (text, images) in steered {
        if !first {
            editor.insert("\n\n");
        }
        first = false;
        insert_with_images(editor, &text, &images);
    }
}

fn insert_with_images(editor: &mut Editor, text: &str, images: &[Image]) {
    let mut rest = text;
    let mut placed = vec![false; images.len()];
    loop {
        let mut next: Option<(usize, usize)> = None;
        for (i, image) in images.iter().enumerate() {
            if placed[i] {
                continue;
            }
            if let Some(at) = rest.find(image.label.as_str()) {
                let before = next.is_none_or(|(best, _)| at < best);
                if before {
                    next = Some((at, i));
                }
            }
        }
        let Some((at, i)) = next else { break };
        editor.insert(&rest[..at]);
        editor.attach(images[i].url.clone());
        rest = &rest[at + images[i].label.len()..];
        placed[i] = true;
    }
    editor.insert(rest);
    for (image, done) in images.iter().zip(placed) {
        if !done {
            editor.attach(image.url.clone());
        }
    }
}
