use super::{RESET, color, gradient, is_light, truecolor};
use crate::tui::text::{BOLD, SELECT, no_color};

const PULSE: [char; 16] = [
    '▁', '▁', '▂', '▂', '▃', '▄', '▅', '▅', '▄', '▃', '▂', '▂', '▃', '▃', '▂', '▁',
];

pub fn working_island(frame: usize, word: &str) -> String {
    let phase = frame % PULSE.len();
    let [a, b, c] = [0, 4, 8].map(|offset| PULSE[(phase + offset) % PULSE.len()]);
    let left = ink(0.0, 0.0);
    let right = ink(1.0, 0.0);
    let label = shimmer(frame, word);
    format!("{SELECT} {left}{a}{b}{c} {label} {right}{c}{b}{a} {RESET}")
}

pub fn word_island(frame: usize, word: &str) -> String {
    format!("{SELECT} {} {RESET}", shimmer(frame, word))
}

fn shimmer(frame: usize, word: &str) -> String {
    let span = word.chars().count().saturating_sub(1).max(1) as f32;
    let sweep = (frame % 32) as f32 / 16.0 - 0.5;
    let mut out = String::new();
    for (i, c) in word.chars().enumerate() {
        let at = i as f32 / span;
        let glow = (1.0 - (at - sweep).abs() * 3.0).max(0.0);
        if no_color() && glow > 0.6 {
            out.push_str(BOLD);
            out.push(c);
            out.push_str("\x1b[22m");
        } else {
            out.push_str(&ink(at, 0.22 + 0.35 * glow * glow));
            out.push(c);
        }
    }
    out
}

fn ink(at: f32, lift: f32) -> String {
    let (r, g, b) = gradient(at);
    let highlight = if is_light() { 0.0 } else { 255.0 };
    let mix = |channel| channel + (highlight - channel) * lift;
    color(mix(r), mix(g), mix(b), truecolor())
}

#[cfg(test)]
mod tests {
    use super::super::{tests::unstyled, width};
    use super::*;

    #[test]
    fn waves_mirror_each_other_without_moving_or_hiding_the_label() {
        for word in ["contrapposto", "downloading", "检查"] {
            for frame in 0..64 {
                let island = working_island(frame, word);
                assert_eq!(width(&island), width(word) + 10);
                assert!(island.starts_with(&SELECT.to_string()));
                assert_eq!(island.matches(RESET).count(), 1);
                assert!(island.ends_with(RESET));
                let plain = unstyled(&island);
                let (left, right) = plain.split_once(word).unwrap();
                assert_eq!(left, right.chars().rev().collect::<String>());
                assert!(left.starts_with(' ') && left.ends_with(' '));
                assert_eq!(left.trim().chars().filter(|c| PULSE.contains(c)).count(), 3);
            }
        }
    }

    #[test]
    fn the_pulse_and_shimmer_loop_and_the_prompt_only_gets_the_word() {
        let frame = |i| working_island(i, "working");
        assert_ne!(unstyled(&frame(0)), unstyled(&frame(4)));
        assert_eq!(frame(0), frame(32));
        assert_ne!(
            crate::tui::text::plain(&word_island(0, "suggesting…")),
            crate::tui::text::plain(&word_island(16, "suggesting…"))
        );
        assert_eq!(unstyled(&word_island(0, "suggesting…")), " suggesting… ");
    }
}
