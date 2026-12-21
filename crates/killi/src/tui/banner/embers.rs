use std::f32::consts::{PI, TAU};

use super::{color, gradient, truecolor};

pub const FIELD: usize = 4;

const COUNT: usize = 6;

const BRAILLE: [[u32; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];

fn noise(n: u32, salt: u32) -> f32 {
    let mut h = n.wrapping_mul(0x9E37_79B9) ^ salt.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7FEB_352D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846C_A68B);
    h ^= h >> 16;
    h as f32 / 4_294_967_296.0
}

struct Ember {
    x: f32,
    y: f32,
    lit: f32,
    glow: f32,
}

fn ember(index: usize, side: usize, frame: usize) -> Ember {
    let seed = (index + side * COUNT) as u32;
    let (pace, start, across, glow) = (
        noise(seed, 11),
        noise(seed, 12),
        noise(seed, 13),
        noise(seed, 14),
    );
    let trip = (frame as f32 / (20.0 + 20.0 * pace) + start).rem_euclid(1.0);
    let sway = 0.5 * (TAU * (1.5 * trip + pace)).sin();
    Ember {
        x: (across * FIELD as f32 + sway).clamp(0.0, FIELD as f32 - 0.01),
        y: 3.5 - 4.0 * trip,
        lit: (PI * trip).sin().powf(1.5) * (0.32 + 0.38 * glow),
        glow,
    }
}

pub fn field(frame: usize, side: usize) -> String {
    let mut cells = vec![(0u32, 0.0f32, 0.0f32); FIELD];
    for index in 0..COUNT {
        let e = ember(index, side, frame);
        if !(0.0..4.0).contains(&e.y) {
            continue;
        }
        let (x, y) = (e.x as usize, e.y as usize);
        let cell = &mut cells[x];
        cell.0 |= BRAILLE[y][((e.x - x as f32) * 2.0) as usize];
        if e.lit > cell.1 {
            *cell = (cell.0, e.lit, e.glow);
        }
    }
    let truecolor = truecolor();
    let mut out = String::new();
    for (bits, lit, glow) in cells {
        if bits == 0 {
            out.push(' ');
            continue;
        }
        let (r, g, b) = gradient(glow);
        out.push_str(&color(r * lit, g * lit, b * lit, truecolor));
        out.push(char::from_u32(0x2800 + bits).expect("braille"));
    }
    out.push_str(super::RESET);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(styled: &str) -> String {
        let mut out = String::new();
        let mut chars = styled.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                chars.by_ref().find(char::is_ascii_alphabetic);
            } else {
                out.push(c);
            }
        }
        out
    }

    fn is_ember(c: char) -> bool {
        matches!(c, ' ' | '\u{2800}'..='\u{28ff}')
    }

    #[test]
    fn the_field_is_always_field_wide_and_only_embers() {
        for frame in 0..400 {
            for side in 0..2 {
                let styled = field(frame, side);
                let plain = plain(&styled);
                assert_eq!(plain.chars().count(), FIELD, "frame {frame}: {plain:?}");
                assert!(plain.chars().all(is_ember), "{plain:?}");
                assert!(
                    !plain.contains('\u{2800}'),
                    "empty cells are spaces: {plain:?}"
                );
            }
        }
    }

    #[test]
    fn the_same_frame_is_the_same_picture_and_the_embers_travel() {
        for frame in [0, 7, 99, 400] {
            assert_eq!(field(frame, 0), field(frame, 0), "frame {frame}");
            assert_ne!(field(frame, 0), field(frame, 1), "frame {frame}");
        }
        let mut seen = [false; FIELD];
        for frame in 0..600 {
            for (x, c) in plain(&field(frame, 1)).chars().enumerate() {
                seen[x] |= c != ' ';
            }
        }
        assert!(
            seen.iter().all(|&s| s),
            "every column carries an ember: {seen:?}"
        );
        let first = plain(&field(0, 1));
        assert!(
            (0..200).any(|frame| plain(&field(frame, 1)) != first),
            "the embers move"
        );
    }
}
