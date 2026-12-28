use super::{RESET, color, gradient, is_light, truecolor, width};
use crate::tui::text::{BOLD, SELECT};
use std::f32::consts::TAU;

const ICON_CELLS: usize = 4;
const ICON_DOTS: usize = 2 * ICON_CELLS;
const MORPH_FRAMES: usize = 5;
const STRETCH: usize = 3;

const CREST_SPACING: f32 = 18.0;
const CREST_SPEED: f32 = 0.7;
const CREST_REACH: f32 = 7.0;
const GROUND_REST: f32 = 0.2;
const GROUND_CREST: f32 = 0.6;
const GROUND_HUES: f32 = 0.5;
const BRIGHTEST_GROUND: f32 = 0.15;

type Rgb = [f32; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shift {
    pub from: usize,
    pub age: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beat {
    pub frame: usize,
    pub shift: Option<Shift>,
}

impl Beat {
    pub fn steady(frame: usize) -> Self {
        Self { frame, shift: None }
    }
}

pub fn working_island(frame: usize, word: &str, room: usize) -> String {
    island(Beat::steady(frame), word, room)
}

pub fn island(beat: Beat, word: &str, room: usize) -> String {
    let full = width(word);
    let has_icon = full + ICON_CELLS + 3 <= room;
    let around = if has_icon { ICON_CELLS + 3 } else { 2 };
    let shift = beat.shift.filter(|shift| shift.age < MORPH_FRAMES);
    let label = shift.map_or(full, |shift| {
        morphed(shift, full).min(room.saturating_sub(around).max(full))
    });
    let flare = shift.map_or(0.0, |shift| 1.0 - shift.age as f32 / MORPH_FRAMES as f32);

    let base = ground();
    let exact = truecolor();
    let mut out = format!("{SELECT}{BOLD}");
    let mut at = 0;
    let mut put = |glyph: char, cells: usize, ink: &dyn Fn(f32) -> Rgb| {
        let light = crest(at, beat.frame).max(flare);
        if let Some(base) = base {
            let [r, g, b] = lit_ground(base, at, beat.frame, light).map(|channel| channel as u8);
            out.push_str(&format!("\x1b[48;2;{r};{g};{b}m"));
        }
        let [r, g, b] = ink(light);
        out.push_str(&color(r, g, b, exact));
        out.push(glyph);
        at += cells;
    };
    put(' ', 1, &word_ink);
    if has_icon {
        let scene = Scene::of(word);
        for cell in 0..ICON_CELLS {
            let (glyph, glow) = scene.cell(cell, beat.frame);
            put(glyph, 1, &|_| icon_ink(glow));
        }
        put(' ', 1, &word_ink);
    }
    for letter in word.chars() {
        put(letter, width(letter.encode_utf8(&mut [0; 4])), &word_ink);
    }
    for _ in full..=label {
        put(' ', 1, &word_ink);
    }
    out.push_str(RESET);
    out
}

fn morphed(shift: Shift, to: usize) -> usize {
    let left = 1.0 - (shift.age + 1) as f32 / (MORPH_FRAMES + 1) as f32;
    let extra = match shift.from.checked_sub(to) {
        Some(shrink) => shrink,
        None => STRETCH.min(to - shift.from),
    };
    to + (extra as f32 * left * left).round() as usize
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Scene {
    Orbit,
    Breath,
    Wave,
    Swing,
}

impl Scene {
    fn of(word: &str) -> Self {
        match word {
            "thinking" => Self::Breath,
            "writing" => Self::Wave,
            "retrying" => Self::Swing,
            _ => Self::Orbit,
        }
    }

    fn cell(self, cell: usize, frame: usize) -> (char, f32) {
        const BITS: [[u32; 4]; 2] = [[0, 1, 2, 6], [3, 4, 5, 7]];
        let mut pattern = 0;
        let mut glow = 0.0f32;
        for (dx, column) in BITS.iter().enumerate() {
            for (y, bit) in column.iter().enumerate() {
                if let Some(light) = self.dot(2 * cell + dx, y, frame as f32) {
                    pattern |= 1 << bit;
                    glow = glow.max(light);
                }
            }
        }
        (char::from_u32(0x2800 + pattern).unwrap_or(' '), glow)
    }

    fn dot(self, x: usize, y: usize, frame: f32) -> Option<f32> {
        let across = x as f32 - (ICON_DOTS - 1) as f32 / 2.0;
        let up = 1.5 - y as f32;
        match self {
            Self::Orbit => {
                let ball = across.hypot(up) < 1.9;
                let moon = (0..3).find(|trail| {
                    let turn = (frame - *trail as f32 * 0.7) / 14.0 * TAU;
                    let (sin, cos) = turn.sin_cos();
                    let behind = sin > 0.0 && ball;
                    let near = (across - 3.5 * cos).abs() <= 0.5
                        && (up - 1.1 * sin - 0.4 * cos).abs() <= 0.5;
                    near && !behind
                });
                moon.map(|trail| 1.0 - 0.25 * trail as f32)
                    .or(ball.then_some(0.0))
            }
            Self::Breath => {
                let swell = (frame / 20.0 * TAU).sin() * 0.5 + 0.5;
                let height = 0.6 + 1.6 * swell * (1.0 - (across / 4.0).powi(2));
                let spark = (across - ((frame * 0.45) % 11.0 - 5.5)).abs() / 2.5;
                (up.abs() < height).then_some((1.0 - spark).max(0.25 * swell))
            }
            Self::Wave => {
                let phase = x as f32 * 0.75 - frame * 0.55;
                let near = (up - 1.5 * phase.sin()).abs();
                (near < 0.75).then_some((phase * 0.5).sin().powi(2))
            }
            Self::Swing => {
                let ball = 3.0 * (frame / 16.0 * TAU).sin();
                let near = (across - ball).hypot(up) < 1.2;
                near.then_some(1.0).or((y == 3).then_some(0.0))
            }
        }
    }
}

fn crest(cell: usize, frame: usize) -> f32 {
    let behind = (frame as f32 * CREST_SPEED - cell as f32).rem_euclid(CREST_SPACING);
    let near = behind.min(CREST_SPACING - behind) / CREST_REACH;
    (1.0 - near * near).max(0.0).powi(2)
}

fn lit_ground(base: Rgb, cell: usize, frame: usize, light: f32) -> Rgb {
    let drift = (cell as f32 * 0.22 - frame as f32 * 0.06).sin() * 0.5 + 0.5;
    let strength = GROUND_REST + (GROUND_CREST - GROUND_REST) * light;
    if is_light() {
        return mix(base, accent(drift * GROUND_HUES), strength * 0.55);
    }
    let lit = mix(base, accent(drift * GROUND_HUES), strength);
    let brightness = luminance(lit);
    let dim = (BRIGHTEST_GROUND / brightness.max(BRIGHTEST_GROUND)).powf(1.0 / 2.2);
    lit.map(|channel| channel * dim)
}

fn luminance(rgb: Rgb) -> f32 {
    let [r, g, b] = rgb.map(|channel| (channel / 255.0).powf(2.2));
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn word_ink(light: f32) -> Rgb {
    mix(accent(0.0), shine(), 0.72 + 0.28 * light)
}

fn icon_ink(glow: f32) -> Rgb {
    mix(accent(0.0), shine(), 0.35 + 0.65 * glow)
}

fn ground() -> Option<Rgb> {
    let code = SELECT.to_string();
    let mut channels = code
        .strip_prefix("\x1b[48;2;")?
        .strip_suffix('m')?
        .split(';')
        .map(|channel| channel.parse().ok());
    Some([channels.next()??, channels.next()??, channels.next()??])
}

fn accent(hue: f32) -> Rgb {
    let (r, g, b) = gradient(hue);
    [r, g, b]
}

fn shine() -> Rgb {
    if is_light() { [0.0; 3] } else { [255.0; 3] }
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

#[cfg(test)]
mod tests {
    use super::super::tests::unstyled;
    use super::*;

    fn shifting(from: usize, age: usize, word: &str, room: usize) -> String {
        let shift = Some(Shift { from, age });
        island(Beat { frame: age, shift }, word, room)
    }

    #[test]
    fn the_island_keeps_its_label_with_or_without_the_icon() {
        for word in ["contrapposto", "downloading", "suggesting…", "检查"] {
            let room = width(word) + 7;
            for frame in 0..60 {
                let whole = working_island(frame, word, room);
                assert_eq!(width(&whole), room);
                assert!(whole.starts_with(&SELECT.to_string()));
                assert_eq!(whole.matches(RESET).count(), 1);
                let compact = working_island(frame, word, room - 1);
                assert_eq!(unstyled(&compact), format!(" {word} "));
                assert!(unstyled(&whole).ends_with(&format!(" {word} ")));
            }
        }
    }

    #[test]
    fn a_new_action_morphs_the_island_to_its_width() {
        let widths = |from, word| -> Vec<usize> {
            (0..=MORPH_FRAMES)
                .map(|age| width(&shifting(from, age, word, 80)))
                .collect()
        };
        let shrinking = widths(12, "working");
        assert!(shrinking.is_sorted_by(|a, b| a >= b), "{shrinking:?}");
        assert!(shrinking[0] > 14 && shrinking[MORPH_FRAMES] == 14);
        let opening = widths(0, "contrapposto");
        assert!(opening.is_sorted_by(|a, b| a >= b), "{opening:?}");
        assert!(opening[0] > 19 && opening[MORPH_FRAMES] == 19);
        for age in 0..MORPH_FRAMES {
            let shown = unstyled(&shifting(0, age, "contrapposto", 80));
            assert!(shown.contains(" contrapposto "), "never cut: {shown}");
        }
        for room in 9..30 {
            for age in 0..MORPH_FRAMES {
                assert!(width(&shifting(12, age, "working", room)) <= room, "{room}");
            }
        }
    }

    #[test]
    fn each_action_has_its_own_moving_icon() {
        let icon = |word: &str, frame| -> String {
            unstyled(&working_island(frame, word, 80))
                .chars()
                .skip(1)
                .take(ICON_CELLS)
                .collect()
        };
        let words = ["working", "thinking", "writing", "retrying"];
        for (i, word) in words.iter().enumerate() {
            assert_ne!(icon(word, 0), icon(word, 6), "{word} moves without color");
            for other in &words[..i] {
                assert_ne!(icon(word, 3), icon(other, 3), "{word} and {other}");
            }
        }
    }

    #[test]
    fn the_label_stays_readable_on_every_ground() {
        for frame in 0..200 {
            for cell in 0..20 {
                for light in [0.0, 0.5, 1.0] {
                    let base = ground().unwrap_or([22.0, 29.0, 34.0]);
                    let under = luminance(lit_ground(base, cell, frame, light));
                    let over = luminance(word_ink(light));
                    let (low, high) = (under.min(over), under.max(over));
                    assert!((high + 0.05) / (low + 0.05) >= 4.0, "{under} {over}");
                }
            }
        }
    }
}
