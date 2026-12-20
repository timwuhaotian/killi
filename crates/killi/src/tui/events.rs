use super::*;

/// How the rows of subagents outside a swarm panel are found again: their label and the
/// call's id, since two subagents' providers can hand out the same id.
fn sub_key(label: &str, id: &str) -> String {
    format!("{label}\0{id}")
}

impl App {
    pub(super) fn on_agent(&mut self, event: Event) {
        if !matches!(event, Event::Retry { .. } | Event::Sub { .. }) {
            self.retry = None;
        }
        match event {
            Event::Text(text) => {
                if self.busy.is_some() {
                    self.streamed_bytes += text.len() as u64;
                }
                let text = if self.last_kind == Kind::Text {
                    text.as_str()
                } else {
                    text.trim_start()
                };
                if text.is_empty() {
                    return;
                }
                self.end_thinking();
                self.begin(Kind::Text);
                self.partial.push_str(&self.stream.push(text));
                while let Some(end) = self.partial.find('\n') {
                    let line: String = self.partial.drain(..=end).collect();
                    let line = line.trim_end_matches('\n');
                    if line.trim().is_empty() {
                        let table = self.markdown.finish_parts();
                        self.commit_parts(table);
                        self.held_blank = true;
                        self.release_asides(false);
                        continue;
                    }
                    if std::mem::take(&mut self.held_blank) {
                        self.commit(String::new());
                    }
                    let styled = self.markdown.parts(line);
                    self.commit_parts(styled);
                }
            }
            Event::Reasoning(delta) => {
                if self.busy.is_some() {
                    self.streamed_bytes += delta.len() as u64;
                }
                let clean = self.reasoning.push(&delta);
                match &mut self.thinking {
                    Some((_, buffer)) => buffer.push_str(&clean),
                    None => self.thinking = Some((Instant::now(), clean)),
                }
            }
            Event::Retry {
                attempt,
                wait,
                reason,
            } => {
                self.retry = Some((attempt, Instant::now() + wait));
                // The discarded partial streams again on the retry; don't count it twice.
                self.streamed_bytes = 0;
                let discarded = self.flush_partial();
                self.thinking = None;
                let _ = self.reasoning.finish();
                if discarded {
                    self.notice("the partial reply above was discarded; retrying …");
                }
                let line = format!(
                    "{WARN}⚠ retry {attempt} in {}:{RESET}{DIM} {}{RESET}",
                    clock(wait),
                    text::sanitize_row(&gist(&reason))
                );
                self.begin(Kind::Tool);
                self.emit(Line::Fit(line));
            }
            // A retry's discard without its countdown: what streamed stays on screen, marked
            // as not the answer, and isn't counted again.
            Event::Discard { reason } => {
                self.streamed_bytes = 0;
                self.flush_partial();
                self.thinking = None;
                let _ = self.reasoning.finish();
                self.notice(&format!("the partial reply was discarded; {reason}"));
            }
            Event::ToolStart { id, name, summary } => {
                let summary = text::sanitize_row(&summary).into_owned();
                if summary == "later" || summary.starts_with("later ") {
                    self.later_noted = true;
                }
                self.flush_partial();
                self.end_thinking();
                self.begin(Kind::Tool);
                self.running.push(Running {
                    id,
                    icon: tool_icon(&name),
                    summary,
                    label: None,
                    started: Instant::now(),
                });
            }
            Event::ToolEnd {
                id,
                is_error,
                brief,
                display,
                output,
            } => {
                if self.swarm.as_ref().is_some_and(|s| s.id == id) {
                    self.swarm = None;
                    self.swarm_send_armed = false;
                }
                let running = self.take_running(&id);
                let elapsed = running.as_ref().map(|r| r.started.elapsed());
                let icon = running.as_ref().map_or("◇", |r| r.icon);
                let summary = running.map(|r| r.summary).unwrap_or_default();
                if is_bookkeeping(&summary, is_error) {
                    return;
                }
                let brief = text::sanitize_row(&brief);
                let output = text::sanitize(&output);
                self.tool_line(None, icon, &summary, is_error, &brief, elapsed);
                if display.is_none() && summary.starts_with("bash ") {
                    self.output_preview(&output, is_error);
                }
                if summary == "advisor"
                    && let Some(advice) = display
                {
                    self.advice_rows(&advice);
                    self.push_detail(summary, text::sanitize(&advice).into_owned());
                } else if let Some(display) = display {
                    let shown: Vec<String> = display
                        .lines()
                        .take(DIFF_ROWS)
                        .map(str::to_string)
                        .collect();
                    let path = summary
                        .split_once(' ')
                        .map_or(summary.as_str(), |(_, path)| path);
                    let lang = text::Lang::of_path(path);
                    self.emit(Line::block(move |width| diff_rows(&shown, width, lang)));
                    self.hidden_note(display.lines().count().saturating_sub(DIFF_ROWS), "more");
                    let detail = text::sanitize(&display).into_owned();
                    self.push_detail(summary, detail);
                } else {
                    self.push_detail(summary, output.into_owned());
                }
            }
            Event::ToolDelta(bytes) => {
                if self.busy.is_some() {
                    self.streamed_bytes += bytes as u64;
                }
            }
            Event::Usage(usage) => self.add_usage(&usage, true),
            Event::Todos(mut todos) => {
                todos
                    .iter_mut()
                    .for_each(|todo| todo.content = text::sanitize_row(&todo.content).into_owned());
                self.todos = todos;
                if self.todos.len() <= 8 || self.todos.iter().all(|todo| todo.status == "completed")
                {
                    self.todos_expanded = false;
                }
            }
            Event::Ask(question) => {
                self.flush_partial();
                self.end_thinking();
                self.begin(Kind::Note);
                if question.plan {
                    self.commit(format!("{BOLD}{FIN}? Plan{RESET}"));
                    let plan = text::sanitize(&question.text).into_owned();
                    self.emit(Line::block(move |width| {
                        let mut markdown = Markdown::new(width.saturating_sub(2));
                        let mut rows: Vec<String> =
                            plan.lines().flat_map(|line| markdown.line(line)).collect();
                        rows.extend(markdown.finish());
                        rows.into_iter()
                            .flat_map(|row| {
                                let row = format!("  {row}");
                                wrap_words(&row, width, text::hanging_indent(&row))
                            })
                            .collect()
                    }));
                    self.commit(String::new());
                } else {
                    let text = question.text.clone();
                    self.emit(Line::block(move |width| question_rows(&text, width)));
                }
                let asked = first_line(&question.text, 120);
                self.ask_view = None;
                self.asking = Some(Asking {
                    question,
                    selected: 0,
                    internal: false,
                    secret: false,
                });
                report(TermState::Asking, &asked);
                notify("Waiting for your answer", &asked);
            }
            Event::Notice(text) => {
                self.flush_partial();
                self.end_thinking();
                self.notice(&text);
            }
            Event::PairTurn {
                role,
                model,
                effort,
                what,
            } => {
                self.flush_partial();
                self.end_thinking();
                self.commit(String::new());
                self.begin(Kind::Note);
                let model = text::sanitize_row(&model).into_owned();
                let effort = text::sanitize_row(&effort).into_owned();
                let what = text::sanitize_row(&what).into_owned();
                self.emit(Line::block(move |width| {
                    let title = format!(
                        "{BOLD}{LAGOON}→ {}{RESET} {BOLD}· {what}{RESET}",
                        role.label()
                    );
                    let detail = format!("  {DIM}{model} ({effort}){RESET}");
                    let mut rows = wrap_words(&title, width, 2);
                    rows.extend(wrap_words(&detail, width, 2));
                    rows
                }));
            }
            Event::Swarm {
                id,
                description,
                items,
            } => {
                self.flush_partial();
                self.end_thinking();
                let description = text::sanitize_row(&description).into_owned();
                let items = items
                    .iter()
                    .map(|item| text::sanitize_row(item).into_owned())
                    .collect();
                self.swarm = Some(swarm::Swarm::new(id, description, items));
                self.swarm_send_armed = false;
            }
            // What streamed stays on screen either way; only `-p` holds a reply back.
            Event::Settled | Event::Started | Event::Finished { .. } | Event::Detached => {}
            Event::Sub { label, slot, event } => self.on_sub(label, slot, *event),
        }
    }

    pub(super) fn on_sub(&mut self, label: String, slot: Option<Slot>, event: Event) {
        // A swarm's subagents show in its panel and leave a line when they end, not a line per call.
        let member = slot
            .filter(|slot| self.swarm.as_ref().is_some_and(|s| s.id == slot.swarm))
            .map(|slot| slot.index);
        match event {
            Event::ToolStart {
                id, name, summary, ..
            } => match (member, &mut self.swarm) {
                (Some(index), Some(swarm)) => {
                    let summary = text::sanitize_row(&summary);
                    if !is_bookkeeping(&summary, false) {
                        swarm.call(index, &summary);
                    }
                }
                _ => {
                    let summary = text::sanitize_row(&summary).into_owned();
                    self.running.push(Running {
                        id: sub_key(&label, &id),
                        icon: tool_icon(&name),
                        summary,
                        label: Some(label),
                        started: Instant::now(),
                    })
                }
            },
            Event::ToolEnd {
                id,
                is_error,
                brief,
                ..
            } if member.is_none() => {
                let running = self.take_running(&sub_key(&label, &id));
                let elapsed = running.as_ref().map(|r| r.started.elapsed());
                let icon = running.as_ref().map_or("◇", |r| r.icon);
                let summary = running.map(|r| r.summary).unwrap_or_default();
                if !is_bookkeeping(&summary, is_error) {
                    self.tool_line(
                        Some(&label),
                        icon,
                        &summary,
                        is_error,
                        &text::sanitize_row(&brief),
                        elapsed,
                    );
                }
            }
            Event::Started => {
                if let (Some(index), Some(swarm)) = (member, &mut self.swarm) {
                    swarm.start(index);
                }
            }
            Event::Finished { is_error } => {
                let Some((index, swarm)) = member.zip(self.swarm.as_mut()) else {
                    return;
                };
                let Some((item, calls, took)) = swarm.finish(index, is_error) else {
                    return;
                };
                self.begin(Kind::Tool);
                self.emit(Line::block(move |width| {
                    vec![swarm::finished_row(&item, is_error, calls, took, width)]
                }));
            }
            Event::Usage(usage) => self.add_usage(&usage, false),
            Event::Notice(text) => self.notice(&format!("{label}: {text}")),
            // A swarm's panel shows what a waiting member waits on; anywhere else the retry
            // is a dim line under the subagent's label.
            Event::Retry {
                attempt,
                wait,
                reason,
            } => match member {
                Some(index) => {
                    if let Some(swarm) = &mut self.swarm {
                        swarm.retry(index, attempt, wait, &reason);
                    }
                }
                None => {
                    let line = format!(
                        "{DIM}↳ {label}: {WARN}⚠ retry {attempt} in {}{RESET}{DIM} · {}{RESET}",
                        clock(wait),
                        clip(&gist(&reason), 40)
                    );
                    self.begin(Kind::Tool);
                    self.emit(Line::Fit(line));
                }
            },
            Event::Ask(question) => {
                let _ = question.reply.send(String::new());
            }
            // It went on in the background: its calls in flight no longer end here.
            Event::Detached => self
                .running
                .retain(|r| r.label.as_deref() != Some(label.as_str())),
            _ => {}
        }
    }

    fn take_running(&mut self, id: &str) -> Option<Running> {
        let index = self.running.iter().position(|r| r.id == id)?;
        Some(self.running.remove(index))
    }

    pub(super) fn tool_line(
        &mut self,
        label: Option<&str>,
        icon: &str,
        summary: &str,
        is_error: bool,
        brief: &str,
        elapsed: Option<Duration>,
    ) {
        let (glyph, note) = if is_error {
            (
                format!("{BOLD}{DANGER}✗{RESET}"),
                format!(" {DANGER}{brief}{RESET}"),
            )
        } else if brief.is_empty() {
            (format!("{LAGOON}{icon}{RESET}"), String::new())
        } else {
            (
                format!("{LAGOON}{icon}{RESET}"),
                format!(" {DIM}· {brief}{RESET}"),
            )
        };
        let took = elapsed
            .filter(|e| e.as_secs() >= 1)
            .map(|e| format!(" {DIM}· {}{RESET}", precise_clock(e)));
        let note = format!("{note}{}", took.unwrap_or_default());
        let (label, summary) = (label.map(str::to_string), summary.to_string());
        self.begin(Kind::Tool);
        self.emit(Line::block(move |width| {
            let lead = label.as_ref().map_or(0, |l| text::width(l) + 5);
            let summary = clip(
                &tool_text(&summary),
                width.saturating_sub(lead + 2 + text::width(&note)).max(20),
            );
            let line = match &label {
                Some(label) => {
                    format!("  {DIM}↳ {label}:{RESET} {glyph} {DIM}{summary}{RESET}{note}")
                }
                None => format!("{glyph} {}{note}", tool_summary(&summary, false)),
            };
            vec![fit(&line, width)]
        }));
    }

    /// The first lines of a bash command's output under its line, or the last when it failed.
    pub(super) fn output_preview(&mut self, output: &str, is_error: bool) {
        let lines: Vec<String> = output
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with("[Command "))
            .map(|l| {
                l.chars()
                    .filter(|c| !c.is_control() || *c == '\t')
                    .collect::<String>()
                    .replace('\t', "    ")
            })
            .collect();
        if lines.is_empty() || (lines.len() == 1 && lines[0].starts_with("(no output")) {
            return;
        }
        let skipped = lines.len().saturating_sub(PREVIEW_ROWS);
        let shown = if is_error {
            &lines[skipped..]
        } else {
            &lines[..lines.len() - skipped]
        };
        for line in shown {
            self.emit(Line::Fit(format!("  {FAINT}│{RESET} {DIM}{line}{RESET}")));
        }
        self.hidden_note(skipped, if is_error { "earlier" } else { "more" });
    }

    /// The row under a call's output that says `count` lines were left out, and, the first time
    /// in a session, that Ctrl+O shows them: only the newest call's key does anything, so the
    /// rows after it would just repeat themselves.
    pub(super) fn hidden_note(&mut self, count: usize, which: &str) {
        if count == 0 {
            return;
        }
        let teach = !std::mem::replace(&mut self.ctrl_o_taught, true);
        self.commit(hidden_row(count, which, teach));
    }

    pub(super) fn push_detail(&mut self, title: String, body: String) {
        self.details.push((title, body));
        if self.details.len() > DETAIL_KEPT {
            self.details.remove(0);
        }
        self.detail_back = 0;
    }
}
