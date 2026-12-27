use std::time::Duration;

use super::{RESET, color, gradient, highlight, is_light, truecolor, width};
use crate::tui::text::{BOLD, SELECT, no_color};

const TICK_MS: u64 = 100;
const SWEEP_FRAMES: usize = (highlight::DURATION.as_millis() as u64).div_ceil(TICK_MS) as usize;

const PLANET: [&str; 8] = [
    "⣠⢾⡷⠋",
    "⣀⣾⡷⠋",
    "⣠⣺⡷⠋",
    "⣠⣞⡷⠋",
    "⣠⢾⡵⠋",
    "⣠⢾⡧⠋",
    "⣠⢾⣷⠉",
    "⣠⢾⣷⠋",
];

const SHADING: [(f32, f32); 4] = [(0.45, 0.1), (0.0, 0.38), (0.8, 0.0), (1.0, 0.14)];

pub fn working_island(frame: usize, word: &str, room: usize) -> String {
    let light = if is_light() { 0.0 } else { 255.0 };
    let exact = truecolor();
    let mono = no_color();
    let ink = |hue, lift: f32| {
        let (r, g, b) = gradient(hue);
        let mix = |channel| channel + (light - channel) * lift;
        color(mix(r), mix(g), mix(b), exact)
    };
    let elapsed = Duration::from_millis((frame % SWEEP_FRAMES) as u64 * TICK_MS);
    let count = word.chars().count();
    let span = count.saturating_sub(1).max(1) as f32;
    let glows: Vec<f32> = (0..count)
        .map(|i| highlight::strength(i, count, elapsed))
        .collect();
    let has_planet = width(word) + SHADING.len() + 3 <= room;
    let sparkle = has_planet && glows.iter().any(|glow| *glow > 0.55);
    let mut island = format!("{SELECT} ");
    if has_planet {
        let phase = frame % (PLANET.len() * 2);
        let orbit = phase as f32 * std::f32::consts::PI / PLANET.len() as f32;
        let (depth, offset) = orbit.sin_cos();
        let position = 1.5 * (1.0 - offset);
        for (i, pixel) in PLANET[phase / 2].chars().enumerate() {
            if sparkle && (i == 0 || i == 3) {
                island.push_str(BOLD);
                island.push_str(&ink(i as f32 / 3.0, 1.0));
                island.push('✦');
                island.push_str("\x1b[22m");
                continue;
            }
            let glow = (1.0 - (i as f32 - position).abs()).max(0.0) * (0.52 + 0.28 * depth);
            let (hue, base) = SHADING[i];
            island.push_str(&ink(hue, base + (1.0 - base) * glow));
            island.push(pixel);
        }
        island.push(' ');
    }
    for (i, letter) in word.chars().enumerate() {
        let glow = glows[i];
        if !mono {
            island.push_str(&ink(i as f32 / span, 0.22 + 0.78 * glow));
        }
        if glow > 0.4 {
            island.push_str(BOLD);
            island.push(letter);
            island.push_str("\x1b[22m");
        } else {
            island.push(letter);
        }
    }
    island.push(' ');
    island.push_str(RESET);
    island
}

#[cfg(test)]
mod tests {
    use super::super::tests::unstyled;
    use super::*;

    #[test]
    fn the_sweep_keeps_the_same_label_with_or_without_the_planet() {
        for word in ["contrapposto", "downloading", "suggesting…", "检查"] {
            let room = width(word) + 7;
            for frame in 0..SWEEP_FRAMES {
                let island = working_island(frame, word, room);
                assert_eq!(width(&island), room);
                assert!(island.starts_with(&SELECT.to_string()));
                assert_eq!(island.matches(RESET).count(), 1);
                let compact = working_island(frame, word, room - 1);
                assert_eq!(unstyled(&compact), format!(" {word} "));
                assert!(compact.ends_with(RESET));
                assert!(island.ends_with(compact.strip_prefix(&SELECT.to_string()).unwrap()));
            }
        }
    }

    #[test]
    fn the_banner_highlight_crosses_the_word_and_repeats() {
        let label = |i| working_island(i, "chiaroscuro", 13);
        let still = label(0);
        let left = label(6);
        let right = label(18);
        let first = |s: &str| s.split_once('c').unwrap().0.to_owned();
        let last = |s: &str| s.rsplit_once('r').unwrap().1.to_owned();
        assert_ne!(first(&left), first(&still));
        assert_eq!(last(&left), last(&still));
        assert_eq!(first(&right), first(&still));
        assert_ne!(last(&right), last(&still));
        assert_eq!(still, label(SWEEP_FRAMES));
        assert_eq!(left, label(SWEEP_FRAMES + 6));
    }

    #[test]
    fn the_peak_highlight_sparkles_without_changing_the_layout() {
        let word = "suggesting";
        let room = width(word) + 7;
        let peak = (0..SWEEP_FRAMES)
            .map(|frame| working_island(frame, word, room))
            .find(|island| island.contains('✦'))
            .expect("the highlight sparkles");
        assert_eq!(width(&peak), room);
        assert!(!working_island(0, word, room - 1).contains('✦'));
    }

    #[test]
    fn the_orbit_loops_and_moves_even_without_color() {
        let frame = |i| working_island(i, "working", 80);
        assert_ne!(unstyled(&frame(0)), unstyled(&frame(4)));
        assert_eq!(working_island(0, "", 80), working_island(16, "", 80));
    }
}
