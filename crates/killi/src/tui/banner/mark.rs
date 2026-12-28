use std::f32::consts::TAU;

use super::{RESET, color, gradient, is_light, truecolor};
use crate::tui::text::skin_name;

const MOST_ROWS: usize = 9;

const LEAST_ROWS: usize = 7;

pub const CLICK_DURATION: f32 = 1.4;

const PULSE: f32 = CLICK_DURATION;

const RADIUS: f32 = 0.45;
const RING_INNER: f32 = 1.34;
const RING_OUTER: f32 = 1.98;
const RING_FLAT: f32 = 0.33;
const RING_TILT: f32 = 0.16;
const RING_GAP: f32 = 1.1;
const RING_WEIGHT: f32 = 3.0;
const ORBIT_SECONDS: f32 = 5.0;
const COMET_TAIL: f32 = 1.9;
const COMET_NOSE: f32 = 0.35;
const SPARK_TAIL: f32 = 1.3;
const SPARK_DENSITY: f32 = 0.6;
const TWINKLE: f32 = 0.12;
const FLASH: f32 = 0.7;
const GLINT: f32 = 0.35;
const SPECULAR: f32 = 0.5;

type Rgb = [f32; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Click {
    pub since: f32,
    pub side: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub row: usize,
    pub rows: usize,
    pub column: usize,
    pub columns: usize,
}

pub fn place(rows: usize, columns: usize) -> Option<Place> {
    let size = rows.min(MOST_ROWS).saturating_sub(1) | 1;
    (size >= LEAST_ROWS && columns >= 2 * size + 2).then(|| Place {
        row: (rows - size) / 2,
        rows: size,
        column: (columns - 2 * size) / 2,
        columns: 2 * size,
    })
}

pub fn mark(seconds: f32, click: Option<Click>, rows: usize, columns: usize) -> Vec<String> {
    let mut out = vec![String::new(); rows];
    let Some(Place {
        row: top,
        rows: height,
        column: _,
        columns: width,
    }) = place(rows, columns)
    else {
        return out;
    };
    let dots = Dots::at(click, 4 * height, 2 * width);
    let left = " ".repeat((columns - width) / 2);
    let truecolor = truecolor();
    for y in 0..height {
        let cells: Vec<Option<(char, Rgb)>> = (0..width)
            .map(|x| {
                dots.cell(x, y, seconds)
                    .or_else(|| dots.spark(x, y, seconds))
            })
            .collect();
        let Some(end) = cells.iter().rposition(Option::is_some) else {
            continue;
        };
        let mut row = left.clone();
        for cell in &cells[..=end] {
            match cell {
                Some((glyph, [r, g, b])) => {
                    row.push_str(&color(*r, *g, *b, truecolor));
                    row.push(*glyph);
                }
                None => row.push(' '),
            }
        }
        row.push_str(RESET);
        out[top + y] = row;
    }
    out
}

#[derive(Clone, Copy)]
struct Dot {
    base: Rgb,
    ring: bool,
    angle: f32,
    phase: f32,
    rate: f32,
    flashes: bool,
}

#[derive(Clone, Copy)]
struct Spark {
    angle: f32,
    phase: f32,
    rate: f32,
}

struct Dots {
    width: usize,
    dots: Vec<Option<Dot>>,
    sparks: Vec<Option<Spark>>,
}

impl Dots {
    fn at(click: Option<Click>, height: usize, width: usize) -> Self {
        let half = height.min(width) as f32 * 0.5;
        let push = click.map_or(0.0, |click| push(click.since));
        let scale = half * RADIUS * (1.0 + 0.08 * push);
        let shock = click.filter(|click| click.since < PULSE).map(|click| {
            let t = (click.since / PULSE).clamp(0.0, 1.0);
            1.05 + 0.65 * smooth(t)
        });
        let rotation = click.map_or(0.0, |click| spin(click.since, click.side));
        let (rotation_sin, rotation_cos) = rotation.sin_cos();
        let outer = RING_OUTER.min((half - 1.0) / scale);
        let gap = RING_GAP / scale;
        let below_ring = half + RING_OUTER * RING_FLAT * half * RADIUS + RING_GAP;
        let center = height as f32 / 2.0 + ((below_ring / 4.0).round() * 4.0 - below_ring).round();
        let place = |column: f32, row: f32| {
            let screen_x = (column - width as f32 / 2.0) / scale;
            let screen_y = (center - row) / scale;
            (
                screen_x * rotation_cos - screen_y * rotation_sin,
                screen_x * rotation_sin + screen_y * rotation_cos,
            )
        };
        let mut dots = vec![None; height * width];
        for row in 0..height {
            for column in 0..width {
                let (x, y) = place(column as f32 + 0.5, row as f32 + 0.5);
                let distance = x * x + y * y;
                let orbit = Orbit::at(x, y);
                let on_planet = distance <= 1.0;
                let on_ring =
                    (RING_INNER..=outer).contains(&orbit.radius) && (orbit.front || !on_planet);
                let on_shock = shock.is_some_and(|radius| (distance.sqrt() - radius).abs() < 0.07);
                let parted = orbit.front && orbit.near(RING_INNER, outer, gap);
                if !on_ring && !on_shock && (!on_planet || parted) {
                    continue;
                }
                let mut base = if on_shock {
                    [255.0; 3]
                } else if on_ring {
                    ring_color(
                        (orbit.radius - RING_INNER) / (outer - RING_INNER),
                        orbit.front,
                    )
                } else {
                    planet_color(x, y, (1.0 - distance).sqrt())
                };
                if let Some(click) = click {
                    let screen_x = (column as f32 + 0.5 - width as f32 / 2.0) / scale;
                    let sweep = ((screen_x + 1.0) * 0.5 - (click.side + 1.0) * 0.25).abs();
                    let flare = (1.0 - sweep * 2.0).clamp(0.0, 1.0) * push;
                    base = mix(base, [255.0; 3], flare * 0.95);
                }
                let cluster = [(column / 2) as f32, (row / 4) as f32];
                dots[row * width + column] = Some(Dot {
                    base,
                    ring: on_ring,
                    angle: orbit.angle,
                    phase: hash([cluster[0], cluster[1], 37.0]) * TAU,
                    rate: 1.4 + hash([cluster[0], cluster[1], 53.0]) * 2.8,
                    flashes: !on_ring
                        && (hash([cluster[0], cluster[1], 71.0]) < TWINKLE
                            || click.is_some_and(|click| click.since < PULSE)),
                });
            }
        }
        let (rows, columns) = (height / 4, width / 2);
        let ringed = |x: usize, y: usize| {
            (0..8).any(|i| {
                dots[(4 * y + i / 2) * width + 2 * x + i % 2].is_some_and(|dot: Dot| dot.ring)
            })
        };
        let mut sparks = vec![None; rows * columns];
        for y in 0..rows {
            for x in 0..columns {
                let (across, up) = place(2.0 * x as f32 + 1.0, 4.0 * y as f32 + 2.0);
                let orbit = Orbit::at(across, up);
                let beside = (y.saturating_sub(1)..(y + 2).min(rows))
                    .any(|y| (x.saturating_sub(1)..(x + 2).min(columns)).any(|x| ringed(x, y)));
                let seed = [x as f32, y as f32];
                let chosen = hash([seed[0], seed[1], 83.0]) < SPARK_DENSITY;
                if orbit.radius > outer && beside && chosen {
                    sparks[y * columns + x] = Some(Spark {
                        angle: orbit.angle,
                        phase: hash([seed[0], seed[1], 29.0]) * TAU,
                        rate: 5.0 + hash([seed[0], seed[1], 61.0]) * 5.0,
                    });
                }
            }
        }
        Self {
            width,
            dots,
            sparks,
        }
    }

    fn spark(&self, x: usize, y: usize, seconds: f32) -> Option<(char, Rgb)> {
        let spark = self.sparks[y * (self.width / 2) + x]?;
        let near = comet(spark.angle, seconds, SPARK_TAIL);
        let wave = (seconds * spark.rate + spark.phase).sin() * 0.5 + 0.5;
        let glow = near * wave;
        let glyph = match glow {
            glow if glow > 0.45 => '✦',
            glow if glow > 0.15 => '·',
            _ => return None,
        };
        Some((glyph, mix(ring_color(0.5, true), shine(), glow.sqrt())))
    }

    fn cell(&self, x: usize, y: usize, seconds: f32) -> Option<(char, Rgb)> {
        const BRAILLE: [[(usize, usize, u32); 4]; 2] = [
            [(0, 0, 0), (0, 1, 1), (0, 2, 2), (0, 3, 6)],
            [(1, 0, 3), (1, 1, 4), (1, 2, 5), (1, 3, 7)],
        ];
        let mut pattern = 0;
        let mut sum = [0.0; 3];
        let mut weight = 0.0;
        for (dx, dy, bit) in BRAILLE.into_iter().flatten() {
            let Some((color, importance)) = self.dot(2 * x + dx, 4 * y + dy, seconds) else {
                continue;
            };
            pattern |= 1 << bit;
            for channel in 0..3 {
                sum[channel] += color[channel] * importance;
            }
            weight += importance;
        }
        (weight > 0.0).then(|| {
            (
                char::from_u32(0x2800 + pattern).unwrap(),
                std::array::from_fn(|i| sum[i] / weight),
            )
        })
    }

    fn dot(&self, x: usize, y: usize, seconds: f32) -> Option<(Rgb, f32)> {
        let dot = self.dots[y * self.width + x]?;
        if dot.ring {
            let glow = comet(dot.angle, seconds, COMET_TAIL);
            return Some((mix(dot.base, shine(), glow), RING_WEIGHT));
        }
        let glint = if dot.flashes {
            let wave = (seconds * dot.rate + dot.phase).sin() * 0.5 + 0.5;
            smooth((wave - FLASH) / (1.0 - FLASH)) * GLINT
        } else {
            0.0
        };
        Some((mix(dot.base, [255.0; 3], glint), 1.0))
    }
}

struct Orbit {
    radius: f32,
    front: bool,
    angle: f32,
    wide: f32,
    deep: f32,
}

impl Orbit {
    fn at(x: f32, y: f32) -> Self {
        let (sin, cos) = RING_TILT.sin_cos();
        let wide = x * cos + y * sin;
        let deep = y * cos - x * sin;
        let flat = deep / RING_FLAT;
        Self {
            radius: wide.hypot(flat),
            front: deep < 0.0,
            angle: flat.atan2(wide),
            wide,
            deep,
        }
    }

    fn near(&self, inner: f32, outer: f32, gap: f32) -> bool {
        let reach = |deep: f32| self.wide.hypot(deep / RING_FLAT);
        reach(self.deep - gap) >= inner && reach((self.deep + gap).min(0.0)) <= outer
    }
}

fn comet(angle: f32, seconds: f32, tail: f32) -> f32 {
    let behind = (seconds * TAU / ORBIT_SECONDS - angle).rem_euclid(TAU);
    let trail = (1.0 - behind / tail).max(0.0).powi(2);
    let nose = (1.0 - (TAU - behind) / COMET_NOSE).max(0.0);
    trail.max(nose)
}

fn shine() -> Rgb {
    if is_light() {
        [168.0, 84.0, 0.0]
    } else {
        [255.0; 3]
    }
}

fn ring_color(across: f32, front: bool) -> Rgb {
    let tone = if skin_name() == "shades-of-gray" {
        [140.0; 3]
    } else if is_light() {
        [196.0, 170.0, 124.0]
    } else {
        [164.0, 138.0, 98.0]
    };
    let shade = (1.0 - 0.2 * across) * if front { 1.0 } else { 0.8 };
    tone.map(|channel| channel * shade)
}

fn planet_color(x: f32, y: f32, z: f32) -> Rgb {
    let latitude = y * RING_TILT.cos() - x * RING_TILT.sin();
    let band = (latitude * 7.0).sin() * 0.5 + 0.5;
    let light = (-0.48 * x + 0.56 * y + 0.68 * z).clamp(0.0, 1.0);
    let tone = palette(0.15 + 0.5 * band);
    let lit = tone.map(|channel| {
        channel
            * if is_light() {
                0.6 + 0.4 * light
            } else {
                0.6 + 0.62 * light
            }
    });
    mix(lit, [255.0; 3], SPECULAR * light.powi(5)).map(|channel| channel.min(255.0))
}

fn spin(since: f32, side: f32) -> f32 {
    let t = (since / PULSE).clamp(0.0, 1.0);
    if t == 1.0 {
        return 0.0;
    }
    side * TAU * smooth(t)
}

fn push(since: f32) -> f32 {
    let t = (since / PULSE).clamp(0.0, 1.0);
    smooth(t / 0.15) * (1.0 - t).powi(2)
}

fn palette(t: f32) -> Rgb {
    let (r, g, b) = gradient(t);
    [r, g, b]
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn hash(p: [f32; 3]) -> f32 {
    let v = (p[0] * 127.1 + p[1] * 311.7 + p[2] * 74.7).sin() * 43_758.547;
    v - v.floor()
}

#[cfg(test)]
mod tests;
