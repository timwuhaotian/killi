use super::super::text::ITALIC;
use super::super::*;

const MAXIMS: [&str; 24] = [
    "Even Saturn took time.",
    "Measure twice, cut once.",
    "Less, but better.",
    "Name it well.",
    "Small steps, long roads.",
    "Slow is smooth.",
    "Trust, then test.",
    "Rest your eyes a while.",
    "Simple takes longer.",
    "Ask a smaller question.",
    "Leave it tidier.",
    "Rings are made of dust.",
    "First, make it true.",
    "Good tools stay quiet.",
    "One thing at a time.",
    "Sip some water.",
    "Read it once more.",
    "Edges hold the truth.",
    "Delete with joy.",
    "Proof over promise.",
    "Patience has a shape.",
    "Drop your shoulders.",
    "Done beats perfect.",
    "Look where it's quiet.",
];

const GLOSSES: [(&str, &str); 4] = [
    ("chiaroscuro", "Light, shaped by shadow."),
    ("contrapposto", "Weight on one foot."),
    ("illuminating", "Gold in the margins."),
    ("perspective", "Far things, drawn small."),
];

const QUIET_FRAMES: usize = 15;
const SHOWN_FRAMES: usize = 100;
const PERIOD_FRAMES: usize = QUIET_FRAMES + SHOWN_FRAMES;
const LETTERS_PER_FRAME: usize = 2;
const SOFT_LETTERS: usize = 5;
const LEAVING_FRAMES: usize = 4;
const GAP: &str = "   ";

#[derive(Default)]
pub(in crate::tui) struct Wait {
    action: &'static str,
    from: usize,
    since: usize,
    frame: usize,
    next: usize,
}

impl Wait {
    pub(in crate::tui) fn starting_at(next: usize) -> Self {
        Self {
            next,
            ..Self::default()
        }
    }

    pub(in crate::tui) fn follow(&mut self, action: &'static str, frame: usize) -> banner::Beat {
        if frame < self.frame {
            self.next += (self.frame + SHOWN_FRAMES) / PERIOD_FRAMES;
            self.action = "";
        }
        if self.action != action {
            self.from = text::width(self.action);
            self.since = frame;
            self.action = action;
        }
        self.frame = frame;
        banner::Beat {
            frame,
            shift: Some(banner::Shift {
                from: self.from,
                age: frame - self.since,
            }),
        }
    }

    pub(in crate::tui) fn beside(&self, row: String, width: usize) -> String {
        let Some(shown) = (self.frame % PERIOD_FRAMES).checked_sub(QUIET_FRAMES) else {
            return row;
        };
        let gloss = GLOSSES.iter().find(|(word, _)| *word == self.action);
        let text = gloss.map_or_else(
            || MAXIMS[(self.next + self.frame / PERIOD_FRAMES) % MAXIMS.len()],
            |(_, gloss)| gloss,
        );
        let fits = |row: &str| text::width(row) + GAP.len() + text.len() <= width;
        let hint = format!(" {DIM}to interrupt{RESET}");
        let kept = match row.strip_suffix(&hint) {
            _ if fits(&row) => &row,
            Some(short) if fits(short) => short,
            _ => return row,
        };
        format!("{kept}{GAP}{}", written(text, shown))
    }
}

fn written(text: &str, shown: usize) -> String {
    let reached = (shown + 1) * LETTERS_PER_FRAME;
    let settled = if shown + LEAVING_FRAMES >= SHOWN_FRAMES {
        0
    } else {
        reached.saturating_sub(SOFT_LETTERS).min(text.len())
    };
    let (firm, rest) = text.split_at(settled);
    let soft = &rest[..rest.len().min(reached - settled)];
    format!("{ITALIC}{FIN}{firm}{RESET}{ITALIC}{FAINT}{soft}{RESET}")
}

#[cfg(test)]
mod tests {
    use super::super::super::tests::unstyled;
    use super::*;

    fn shown(wait: &mut Wait, action: &'static str, frame: usize) -> String {
        wait.follow(action, frame);
        unstyled(&wait.beside("row".into(), 80))
    }

    #[test]
    fn a_turn_keeps_its_maxim_across_actions_then_moves_to_the_next() {
        let mut wait = Wait::starting_at(0);
        let whole = |i: usize| format!("row   {}", MAXIMS[i]);
        assert_eq!(shown(&mut wait, "working", QUIET_FRAMES - 1), "row");
        assert_eq!(shown(&mut wait, "working", QUIET_FRAMES), "row   Ev");
        assert_eq!(shown(&mut wait, "working", 60), whole(0));
        assert_eq!(shown(&mut wait, "writing", 61), whole(0));
        assert_eq!(shown(&mut wait, "writing", PERIOD_FRAMES), "row");
        assert_eq!(shown(&mut wait, "working", PERIOD_FRAMES + 60), whole(1));
        assert_eq!(shown(&mut wait, "working", 0), "row", "a new turn");
        assert_eq!(shown(&mut wait, "working", 60), whole(2), "none repeats");
    }

    #[test]
    fn quick_turns_do_not_use_up_maxims() {
        let mut wait = Wait::starting_at(3);
        for _ in 0..5 {
            shown(&mut wait, "working", 0);
            shown(&mut wait, "working", QUIET_FRAMES - 1);
        }
        shown(&mut wait, "working", 0);
        assert_eq!(wait.next, 3);
    }

    #[test]
    fn the_island_opens_with_a_turn_and_morphs_between_actions() {
        let mut wait = Wait::default();
        let mut shift = |action, frame| {
            let shift = wait.follow(action, frame).shift.unwrap();
            (shift.from, shift.age)
        };
        assert_eq!(shift("contrapposto", 0), (0, 0));
        assert_eq!(shift("working", 9), (12, 0));
        assert_eq!(shift("working", 11), (12, 2));
        assert_eq!(shift("working", 0), (0, 0), "a new turn opens again");
    }

    #[test]
    fn every_snapshot_word_has_a_gloss_and_every_line_is_short() {
        for (word, gloss) in GLOSSES {
            let row = shown(&mut Wait::default(), word, 60);
            assert_eq!(row, format!("row   {gloss}"));
        }
        for seq in 0..4 {
            let word = snapshot_word(seq, 0);
            assert!(GLOSSES.iter().any(|(known, _)| *known == word), "{word}");
        }
        for line in MAXIMS.iter().chain(GLOSSES.iter().map(|(_, gloss)| gloss)) {
            assert!(line.is_ascii() && line.len() <= 25, "{line}");
        }
    }

    #[test]
    fn a_narrow_row_gives_up_its_hint_words_before_the_maxim() {
        let mut wait = Wait::starting_at(0);
        wait.follow("writing", 60);
        let row = format!("{LAGOON}Esc{RESET} {DIM}to interrupt{RESET}");
        let at = |width| unstyled(&wait.beside(row.clone(), width));
        let maxim = MAXIMS[0];
        assert_eq!(at(80), format!("Esc to interrupt   {maxim}"));
        let short = format!("Esc   {maxim}");
        assert_eq!(at(short.len()), short);
        assert_eq!(at(short.len() - 1), "Esc to interrupt");
    }
}
