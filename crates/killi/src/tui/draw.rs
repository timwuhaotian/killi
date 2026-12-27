use super::*;

pub(super) fn screen_rows(line: &str, width: usize) -> usize {
    line.split('\n')
        .map(|part| text::width(part).max(1).div_ceil(width.max(1)))
        .sum()
}

impl App {
    pub(super) fn commit_wrapped(&mut self, line: String) {
        let indent = text::hanging_indent(&line);
        self.emit(Line::Words(line, indent));
    }

    pub(super) fn commit_parts(&mut self, parts: Vec<Part>) {
        for part in parts {
            match part {
                Part::Row(row) => self.commit_wrapped(row),
                Part::Code(row) => {
                    if self.fullscreen {
                        self.emit(Line::block(move |_| vec![row.clone()]));
                    } else {
                        self.commit(row);
                    }
                }
                Part::Table(rows) => self.emit(Line::block(move |width| {
                    text::render_table(&rows, width)
                        .into_iter()
                        .flat_map(|row| wrap_words(&row, width, text::hanging_indent(&row)))
                        .collect()
                })),
            }
        }
    }

    pub(super) fn commit(&mut self, line: String) {
        self.release_prompt();
        let blank = line.is_empty();
        if blank && self.last_blank {
            return;
        }
        self.last_blank = blank;
        if self.fullscreen {
            self.history.push(Line::Row(line));
        } else {
            self.pending.push(line);
        }
    }

    pub(super) fn emit(&mut self, entry: Line) {
        self.release_prompt();
        if self.fullscreen {
            self.last_blank = false;
            self.history.push(entry);
            return;
        }
        for row in entry.render(self.width) {
            self.commit(row);
        }
    }

    pub(super) fn begin(&mut self, kind: Kind) {
        if self.last_kind != kind {
            self.commit(String::new());
        }
        self.last_kind = kind;
    }

    pub(super) fn notice(&mut self, text: &str) {
        self.begin(Kind::Note);
        self.commit(format!("{DIM}{}{RESET}", text::sanitize(text)));
    }

    pub(super) fn onboarding(&mut self) {
        self.begin(Kind::Note);
        let rows = [
            format!(
                "{LAGOON}✻{RESET} {BOLD}No provider yet{RESET} {DIM}· nothing is configured{RESET}"
            ),
            format!(
                "  {LAGOON}→{RESET} {BOLD}/provider{RESET}   {DIM}add a provider and its key{RESET}"
            ),
            format!(
                "  {LAGOON}→{RESET} {BOLD}/model{RESET}      {DIM}pick a model it added{RESET}"
            ),
            format!(
                "  {LAGOON}→{RESET} {BOLD}killi login{RESET} {DIM}sign in to a subscription{RESET}"
            ),
        ];
        for row in rows {
            self.commit(fit(&row, self.width));
        }
    }

    pub(super) fn error(&mut self, text: &str) {
        self.begin(Kind::Note);
        let why = gist(text);
        self.commit(format!("{DANGER}✗ Error:{RESET} {}", text::sanitize(&why)));
        if let Some(hint) = error_hint(&anyhow::anyhow!("{why}")) {
            self.commit(format!("{DIM}{hint}{RESET}"));
        }
    }

    pub(super) fn error_report(&mut self, error: &anyhow::Error) {
        self.error_from("", error);
    }

    pub(super) fn error_from(&mut self, context: &str, error: &anyhow::Error) {
        let why = gist(&format!("{error:#}"));
        let what = if context.is_empty() {
            why
        } else {
            format!("{context}: {why}")
        };
        self.begin(Kind::Note);
        self.commit(format!("{DANGER}✗ Error:{RESET} {}", text::sanitize(&what)));
        if let Some(hint) = error_hint(error) {
            self.commit(format!("{DIM}{hint}{RESET}"));
        }
    }

    pub(super) fn pending_rows(&self) -> usize {
        self.pending
            .iter()
            .map(|line| screen_rows(line, self.width))
            .sum()
    }

    fn sync_title(&self) {
        let folder = self
            .cwd
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let state = if self.busy.is_some() {
            "working"
        } else {
            "idle"
        };
        let model = self.status.model.trim();
        let title = match (folder.as_str(), model) {
            ("", "") => format!("killi · {state}"),
            ("", _) => format!("killi · {model} · {state}"),
            (_, "") => format!("killi · {folder} · {state}"),
            _ => format!("killi · {folder} · {model} · {state}"),
        };
        start::set_title(&title);
    }

    pub(super) fn draw(&mut self) -> Result<()> {
        self.sync_skydive();
        self.sync_title();
        self.sync_files();
        if self.fullscreen {
            return self.draw_screen();
        }
        if RESUMED.swap(false, Ordering::Relaxed) {
            self.cursor_row = 0;
            self.shown.clear();
        }
        let committed = self.pending_rows();
        let (rows, cursor_row, cursor_col) = self.live();
        start::mark_mouse(self.mark_drawn);
        let rows: Vec<String> = rows
            .iter()
            .map(|row| text::plain(row).into_owned())
            .collect();
        let changed = self
            .pending
            .is_empty()
            .then(|| changed_rows(&self.shown, &rows))
            .flatten();
        if changed.as_ref().is_some_and(|changed| changed.is_empty())
            && cursor_row == self.cursor_row
            && cursor_col == self.shown_col
        {
            return Ok(());
        }
        let mut frame: Vec<u8> = Vec::new();
        queue!(frame, BeginSynchronizedUpdate, Hide)?;
        match changed {
            Some(changed) => {
                let mut at = self.cursor_row;
                for i in changed {
                    move_rows(&mut frame, at, i)?;
                    queue!(frame, MoveToColumn(0), Clear(ClearType::CurrentLine))?;
                    write!(frame, "{}{RESET}", rows[i])?;
                    at = i;
                }
                move_rows(&mut frame, at, cursor_row)?;
            }
            None => {
                if self.cursor_row > 0 {
                    queue!(frame, MoveUp(self.cursor_row as u16))?;
                }
                queue!(frame, MoveToColumn(0), Clear(ClearType::FromCursorDown))?;
                for line in self.pending.drain(..) {
                    write!(frame, "{}{RESET}\r\n", text::plain(&line))?;
                    if let Some(since) = &mut self.since_banner {
                        since.rows += screen_rows(&line, self.width);
                        since.lines.push(line);
                    }
                }
                write!(frame, "{}", rows.join("\r\n"))?;
                move_rows(&mut frame, rows.len().saturating_sub(1), cursor_row)?;
            }
        }
        if self
            .since_banner
            .as_ref()
            .is_some_and(|since| since.rows + rows.len() > self.height)
        {
            self.since_banner = None;
        }
        queue!(
            frame,
            MoveToColumn(cursor_col as u16),
            Show,
            EndSynchronizedUpdate
        )?;
        if !cfg!(test) {
            self.out.write_all(&frame)?;
            self.out.flush()?;
        }
        self.content_rows =
            (self.content_rows + committed).min(self.height.saturating_sub(rows.len()));
        self.shown = rows;
        self.shown_col = cursor_col;
        self.cursor_row = cursor_row;
        CURSOR_ROW.store(cursor_row, Ordering::Relaxed);
        Ok(())
    }

    fn draw_screen(&mut self) -> Result<()> {
        if RESUMED.swap(false, Ordering::Relaxed) {
            self.shown.clear();
        }
        self.forget_stale();
        let (live, cursor_row, cursor_col) = self.live();
        let cut = live.len().saturating_sub(self.height);
        let todo_rows = self
            .todo_rows
            .and_then(|(first, last)| Some((first.saturating_sub(cut), last.checked_sub(cut)?)));
        let (live, cursor_row) = (&live[cut..], cursor_row.saturating_sub(cut));
        let area = self.height - live.len();
        self.todo_rows = todo_rows.map(|(first, last)| (area + first, area + last));
        let scrolled = self.history.below(area) > 0 && area > 1;
        let view = area - usize::from(scrolled);
        let mut rows = self.view_lines(view);
        rows.resize(view, String::new());
        if scrolled {
            let below = self.history.below(view);
            let plural = if below == 1 { "" } else { "s" };
            rows.push(fit(
                &format!(
                    "  {FAINT}↓ {below} row{plural} below · PageDown scrolls, typing returns{RESET}"
                ),
                self.width,
            ));
        }
        self.view_rows = view;
        self.input_rows = self.input_rows.placed(rows.len(), cut);
        if let Some(place) = self.mark_rect.as_mut() {
            if place.row < cut {
                self.mark_rect = None;
            } else {
                place.row = rows.len() + place.row - cut;
            }
        }
        let cursor_row = rows.len() + cursor_row;
        rows.extend(live.iter().map(|row| text::plain(row).into_owned()));
        let whole = self.shown.len() != rows.len();
        if !whole
            && self.shown == rows
            && cursor_row == self.cursor_row
            && cursor_col == self.shown_col
        {
            return Ok(());
        }
        let mut frame: Vec<u8> = Vec::new();
        queue!(frame, BeginSynchronizedUpdate, Hide)?;
        if whole {
            queue!(frame, Clear(ClearType::All))?;
        }
        for (i, row) in rows.iter().enumerate() {
            if whole && row.is_empty() || !whole && self.shown[i] == *row {
                continue;
            }
            queue!(frame, MoveTo(0, i as u16), Clear(ClearType::CurrentLine))?;
            write!(frame, "{row}{RESET}")?;
        }
        queue!(
            frame,
            MoveTo(cursor_col as u16, cursor_row as u16),
            Show,
            EndSynchronizedUpdate
        )?;
        if !cfg!(test) {
            self.out.write_all(&frame)?;
            self.out.flush()?;
        }
        self.shown = rows;
        self.shown_col = cursor_col;
        self.cursor_row = cursor_row;
        Ok(())
    }
}
