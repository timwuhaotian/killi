use super::{RESET, color, gradient, is_light, truecolor};

const MOST_ROWS: usize = 9;

const LEAST_ROWS: usize = 7;

pub const CLICK_DURATION: f32 = 1.4;

const PULSE: f32 = CLICK_DURATION;

const RADIUS: f32 = 0.52;
const RING_INNER: f32 = 1.35;
const RING_OUTER: f32 = 1.75;
const RING_FLAT: f32 = 0.46;
const RING_TILT: f32 = 0.12;
const RING_BACK: f32 = 0.8;
const RING_WEIGHT: f32 = 3.0;
const TWINKLE: f32 = 0.16;
const FLASH: f32 = 0.7;
const GLINT: f32 = 0.6;
const SPECULAR: f32 = 0.45;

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
    let size = rows.min(MOST_ROWS);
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
        let cells: Vec<Option<(char, Rgb)>> =
            (0..width).map(|x| dots.cell(x, y, seconds)).collect();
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
    normal: Rgb,
    base: Rgb,
    ring: bool,
    phase: f32,
    rate: f32,
    flashes: bool,
}

struct Dots {
    width: usize,
    dots: Vec<Option<Dot>>,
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
        let (tilt_sin, tilt_cos) = RING_TILT.sin_cos();
        let mut dots = vec![None; height * width];
        for row in 0..height {
            for column in 0..width {
                let screen_x = (column as f32 + 0.5 - width as f32 / 2.0) / scale;
                let screen_y = (height as f32 / 2.0 - row as f32 - 0.5) / scale;
                let x = screen_x * rotation_cos - screen_y * rotation_sin;
                let y = screen_x * rotation_sin + screen_y * rotation_cos;
                let distance = x * x + y * y;
                let ring = ring(x, y, outer, tilt_sin, tilt_cos);
                let on_ring = ring.is_some_and(|(_, front)| front || distance > 1.0);
                let on_shock = shock.is_some_and(|radius| (distance.sqrt() - radius).abs() < 0.07);
                if distance > 1.0 && !on_ring && !on_shock {
                    continue;
                }
                let mut base = if on_shock {
                    [255.0; 3]
                } else if let Some((radius, front)) = ring.filter(|_| on_ring) {
                    let across =
                        ((radius - RING_INNER) / (RING_OUTER - RING_INNER)).clamp(0.0, 1.0);
                    let grain = hash([x * 8.0, y * 8.0, 19.0]);
                    let tone = mix(
                        palette(0.75),
                        [252.0, 244.0, 214.0],
                        0.85 + 0.15 * grain - 0.25 * across,
                    );
                    let shade = if front { 1.0 } else { RING_BACK };
                    std::array::from_fn(|i| tone[i] * shade * if is_light() { 0.75 } else { 1.0 })
                } else {
                    let z = (1.0 - distance).sqrt();
                    let light = (-0.42 * x + 0.58 * y + 0.70 * z).clamp(0.0, 1.0);
                    let patch = noise([x * 3.2, y * 3.2, z * 3.2]);
                    let grain = hash([x * 4.0, y * 4.0, 11.0]);
                    let tone = (((0.08 + 0.84 * patch + 0.08 * grain) * 5.0).floor() / 4.0)
                        .clamp(0.0, 1.0);
                    let base = palette(tone);
                    let shaded = if !is_light() && tone > 0.6 {
                        mix(base, [176.0, 232.0, 232.0], 0.55)
                    } else if !is_light() && tone < 0.4 {
                        mix(base, [12.0, 20.0, 30.0], 0.65)
                    } else {
                        base
                    };
                    let lit = std::array::from_fn(|i| {
                        let value = shaded[i] * (0.32 + 0.68 * light);
                        if is_light() { value * 0.82 } else { value }
                    });
                    mix(lit, [255.0; 3], SPECULAR * light.powi(6))
                };
                let normal = if on_ring || on_shock {
                    [0.0, 0.0, 1.0]
                } else {
                    [x, y, (1.0 - distance).sqrt()]
                };
                if click.is_some() {
                    let side = click.map_or(0.0, |click| click.side);
                    let sweep = ((screen_x + 1.0) * 0.5 - (side + 1.0) * 0.25).abs();
                    let flare = (1.0 - sweep * 2.0).clamp(0.0, 1.0) * push;
                    let highlight = [255.0; 3];
                    base = mix(base, highlight, flare * 0.95);
                }
                let cluster = [column as f32 / 2.0, row as f32 / 4.0];
                let seed = hash([cluster[0], cluster[1], 37.0]);
                dots[row * width + column] = Some(Dot {
                    normal,
                    base,
                    ring: on_ring,
                    phase: seed * std::f32::consts::TAU,
                    rate: 1.4 + hash([cluster[0], cluster[1], 53.0]) * 2.8,
                    flashes: !on_ring
                        && (hash([cluster[0], cluster[1], 71.0]) < TWINKLE
                            || click.is_some_and(|click| click.since < PULSE)),
                });
            }
        }
        Self { width, dots }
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
        let pulse = if dot.flashes {
            let wave = (seconds * dot.rate + dot.phase).sin() * 0.5 + 0.5;
            smooth((wave - FLASH) / (1.0 - FLASH))
        } else {
            0.0
        };
        let rim = (1.0 - dot.normal[2]).powi(3) * 0.3;
        let lit = (pulse + rim).clamp(0.0, 1.0);
        let highlight = mix(
            palette(0.82 + 0.18 * dot.normal[1].abs()),
            [255.0; 3],
            GLINT,
        );
        let weight = if dot.ring { RING_WEIGHT } else { 1.0 };
        Some((mix(dot.base, highlight, lit), weight))
    }
}

fn ring(x: f32, y: f32, outer: f32, tilt_sin: f32, tilt_cos: f32) -> Option<(f32, bool)> {
    let wide = x * tilt_cos + y * tilt_sin;
    let deep = -x * tilt_sin + y * tilt_cos;
    let radius = (wide * wide + (deep / RING_FLAT).powi(2)).sqrt();
    if radius < RING_INNER || radius > outer {
        return None;
    }
    Some((radius, deep < 0.0))
}

fn spin(since: f32, side: f32) -> f32 {
    let t = (since / PULSE).clamp(0.0, 1.0);
    if t == 1.0 {
        return 0.0;
    }
    side * std::f32::consts::TAU * 1.5 * smooth(t)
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

fn noise(p: [f32; 3]) -> f32 {
    let cell = p.map(f32::floor);
    let t = p.map(|v| smooth(v - v.floor()));
    let mut value = 0.0;
    for (i, dz) in [-1.0, 1.0].into_iter().enumerate() {
        for (j, dy) in [-1.0, 1.0].into_iter().enumerate() {
            for (k, dx) in [-1.0, 1.0].into_iter().enumerate() {
                let corner = hash([cell[0] + dx, cell[1] + dy, cell[2] + dz]);
                let weight = if k == 0 { 1.0 - t[0] } else { t[0] }
                    * if j == 0 { 1.0 - t[1] } else { t[1] }
                    * if i == 0 { 1.0 - t[2] } else { t[2] };
                value += corner * weight;
            }
        }
    }
    value
}

#[cfg(test)]
mod tests;
