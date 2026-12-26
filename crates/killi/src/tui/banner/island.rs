use super::{RESET, color, gradient, is_light, truecolor, width};
use crate::tui::text::SELECT;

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
    if width(word) + SHADING.len() + 3 > room {
        return format!("{SELECT} {word} {RESET}");
    }
    let phase = frame % (PLANET.len() * 2);
    let orbit = phase as f32 * std::f32::consts::PI / PLANET.len() as f32;
    let (depth, offset) = orbit.sin_cos();
    let position = 1.5 * (1.0 - offset);
    let highlight = if is_light() { 0.0 } else { 255.0 };
    let exact = truecolor();
    let mut island = format!("{SELECT} ");
    for (i, pixel) in PLANET[phase / 2].chars().enumerate() {
        let glow = (1.0 - (i as f32 - position).abs()).max(0.0) * (0.52 + 0.28 * depth);
        let (hue, base) = SHADING[i];
        let lift = base + (1.0 - base) * glow;
        let (r, g, b) = gradient(hue);
        let mix = |channel| channel + (highlight - channel) * lift;
        island.push_str(&color(mix(r), mix(g), mix(b), exact));
        island.push(pixel);
    }
    island.push_str(&format!("\x1b[39m {word} {RESET}"));
    island
}

#[cfg(test)]
mod tests {
    use super::super::tests::unstyled;
    use super::*;

    #[test]
    fn only_the_planet_moves_and_the_label_stays_whole() {
        for word in ["contrapposto", "downloading", "suggesting…", "检查"] {
            let room = width(word) + 7;
            for frame in 0..16 {
                let island = working_island(frame, word, room);
                assert_eq!(width(&island), room);
                assert!(island.starts_with(&SELECT.to_string()));
                assert_eq!(island.matches(RESET).count(), 1);
                assert!(island.ends_with(&format!("\x1b[39m {word} {RESET}")));
                let compact = working_island(frame, word, room - 1);
                assert_eq!(compact, format!("{SELECT} {word} {RESET}"));
            }
        }
    }

    #[test]
    fn the_orbit_loops_and_moves_even_without_color() {
        let frame = |i| working_island(i, "working", 80);
        assert_ne!(unstyled(&frame(0)), unstyled(&frame(4)));
        assert_eq!(frame(0), frame(16));
    }
}
