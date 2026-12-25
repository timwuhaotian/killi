use super::*;

const ADVICE_ROWS: usize = 5;

fn framed(plain: &str, styled: &str, right: &str, width: usize) -> String {
    let fill = width.saturating_sub(text::width(plain) + text::width(right));
    format!("{EFFORT}{styled}{}{right}{RESET}", "─".repeat(fill))
}

fn advice_rows(
    alias: &str,
    stage: &str,
    body: &str,
    width: usize,
    fold: &Fold,
    clickable: bool,
    took: Option<Duration>,
) -> Vec<String> {
    let inner = width.saturating_sub(4).max(8);
    let mut markdown = Markdown::new(inner);
    let mut rows: Vec<String> = Vec::new();
    for line in body.lines() {
        rows.extend(markdown.line(line));
    }
    rows.extend(markdown.finish());
    let mut body_rows: Vec<String> = Vec::new();
    for row in &rows {
        for piece in wrap_words(row, inner, 0) {
            let pad = inner.saturating_sub(text::width(&piece));
            body_rows.push(format!(
                "{EFFORT}│{RESET} {piece}{} {EFFORT}│{RESET}",
                " ".repeat(pad)
            ));
        }
    }
    let hidden = body_rows.len().saturating_sub(ADVICE_ROWS);
    fold.collapsible.set(hidden > 0);
    let shown = if fold.expanded.get() {
        body_rows.len()
    } else {
        body_rows.len().min(ADVICE_ROWS)
    };
    let full = format!("╭─ ◆ Advisor · {alias} ── {stage} ");
    let (head, styled) = if text::width(&full) < width {
        (
            full,
            format!("╭─ {BOLD}◆ Advisor · {alias}{RESET}{EFFORT} ── {stage} "),
        )
    } else {
        let short = fit("╭─ ◆ Advisor ─ ", width.saturating_sub(1));
        (short.clone(), short)
    };
    let mut out = vec![framed(&head, &styled, "╮", width)];
    out.extend(body_rows.into_iter().take(shown));
    let footer = if hidden == 0 {
        String::new()
    } else if fold.expanded.get() {
        "▾ 收起".to_string()
    } else if clickable {
        format!("▸ 展开剩余 {hidden} 行")
    } else {
        format!("▸ 剩余 {hidden} 行 · Ctrl+O 查看全文")
    };
    let right = took.filter(|took| took.as_secs() >= 1).map_or_else(
        || "─╯".to_string(),
        |took| format!(" {} ─╯", precise_clock(took)),
    );
    let footer = fit(&footer, width.saturating_sub(text::width(&right) + 4));
    let left = if footer.is_empty() {
        "╰─".to_string()
    } else {
        format!("╰─ {footer} ")
    };
    out.push(framed(&left, &left, &right, width));
    out
}

impl App {
    pub(super) fn advisor_pick(&mut self, agent: &mut Agent, session: &mut Setup, alias: &str) {
        let path = crate::config::killi_home().join("config.toml");
        if alias.is_empty() || matches!(alias, "none" | "off" | "clear") {
            if let Err(e) = crate::config::set_advisor_model(&path, None) {
                return self.error_from("/advisor", &e);
            }
            agent.clear_advisor();
            session.set_advisor_model(None);
            return self.notice("No advisor, here or in new sessions.");
        }
        if !session.config().model_allowed(alias) {
            return self.notice(&format!(
                "`{alias}` is hidden by [models_filter.<provider>]."
            ));
        }
        let client = match session
            .config()
            .resolve_for(Some(alias), crate::config::Surface::Advisor)
            .and_then(|model| Client::for_surface(model, crate::config::Surface::Advisor))
        {
            Ok(client) => client,
            Err(e) => return self.error_report(&e),
        };
        if let Err(e) = crate::config::set_advisor_model(&path, Some(alias)) {
            return self.error_from("/advisor", &e);
        }
        session.set_advisor_model(Some(alias));
        let same = if alias == agent.model_alias() {
            " It is also this session's model; a stronger one gives better advice.".to_string()
        } else {
            String::new()
        };
        if agent.has_advisor_tool() {
            agent.set_advisor(client);
            self.notice(&format!(
                "Advisor {alias}, here and in every new session: {} can ask it for advice when it needs a second opinion.{same}",
                agent.model_alias()
            ));
        } else {
            self.notice(&format!(
                "Advisor {alias} for every new session. This one started without the advisor tool and its tools can't change mid-session, so /new starts one that has it.{same}"
            ));
        }
    }

    pub(super) fn advice_block(
        &mut self,
        alias: &str,
        stage: &str,
        text: &str,
        took: Option<Duration>,
    ) {
        self.flush_partial();
        self.end_thinking();
        self.begin(Kind::Note);
        let alias = text::sanitize_row(alias).into_owned();
        let stage = text::sanitize_row(stage).into_owned();
        let body = text::sanitize(text).into_owned();
        let fold = Rc::new(Fold::default());
        let clickable = self.fullscreen;
        let render = {
            let (alias, stage, body) = (alias.clone(), stage.clone(), body.clone());
            let fold = fold.clone();
            move |width: usize| advice_rows(&alias, &stage, &body, width, &fold, clickable, took)
        };
        if self.fullscreen {
            self.release_prompt();
            self.last_blank = false;
            self.history.push_folded(Line::block(render), Some(fold));
        } else {
            self.emit(Line::block(render));
        }
        self.push_detail(format!("advisor · {stage}"), body);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn every_row_of_a_block_fits_the_width_it_is_drawn_at() {
        let body = (1..=12)
            .map(|n| format!("- 第 {n} 行：核对缓存计费与统计口径是否一致"))
            .collect::<Vec<_>>()
            .join("\n");
        for width in [20, 40, 60, 80, 118] {
            for expanded in [false, true] {
                for clickable in [false, true] {
                    let fold = Fold {
                        expanded: Cell::new(expanded),
                        collapsible: Cell::new(false),
                    };
                    let rows = advice_rows(
                        "chatgpt/gpt-6.3-astra",
                        "Review",
                        &body,
                        width,
                        &fold,
                        clickable,
                        Some(Duration::from_secs(11)),
                    );
                    for row in &rows {
                        assert!(text::width(row) <= width, "{width}: {row:?}");
                    }
                    assert!(fold.collapsible.get(), "{width}: the long advice folds");
                }
            }
        }
    }

    #[test]
    fn a_short_advice_is_not_collapsible() {
        let fold = Fold::default();
        advice_rows("strong", "Plan", "one\ntwo", 80, &fold, true, None);
        assert!(!fold.collapsible.get());
    }
}
