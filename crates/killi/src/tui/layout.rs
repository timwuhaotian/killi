use super::*;

/// The status line's parts fitted to `width`; see `App::status_line`. The model and mode stand
/// at the left and the figures at the right edge, in groups three spaces apart. Each kind of
/// figure has its own color: the effort, the tokens and the branch; the meter is lagoon, and
/// warn from 80%. None when even the shortest layout runs past the window.
pub(super) fn status_layout(head: &str, status: &Status, width: usize) -> Option<String> {
    let warn = status
        .window
        .is_some_and(|window| near_full(status.context, window));
    let figure = |text: String| if warn { tint(WARN, &text) } else { text };
    let context = |bar: bool| match (status.window, bar) {
        (Some(window), true) => format!(
            "ctx {} {}",
            gauge(status.context, window),
            figure(format!("{}/{}", short(status.context), short(window)))
        ),
        (Some(window), false) => format!(
            "ctx {}",
            figure(format!("{}/{}", short(status.context), short(window)))
        ),
        (None, _) => format!("ctx {}", short(status.context)),
    };
    let percent = match status.window {
        Some(window) => format!(
            "ctx {}",
            figure(format!("{}%", status.context * 100 / window.max(1)))
        ),
        None => format!("ctx {}", short(status.context)),
    };
    let tokens = |cache: bool| {
        if status.prompt == 0 {
            return None;
        }
        let count = |n: String| tint(TOKENS, &n);
        let cached = status.cached * 100 / status.prompt.max(1);
        Some(match cache {
            true => format!(
                "{} in{dot}{} cached{dot}{} out",
                count(short(status.prompt)),
                count(format!("{cached}%")),
                count(short(status.completion)),
                dot = dot()
            ),
            false => format!(
                "{} in{dot}{} out",
                count(short(status.prompt)),
                count(short(status.completion)),
                dot = dot()
            ),
        })
    };
    let branch = |max: usize| {
        status.branch.as_ref().map(|branch| {
            let branch = clip(branch, max);
            match branch.strip_suffix('*') {
                Some(name) => format!("{}{}", tint(BRANCH, &format!("⎇ {name}")), tint(WARN, "*")),
                None => tint(BRANCH, &format!("⎇ {branch}")),
            }
        })
    };
    let layouts = [
        (context(true), tokens(true), branch(usize::MAX)),
        (context(true), tokens(false), branch(usize::MAX)),
        (context(true), None, branch(usize::MAX)),
        (context(false), None, branch(usize::MAX)),
        (percent.clone(), None, branch(16)),
        (percent.clone(), None, None),
    ];
    for (context, tokens, branch) in layouts {
        let figures: Vec<String> = [Some(context), tokens, branch]
            .into_iter()
            .flatten()
            .collect();
        let right = figures.join("   ");
        let used = text::width(head) + text::width(&right);
        if used + 3 <= width {
            return Some(format!(
                "{DIM}{head}{}{right}{RESET}",
                " ".repeat(width - used)
            ));
        }
    }
    None
}

impl App {
    /// The live area's rows and where the cursor goes in them, padded above with blank rows so
    /// it ends on the bottom row of a screen the conversation doesn't fill yet.
    pub(super) fn live(&mut self) -> (Vec<String>, usize, usize) {
        let width = self.width;
        let mut rows: Vec<String> = Vec::new();
        // Rows that go first when the live area runs past the window: the task list, then
        // the queue, then the streaming preview, the /btw block and the peer rows. The
        // running calls, the spinner and the retry countdown never go.
        let mut shrink_tasks: Vec<usize> = Vec::new();
        let mut todo_rows = None;
        let mut shrink_queue: Vec<usize> = Vec::new();
        let mut shrink_head: Vec<usize> = Vec::new();
        // A blank row, unless the row above is blank already: it keeps the parts of the live
        // area, and the live area and the conversation, from touching.
        let space = |rows: &mut Vec<String>| {
            if rows.last().map_or(!self.last_blank, |row| !row.is_empty()) {
                rows.push(String::new());
            }
        };
        if let Some((prompt, _)) = &self.held_prompt {
            // As `commit_prompt` prints it, so nothing moves when it is printed.
            space(&mut rows);
            rows.extend(prompt_rows(prompt, width));
            rows.push(String::new());
        }
        if !self.partial.is_empty() {
            // Preview touches the scrollback without this: `draw` prints pending rows
            // then the live rows with no gap of its own.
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
            // Work in flight continues the tool rows above it, but prose gets a blank row first.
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
                    // A panel, not one more tool row: the lines its finished subagents left
                    // above look like its own rows.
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
                // The question is the human's own and waits on the model, so the row wears
                // the human's mark and reads as the head of the block it becomes: the
                // question in bold, not a tool call's summary.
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
            if self.asking.is_none() {
                // The action word never touches the tool rows or the conversation; the
                // elapsed time and the interrupt hint sit on their own row under it.
                space(&mut rows);
                let retry = self.retry.map(|(attempt, until)| {
                    (attempt, until.saturating_duration_since(Instant::now()))
                });
                let out = self.turn_out();
                if self.snapshotting && retry.is_none_or(|(_, left)| left.is_zero()) {
                    rows.extend(
                        snapshot_rows(self.snapshot_seq, self.spinner, started.elapsed(), &out)
                            .into_iter()
                            .map(|row| fit(&row, width)),
                    );
                } else {
                    let (action, detail) =
                        if let Some((attempt, left)) = retry.filter(|(_, left)| !left.is_zero()) {
                            (
                                "retrying".to_string(),
                                format!("in {} · attempt {attempt}", clock(left)),
                            )
                        } else if let Some((_, text)) = &self.thinking {
                            ("thinking".to_string(), first_sentence(text))
                        } else if !self.partial.trim().is_empty() {
                            ("writing".to_string(), String::new())
                        } else {
                            ("working".to_string(), String::new())
                        };
                    rows.extend(
                        working_rows(
                            self.spinner,
                            started.elapsed(),
                            &action,
                            &detail,
                            &out,
                            width,
                        )
                        .into_iter()
                        .map(|row| fit(&row, width)),
                    );
                }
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
            // The /theme specimen stands where the conversation's newest rows would, above
            // the prompt, in the colors being previewed; a short window takes its rows from
            // the bottom, so its header and swatches are the last of it to go.
            let specimen = rows.len();
            space(&mut rows);
            rows.extend(self.theme_specimen_rows(width));
            shrink_head.extend((specimen..rows.len()).rev());
        }
        let shell = (self.asking.is_none() && self.picker.is_none())
            .then(|| super::shell::shell_arg(self.editor.text()))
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
        space(&mut rows);
        rows.push(fit(&rule(mode, width), width));
        let known = |name: &str| {
            self.entries
                .iter()
                .any(|e| e.name == name || e.aliases.iter().any(|a| a == name))
        };
        let prompt = if shell.is_some() {
            format!("{LAGOON}${RESET} ")
        } else {
            format!("{FIN}❯{RESET} ")
        };
        // An empty prompt shows the suggestion as its placeholder instead.
        let ghost = self
            .ghost()
            .filter(|_| !self.editor.is_empty())
            .unwrap_or("");
        let (mut input, cursor_row, cursor_col) = self.editor.render(&prompt, width, &known, ghost);
        if let Some(hint) = self.placeholder() {
            input[0] = fit(&format!("{FIN}❯{RESET} {hint}"), width);
        } else if self.completing() {
            // A paused draft carries the island a cell after the cursor, where the
            // continuation will show; with no room left on that row it goes without.
            let island = self.completing_island();
            if cursor_col + 1 + text::width(&island) <= width {
                input[cursor_row].push(' ');
                input[cursor_row].push_str(&island);
            }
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
        rows.push(rule(mode.map(|_| ""), width));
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
            // While an answered question is revisited, its text and given answer stand
            // above its options; the waiting question's text is in the scrollback already.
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
            // Shrinking takes todo rows from the bottom, the `more` row first; put it back
            // in place of the last surviving task, so the hidden count and the row a
            // double-click lands on stay the ones on screen.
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
            // Every row that shrinks away is above the prompt.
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
        // Inline, the area is padded down to the bottom row. Fullscreen, the view above fills
        // that room, unless killi's K turns in it while a fresh session waits.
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
        let click = self.mark_click.map(|(at, side)| banner::Click {
            since: at.elapsed().as_secs_f32(),
            side,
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

    /// What the empty prompt shows: the suggestion the model gave, or what the prompt takes.
    /// Nothing once something is typed or while a picker or a question waits, since those say
    /// it themselves.
    fn placeholder(&self) -> Option<String> {
        if !self.editor.is_empty() || self.picker.is_some() || self.asking.is_some() {
            return None;
        }
        if let Some(suggestion) = self.ghost() {
            return Some(format!(
                "{FAINT}{suggestion}{RESET}{DIM} · Tab or → fills it{RESET}"
            ));
        }
        if self.completing() {
            return Some(self.completing_island());
        }
        Some(format!(
            "{FAINT}{}{RESET}",
            placeholder(self.busy.is_some())
        ))
    }

    /// The slash or `@` menu, `visible` items at a time around the selection, and a line of keys.
    fn menu_rows(&self, menu: &Suggestions, visible: usize) -> Vec<String> {
        let count = menu.items.len();
        let selected = self.menu_selected.min(count - 1);
        let (lead, column) = match menu.fill {
            Fill::Command => ("/", 32),
            Fill::Argument => ("", 32),
            Fill::File => ("@", self.width),
        };
        let names: Vec<String> = menu
            .items
            .iter()
            .map(|i| format!("{lead}{}", i.value))
            .collect();
        let options: Vec<(&str, &str)> = names
            .iter()
            .zip(&menu.items)
            .map(|(name, item)| (name.as_str(), item.description.as_str()))
            .collect();
        let mut rows = choice_rows(&options, selected, visible, self.width, column);
        let position = if count > visible {
            format!("{}/{count}", selected + 1)
        } else {
            String::new()
        };
        let enter = match (menu.fill, runs_at_once(menu, selected)) {
            (Fill::Command, true) => "runs",
            (Fill::Command, false) => "completes",
            (Fill::Argument, _) => "fills in",
            (Fill::File, _) => "inserts",
        };
        let hints = [
            (1, position),
            (4, "↑↓ choose".into()),
            (5, format!("Tab or Enter {enter}")),
            (3, "Esc closes".into()),
        ];
        rows.push(hint_row(&hints, self.width));
        rows
    }

    /// The status line for `width` columns. Parts drop out from the least to the most useful as
    /// the terminal narrows: the cache and token detail, the context bar, the branch, and last
    /// the context figure, so the model and mode stay on screen at any width. `swarm`, then
    /// `concise`, yield before the context figure does.
    pub(super) fn status_line(&self, width: usize) -> String {
        if self.needs_provider {
            let mut head = vec!["no provider".to_string()];
            if self.controls.plan.get() {
                head.push(format!("{LAGOON}plan mode{RESET}{DIM}"));
            }
            if self.controls.swarm.get() {
                head.push(format!("{LAGOON}swarm{RESET}{DIM}"));
            }
            if self.controls.mode.get() == Mode::Orchestrate {
                head.push(format!("{LAGOON}orchestrate{RESET}{DIM}"));
            }
            if self.controls.verbosity.get() == Verbosity::UltraConcise {
                head.push(format!("{LAGOON}concise{RESET}{DIM}"));
            }
            return format!("{DIM}{}{RESET}", fit(&head.join(&dot()), width));
        }
        let mut head = vec![self.status.model.clone()];
        if let Some((word, value)) = thinking_parts(&self.status.thinking) {
            let value = tint(EFFORT, value);
            head.push(if word.is_empty() {
                value
            } else {
                format!("{word} {value}")
            });
        }
        if let Some(backup) = self
            .status
            .backup
            .as_deref()
            .filter(|backup| *backup != self.status.model.as_str())
        {
            head.push(format!("{} {}", label("backup"), backup));
        }
        if self.controls.plan.get() {
            head.push(format!("{LAGOON}plan mode{RESET}{DIM}"));
        }
        // Shown while there's room, and given up in this order before the context figure.
        let yielding: Vec<String> = [
            self.controls
                .swarm
                .get()
                .then(|| format!("{LAGOON}swarm{RESET}{DIM}")),
            (self.controls.mode.get() == Mode::Orchestrate)
                .then(|| format!("{LAGOON}orchestrate{RESET}{DIM}")),
            (self.controls.verbosity.get() == Verbosity::UltraConcise)
                .then(|| format!("{LAGOON}concise{RESET}{DIM}")),
        ]
        .into_iter()
        .flatten()
        .collect();
        let with = |from: usize| {
            let parts: Vec<_> = head.iter().chain(&yielding[from..]).cloned().collect();
            parts.join(&dot())
        };
        for from in 0..=yielding.len() {
            if let Some(line) = status_layout(&with(from), &self.status, width) {
                return line;
            }
        }
        format!("{DIM}{}{RESET}", fit(&with(0), width))
    }
}
