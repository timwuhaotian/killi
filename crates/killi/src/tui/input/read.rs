//! The loop that waits for the next thing to do: the prompt, a key, another session's
//! message, a task's answer or a timer.

use super::super::*;

impl App {
    pub(in crate::tui) async fn read_input(
        &mut self,
        keys: &mut EventStream,
    ) -> Result<Option<Input>> {
        if let Some(effort) = self.effort_later.take() {
            return Ok(Some(Input::Effort(effort)));
        }
        if let Some(input) = self.next_input.take() {
            self.recap = None;
            return Ok(Some(input));
        }
        if std::mem::take(&mut self.send_now)
            && let Some((text, images)) = self.send_now_prompt()
        {
            self.recap = None;
            return Ok(Some(Input::Prompt(text, images)));
        }
        if let Some(input) = self.take_scheduled() {
            return Ok(Some(input));
        }
        if let Some(input) = self.take_wake() {
            return Ok(Some(input));
        }
        // A newer killi found while the last turn ran is offered now that the prompt is back.
        if self.updates.found.is_some() {
            self.offer_update();
            self.draw()?;
        }
        let mut edge = tokio::time::interval(Duration::from_millis(50));
        edge.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut frames = tokio::time::interval(Duration::from_millis(100));
        frames.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut mark_frames = tokio::time::interval(Duration::from_millis(40));
        mark_frames.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut seconds = tokio::time::interval(Duration::from_secs(1));
        seconds.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            let event = tokio::select! {
                biased;
                event = keys.next() => event,
                _ = async { tokio::time::sleep_until(self.schedules.next_due().expect("a task is scheduled")).await }, if self.schedule_ready() && self.schedules.next_due().is_some() => {
                    // `None` from here would read as quitting, so a miss just waits again.
                    if let Some(input) = self.take_scheduled() {
                        return Ok(Some(input));
                    }
                    continue;
                }
                () = resumed() => {
                    self.draw()?;
                    continue;
                }
                // A drag held at an edge keeps scrolling while the pointer stays.
                _ = edge.tick(), if self.edge_scrolling() => {
                    self.edge_scroll();
                    self.draw()?;
                    continue;
                }
                Some(incoming) = next_incoming(&mut self.peers) => {
                    self.on_peer(incoming);
                    self.draw()?;
                    continue;
                }
                Some(answered) = self.peer_asks.next(), if !self.peer_asks.is_empty() => {
                    self.on_peer_answer(answered);
                    self.draw()?;
                    continue;
                }
                Some(done) = self.peer_running.next(), if !self.peer_running.is_empty() => {
                    self.on_peer_task_done(done);
                    self.draw()?;
                    continue;
                }
                Some(work) = background::next_work(&mut self.bg_rx) => {
                    self.on_background_work(work);
                    self.draw()?;
                    continue;
                }
                Some(id) = self.bg_running.next(), if !self.bg_running.is_empty() => {
                    self.on_background_done(id);
                    if let Some(input) = self.take_wake() {
                        return Ok(Some(input));
                    }
                    self.draw()?;
                    continue;
                }
                // The 1 s clock the branches below keep by sleeping: theirs is recreated
                // each round and the 40 ms tick would starve it, so this one persists.
                _ = seconds.tick(), if self.background_ticking() || !self.peer_asking.is_empty() => {
                    self.spinner += 1;
                    if let Some(input) = self.take_wake() {
                        return Ok(Some(input));
                    }
                    self.draw()?;
                    continue;
                }
                // A fresh session's icon turns at 25 frames a second, timed by the clock. Its
                // tick would starve the 1 s ones below, so it does what they do.
                _ = mark_frames.tick(), if self.idle_mark.is_some() && self.mark_drawn => {
                    if let Some(input) = self.take_wake() {
                        return Ok(Some(input));
                    }
                    self.draw()?;
                    continue;
                }
                // The suggestion island shimmers while the model is asked. Its tick comes
                // before the 1 s ones, which it would starve, so it does what they do.
                _ = frames.tick(), if self.completing() => {
                    self.spinner += 1;
                    if let Some(input) = self.take_wake() {
                        return Ok(Some(input));
                    }
                    self.draw()?;
                    continue;
                }
                () = tokio::time::sleep(Duration::from_secs(1)), if self.background_ticking() => {
                    self.spinner += 1;
                    if let Some(input) = self.take_wake() {
                        return Ok(Some(input));
                    }
                    self.draw()?;
                    continue;
                }
                // Keeps the clock on a question from another session moving while idle.
                () = tokio::time::sleep(Duration::from_secs(1)), if !self.peer_asking.is_empty() => {
                    self.spinner += 1;
                    self.draw()?;
                    continue;
                }
                done = async { self.recap.as_mut().expect("a recap is pending").as_mut().await }, if self.recap.is_some() => {
                    self.recap = None;
                    if let Ok((text, usage)) = done {
                        self.show_recap(&text, &usage);
                    }
                    self.draw()?;
                    continue;
                }
                suggestion = async { self.suggesting.as_mut().expect("a suggestion is pending").as_mut().await }, if self.suggesting.is_some() => {
                    self.suggesting = None;
                    if let Ok(text) = suggestion {
                        self.suggestion = Some(text);
                    }
                    self.draw()?;
                    continue;
                }
                // The user paused typing, or took the whole suggestion: ask how the prompt goes on.
                () = async { tokio::time::sleep_until(self.complete_at.expect("a completion is due").into()).await }, if self.complete_at.is_some() => {
                    self.complete_at = None;
                    self.ask_suggestion();
                    self.draw()?;
                    continue;
                }
                // The SearXNG Docker start of a /web-search-config flow: the keys stay alive
                // while it runs, and its answer applies the pick.
                started = async { self.searxng.as_mut().expect("searxng is starting").as_mut().await }, if self.searxng.is_some() => {
                    self.searxng = None;
                    match started {
                        Ok(url) => {
                            self.begin(Kind::Note);
                            self.commit(format!(
                                "{FAINT}✓{RESET} SearXNG answers at {url} (Docker container {CONTAINER}; it starts with Docker, docker stop {CONTAINER} stops it)."
                            ));
                            return Ok(Some(Input::Search("searxng".into(), Some(url), None)));
                        }
                        Err(e) => {
                            self.error(&e);
                            if self.search.is_some() {
                                self.search_ask("SearXNG instance URL:", Some("http://localhost:8888"), false);
                            }
                        }
                    }
                    self.draw()?;
                    continue;
                }
                // An /image generation: the keys stay alive while it runs, and its answer
                // names the file it saved.
                made = async { self.image_gen.as_mut().expect("an image is generating").as_mut().await }, if self.image_gen.is_some() => {
                    self.image_gen = None;
                    match made.1 {
                        Ok(path) => {
                            self.begin(Kind::Note);
                            self.commit(format!(
                                "{FAINT}✓{RESET} Image saved: {} ({} KB). @{} shows it to the model.",
                                tilde(&path),
                                std::fs::metadata(&path).map_or(0, |m| m.len() / 1024),
                                path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                            ));
                        }
                        Err(e) => self.error(&format!("Image failed: {e}")),
                    }
                    self.draw()?;
                    continue;
                }
                // Checking for a newer killi, and installing one, run as tasks beside the
                // session; their answers are taken here.
                () = async { tokio::time::sleep_until(self.updates.due.expect("a check is due").into()).await }, if self.updates.due.is_some() && self.updates.check.is_none() => {
                    self.start_update_check();
                    continue;
                }
                checked = async { (&mut self.updates.check.as_mut().expect("a check runs")).await }, if self.updates.check.is_some() => {
                    self.on_update_checked(checked);
                    self.draw()?;
                    continue;
                }
                installed = async { (&mut self.updates.install.as_mut().expect("an install runs").1).await }, if self.updates.install.is_some() => {
                    self.on_update_installed(installed);
                    self.draw()?;
                    continue;
                }
            };
            let Some(event) = event else { return Ok(None) };
            let event = event?;
            let before = self.editor.text().to_string();
            let result = self.on_key_idle(event).await;
            if self.editor.text() != before {
                self.edited();
            }
            self.sync_menu();
            // A release that waited for the prompt to empty is offered once it has.
            if matches!(result, Idle::Continue) && self.updates.found.is_some() {
                self.offer_update();
            }
            self.draw()?;
            match result {
                Idle::Continue => {}
                Idle::Exit => return Ok(None),
                Idle::Input(input) => {
                    self.recap = None;
                    return Ok(Some(input));
                }
            }
        }
    }
}
