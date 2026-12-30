use super::super::*;

impl App {
    pub(in crate::tui) fn live(&mut self) -> (Vec<String>, usize, usize) {
        let width = self.width;
        let mut rows: Vec<String> = Vec::new();

        let mut shrink_tasks: Vec<usize> = Vec::new();
        let mut todo_rows = None;
        let mut shrink_queue: Vec<usize> = Vec::new();
        let mut shrink_head: Vec<usize> = Vec::new();

        let space = |rows: &mut Vec<String>| {
            if rows.last().map_or(!self.last_blank, |row| !row.is_empty()) {
                rows.push(String::new());
            }
        };
        if let Some((prompt, _)) = &self.held_prompt {
            space(&mut rows);
            rows.extend(prompt_rows(prompt, width));
            rows.push(String::new());
        }
        if !self.partial.is_empty() {
            space(&mut rows);
            let cached = match &self.preview_cache {
                Some((tail, cached_width, cached_gen, preview))
                    if *tail == self.partial
                        && *cached_width == width
                        && *cached_gen == self.markdown.generation() =>
                {
                    Some(preview.clone())
                }
                _ => None,
            };
            let preview = match cached {
                Some(preview) => preview,
                None => {
                    let mut markdown = self.markdown.clone();
                    let mut styled = markdown.line(&self.partial);
                    styled.extend(markdown.finish());
                    let preview: Vec<String> =
                        styled.iter().flat_map(|row| wrap(row, width)).collect();
                    self.preview_cache = Some((
                        self.partial.clone(),
                        width,
                        self.markdown.generation(),
                        preview.clone(),
                    ));
                    preview
                }
            };
            let head = rows.len();
            rows.extend(preview.into_iter().rev().take(6).rev());
            shrink_head.extend(head..rows.len());
        } else {
            self.preview_cache = None;
        }
        if let Some(started) = self.busy {
            let frame = QUARTER[self.spinner % QUARTER.len()];

            if !rows.is_empty() || matches!(self.last_kind, Kind::Text | Kind::Note) {
                space(&mut rows);
            }
            let waiting_on_you = |running: &Running| {
                self.asking.is_some()
                    && (running.summary.starts_with("ask_user_question")
                        || running.summary.starts_with("exit_plan_mode"))
            };
            for running in self.running.iter().filter(|r| !waiting_on_you(r)).take(5) {
                if let Some(swarm) = self.swarm.as_ref().filter(|s| s.id == running.id) {
                    space(&mut rows);
                    rows.extend(swarm.rows(width, self.spinner, (self.height / 3).clamp(6, 14)));
                    continue;
                }
                let took = format!(" {DIM}· {}{RESET}", clock(running.started.elapsed()));
                let line = match &running.label {
                    Some(label) => format!(
                        "  {DIM}↳ {label}:{RESET} {BOLD}{LAGOON}{frame}{RESET} {DIM}{}{RESET}{took}",
                        tool_text(&running.summary)
                    ),
                    None => format!(
                        "{BOLD}{LAGOON}{frame}{RESET} {}{took}",
                        tool_summary(&tool_text(&running.summary), true)
                    ),
                };
                rows.push(fit(&line, width));
            }
            if let Some((question, since)) = &self.aside {
                let question = clip(
                    &question.split_whitespace().collect::<Vec<_>>().join(" "),
                    width.saturating_sub(14),
                );
                shrink_head.push(rows.len());

                rows.push(fit(
                    &format!(
                        "{BOLD}{FIN}❯{RESET} {BOLD}{FIN}btw{RESET} {BOLD}{question}{RESET}{DIM} · {}{RESET}",
                        clock(since.elapsed())
                    ),
                    width,
                ));
            }
            let peers = rows.len();
            rows.extend(self.peer_rows(frame, width));
            shrink_head.extend(peers..rows.len());
            let prune_wait = self
                .running
                .iter()
                .any(|running| running.id == PRUNE_WAIT_ID);
            if self.asking.is_none() && !prune_wait {
                space(&mut rows);
                let retry = self.retry.map(|(attempt, until)| {
                    (attempt, until.saturating_duration_since(Instant::now()))
                });
                let (action, detail) =
                    if let Some((attempt, left)) = retry.filter(|(_, left)| !left.is_zero()) {
                        (
                            "retrying",
                            format!("in {} · attempt {attempt}", clock(left)),
                        )
                    } else if self.snapshotting.get() {
                        (
                            snapshot_word(self.snapshot_seq, self.spinner),
                            String::new(),
                        )
                    } else if let Some((_, text)) = &self.thinking {
                        ("thinking", first_sentence(text))
                    } else if !self.partial.trim().is_empty() {
                        ("writing", String::new())
                    } else {
                        ("working", String::new())
                    };
                let row = working_row(
                    self.wait.follow(action, self.spinner),
                    started.elapsed(),
                    action,
                    &detail,
                    &self.turn_out(),
                    self.session_tps(),
                    width,
                );
                rows.push(if detail.is_empty() {
                    self.wait.beside(row, width)
                } else {
                    row
                });
            }
            let queue = rows.len();
            for queued in &self.queued {
                rows.push(fit(&queued_row(queued), width));
            }
            shrink_queue.extend(queue..rows.len());
        } else if !self.peer_asking.is_empty() {
            space(&mut rows);
            rows.extend(self.peer_rows(QUARTER[self.spinner % QUARTER.len()], width));
        }
        if self.swarm.is_none()
            && let Some(swarm) = self.paused_swarm()
        {
            space(&mut rows);
            let header = rows.len();
            rows.extend(swarm.rows(width, 0, (self.height / 3).clamp(6, 14)));
            shrink_head.extend((header + 1..rows.len()).rev());
        }
        let background = self.background_rows(width);
        if !background.is_empty() {
            let at = rows.len();
            space(&mut rows);
            rows.extend(background);
            shrink_queue.extend(at..rows.len());
        }
        if self.todos.iter().any(|t| t.status != "completed") {
            let tasks = rows.len();
            space(&mut rows);
            let done = self
                .todos
                .iter()
                .filter(|t| t.status == "completed")
                .count();
            let first = rows.len();
            let hint = if self.todos_expanded {
                " · double-click collapses"
            } else {
                ""
            };
            rows.push(fit(
                &format!("  {DIM}tasks {done}/{}{hint}{RESET}", self.todos.len()),
                width,
            ));
            let visible = if self.todos_expanded {
                self.todos.len()
            } else {
                8
            };
            for todo in self.todos.iter().take(visible) {
                let line = match todo.status.as_str() {
                    "completed" => format!("{LAGOON}✓{RESET} {DIM}{}{RESET}", todo.content),
                    "in_progress" => format!("{LAGOON}◐{RESET} {}", todo.content),
                    _ => format!("{FAINT}○{RESET} {}", todo.content),
                };
                rows.push(fit(&format!("  {line}"), width));
            }
            if self.todos.len() > visible {
                rows.push(fit(
                    &format!(
                        "  {DIM}… {} more · double-click expands{RESET}",
                        self.todos.len() - visible
                    ),
                    width,
                ));
            }
            todo_rows = Some((first, rows.len() - 1));
            shrink_tasks.extend((tasks..rows.len()).rev());
        }
        if self.picker.is_some() && self.theme_before_preview.is_some() {
            let specimen = rows.len();
            space(&mut rows);
            rows.extend(self.theme_specimen_rows(width));
            shrink_head.extend((specimen..rows.len()).rev());
        }
        let shell = (self.asking.is_none() && self.picker.is_none())
            .then(|| super::super::shell::shell_arg(self.editor.text()))
            .flatten();
        let mode = match shell.as_deref() {
            Some("") if self.busy.is_some() => Some("shell · !cmd runs locally"),
            Some("") => Some("shell · Enter opens a shell"),
            Some(_) => Some("shell · Enter runs locally"),
            None => self
                .controls
                .plan
                .get()
                .then_some("plan mode · Shift+Tab leaves it"),
        };
        let plan = self.controls.plan.get();
        let rule_ink = if plan { LAGOON } else { RULE };
        space(&mut rows);
        rows.push(fit(&rule(mode, width, rule_ink), width));
        let known = |name: &str| {
            self.entries
                .iter()
                .any(|e| e.name == name || e.aliases.iter().any(|a| a == name))
        };
        let prompt = if shell.is_some() {
            format!("{LAGOON}${RESET} ")
        } else if plan {
            format!("{LAGOON}❯{RESET} ")
        } else {
            format!("{FIN}❯{RESET} ")
        };

        let ghost = self
            .ghost()
            .filter(|_| !self.editor.is_empty())
            .unwrap_or("");
        let (mut input, cursor_row, cursor_col) = self.editor.render(&prompt, width, &known, ghost);
        if self.completing() {
            let gap = if self.editor.is_empty() { "" } else { " " };
            let room = width.saturating_sub(cursor_col + gap.len());
            let island = banner::working_island(self.spinner, "suggesting…", room);
            if text::width(&island) <= room {
                input[cursor_row].push_str(gap);
                input[cursor_row].push_str(&island);
            }
        } else if let Some(hint) = self.placeholder() {
            let ink = if plan { LAGOON } else { FIN };
            input[0] = fit(&format!("{ink}❯{RESET} {hint}"), width);
        }
        let first = self
            .input_first
            .min(input.len().saturating_sub(MAX_INPUT_ROWS))
            .min(cursor_row)
            .max(cursor_row.saturating_sub(MAX_INPUT_ROWS - 1));
        self.input_first = first;
        let top = rows.len();
        let total = input.len();
        rows.extend(input.into_iter().skip(first).take(MAX_INPUT_ROWS));
        let mut input_rows = InputRows {
            top,
            first,
            count: rows.len() - top,
            indent: text::width(&prompt),
            total,
        };
        let mut cursor = (top + cursor_row - first, cursor_col);
        rows.push(rule(mode.map(|_| ""), width, rule_ink));
        let modal = self.picker.is_some() || self.asking.is_some();
        let room = (self.height - 1)
            .saturating_sub(rows.len() - top + 4 + usize::from(modal))
            .min(MENU_ROWS);
        let listed = rows.len();
        if modal {
            rows.push(String::new());
        }
        if let Some(menu) = self.suggestions() {
            let visible = menu.items.len().min(room);
            if visible > 0 {
                rows.extend(self.menu_rows(&menu, visible));
            }
        }
        if let Some(picker) = &self.picker {
            let count = picker.shown.len();
            let visible = count.min(room.saturating_sub(1).max(1));
            rows.push(fit(&title_rule(&picker.title, width), width));
            let names: Vec<String> = picker
                .shown
                .iter()
                .map(|&i| {
                    let name = &picker.options[i].0;
                    match (picker.multi, picker.ticked.contains(&i)) {
                        (true, true) => format!("[x] {name}"),
                        (true, false) => format!("[ ] {name}"),
                        _ => name.clone(),
                    }
                })
                .collect();
            let options: Vec<(String, &str)> = picker
                .shown
                .iter()
                .zip(names)
                .map(|(&i, name)| (name, picker.options[i].1.as_str()))
                .collect();
            let options: Vec<(&str, &str)> = options
                .iter()
                .map(|(name, note)| (name.as_str(), *note))
                .collect();
            rows.extend(choice_rows(
                &options,
                picker.selected,
                visible,
                width,
                width * 3 / 5,
            ));
            let position = if count > visible {
                format!("{}/{count}", picker.selected + 1)
            } else {
                String::new()
            };
            let filter = match (picker.query.is_empty(), count) {
                (true, _) => "type to filter".to_string(),
                (false, 0) => format!("{RESET}{}{DIM} matches nothing", picker.query),
                (false, _) => format!("filter {RESET}{}{DIM}", picker.query),
            };
            let hints = if picker.multi {
                vec![
                    (2, filter),
                    (1, position),
                    (4, "↑↓ choose".into()),
                    (5, "Space ticks · Enter saves".into()),
                    (3, "Esc cancels".into()),
                ]
            } else {
                vec![
                    (2, filter),
                    (1, position),
                    (4, "↑↓ choose".into()),
                    (5, "Tab or Enter selects".into()),
                    (3, "Esc closes".into()),
                ]
            };
            rows.push(hint_row(&hints, width));
        }
        if let Some(asking) = &self.asking {
            let past = self
                .ask_view
                .and_then(|view| self.ask_past.get(view))
                .filter(|_| !asking.internal && !asking.question.plan);
            let (options, selected) = match past {
                Some(past) => (past.options.as_slice(), past.selected),
                None => (asking.question.options.as_slice(), asking.selected),
            };
            let names: Vec<String> = options
                .iter()
                .enumerate()
                .map(|(i, o)| format!("{}. {}", i + 1, text::sanitize_row(o)))
                .collect();
            if let (Some(past), Some(view)) = (past, self.ask_view) {
                let head = format!(
                    "{BOLD}{FIN}?{RESET} {DIM}question {}/{}{RESET} {BOLD}{}{RESET}",
                    view + 1,
                    self.ask_past.len() + 1,
                    first_line(&past.text, 80)
                );
                rows.push(fit(&head, width));
            }
            let visible = names.len().min(room.max(1));
            rows.extend(ask_rows(
                &names,
                selected.min(names.len().saturating_sub(1)),
                visible,
                width,
            ));
            if let Some(past) = past {
                rows.push(fit(
                    &format!(
                        "  {FIN}↳{RESET} {DIM}answered: {}",
                        text::sanitize_row(&past.answer)
                    ),
                    width,
                ));
            }
            let mut hints: Vec<(u8, String)> = match names.len() {
                0 => Vec::new(),
                1 => vec![(5, "Tab or Enter chooses".into())],
                n => vec![
                    (4, format!("1-{} or ↑↓ choose", n.min(9))),
                    (5, "Tab or Enter confirms".into()),
                ],
            };
            match past {
                Some(_) => {
                    if let Some(confirm) = hints.get_mut(1) {
                        confirm.1 = "Tab or Enter confirms change".into();
                    }
                    hints.push((
                        6,
                        format!(
                            "←→ questions {}/{}",
                            self.ask_view.expect("viewing an answered question") + 1,
                            self.ask_past.len() + 1
                        ),
                    ));
                    hints.extend([
                        (3, "or type a new answer".to_string()),
                        (2, "Esc back".to_string()),
                    ]);
                }
                None => {
                    let own = if asking.question.plan {
                        "or type a change"
                    } else {
                        "or type an answer"
                    };
                    if !asking.internal && !asking.question.plan && !self.ask_past.is_empty() {
                        hints.push((6, "← previous question".to_string()));
                    }
                    hints.extend([(3, own.to_string()), (2, "Esc dismisses".to_string())]);
                }
            }
            rows.push(hint_row(&hints, width));
        }
        if rows.len() > listed + usize::from(modal) {
            rows.push(String::new());
        }
        if self
            .exit_armed
            .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            rows.push(fit(
                &format!("{DIM}Press Ctrl+C again to exit.{RESET}"),
                width,
            ));
        }
        rows.push(self.status_line(width));
        let mut gone = 0;
        let mut excess = rows.len().saturating_sub(self.height - 1);
        if excess > 0 {
            let mut drop: Vec<usize> = shrink_tasks
                .into_iter()
                .chain(shrink_queue)
                .chain(shrink_head)
                .take(excess)
                .collect();
            drop.sort_unstable_by(|a, b| b.cmp(a));
            gone = drop.iter().filter(|&&i| i < cursor.0).count();
            let mut todo_dropped = false;
            for i in drop {
                if let Some((first, last)) = todo_rows {
                    todo_dropped |= (first..=last).contains(&i);
                }
                todo_rows = todo_rows.and_then(|(first, last)| {
                    if i < first {
                        Some((first - 1, last - 1))
                    } else if i <= last {
                        (first < last).then_some((first, last - 1))
                    } else {
                        Some((first, last))
                    }
                });
                rows.remove(i);
            }

            if todo_dropped {
                match todo_rows {
                    Some((first, last)) if first < last => {
                        let shown = last - first;
                        if shown < self.todos.len() {
                            let hint = if !self.todos_expanded && self.todos.len() > 8 {
                                " · double-click expands"
                            } else {
                                ""
                            };
                            rows[last] = fit(
                                &format!(
                                    "  {DIM}… {} more{hint}{RESET}",
                                    self.todos.len() - (shown - 1)
                                ),
                                width,
                            );
                        }
                    }
                    Some(_) if !self.todos_expanded && self.todos.len() > 8 => {
                        todo_rows = None;
                    }
                    _ => {}
                }
            }
            cursor.0 -= gone;

            input_rows.top -= gone;
            excess = rows.len().saturating_sub(self.height - 1);
        }
        if excess > 0 {
            let cut = excess.min(top.saturating_sub(gone));
            rows.drain(..cut);
            todo_rows = todo_rows.and_then(|(first, last)| {
                Some((first.saturating_sub(cut), last.checked_sub(cut)?))
            });
            cursor.0 -= cut;
            input_rows.top -= cut;
        }

        let pad = match (self.fullscreen, self.idle_mark.is_some()) {
            (false, _) => padding(
                self.height,
                self.content_rows + self.pending_rows(),
                rows.len(),
            ),
            (true, true) if self.history.below(1) == 0 => {
                padding(self.height, self.history.all_rows().len(), rows.len())
            }
            (true, _) => 0,
        };
        let click = self.mark_click.and_then(|(at, side)| {
            let since = at.elapsed().as_secs_f32();
            (since < banner::CLICK_DURATION).then_some(banner::Click { since, side })
        });
        let canvas = match self.idle_mark {
            Some(since) => banner::mark(since.elapsed().as_secs_f32(), click, pad, width),
            None => vec![String::new(); pad],
        };
        self.mark_drawn = self.idle_mark.is_some() && canvas.iter().any(|row| !row.is_empty());
        self.mark_rect = self.mark_drawn.then(|| banner::place(pad, width)).flatten();
        rows.splice(0..0, canvas);
        input_rows.top += pad;
        self.input_rows = input_rows;
        self.todo_rows = todo_rows.map(|(first, last)| (first + pad, last + pad));
        (rows, cursor.0 + pad, cursor.1)
    }
}
