use super::{RESET, color, gradient, is_light, truecolor};

const MOST_ROWS: usize = 20;

const LEAST_ROWS: usize = 7;

const PULSE: f32 = 0.9;

const RADIUS: f32 = 0.58;
const RING_INNER: f32 = 1.3;
const RING_OUTER: f32 = 1.62;
const RING_FLAT: f32 = 0.4;
const RING_TILT: f32 = 0.12;
const RING_BACK: f32 = 0.7;
const RING_WEIGHT: f32 = 3.0;
const TWINKLE: f32 = 0.16;
const FLASH: f32 = 0.7;
const GLINT: f32 = 0.6;
const SPECULAR: f32 = 0.55;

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
        let scale = half * RADIUS;
        let outer = RING_OUTER.min((half - 1.0) / scale);
        let push = click.map_or(0.0, |click| push(click.since));
        let (tilt_sin, tilt_cos) = RING_TILT.sin_cos();
        let mut dots = vec![None; height * width];
        for row in 0..height {
            for column in 0..width {
                let x = (column as f32 + 0.5 - width as f32 / 2.0) / scale;
                let y = (height as f32 / 2.0 - row as f32 - 0.5) / scale;
                let distance = x * x + y * y;
                let ring = ring(x, y, outer, tilt_sin, tilt_cos);
                let on_ring = ring.is_some_and(|(_, front)| front || distance > 1.0);
                if distance > 1.0 && !on_ring {
                    continue;
                }
                let mut base = match ring {
                    Some((radius, front)) if on_ring => {
                        let across =
                            ((radius - RING_INNER) / (RING_OUTER - RING_INNER)).clamp(0.0, 1.0);
                        let grain = hash([column as f32, row as f32, 19.0]);
                        let tone = mix(
                            palette(0.75),
                            [238.0, 234.0, 220.0],
                            0.55 + 0.2 * grain - 0.3 * across,
                        );
                        let shade = if front { 1.0 } else { RING_BACK };
                        std::array::from_fn(|i| {
                            tone[i] * shade * if is_light() { 0.75 } else { 1.0 }
                        })
                    }
                    _ => {
                        let z = (1.0 - distance).sqrt();
                        let light = (-0.42 * x + 0.58 * y + 0.70 * z).clamp(0.0, 1.0);
                        let cell_column = column / 2;
                        let cell_row = row / 4;
                        let mosaic_x = ((2 * cell_column + 1) as f32 - width as f32 / 2.0) / scale;
                        let mosaic_y = (height as f32 / 2.0 - (4 * cell_row + 2) as f32) / scale;
                        let mosaic_z = (1.0 - mosaic_x * mosaic_x - mosaic_y * mosaic_y)
                            .max(0.0)
                            .sqrt();
                        let patch = noise([mosaic_x * 3.2, mosaic_y * 3.2, mosaic_z * 3.2]);
                        let grain = hash([cell_column as f32, cell_row as f32, 11.0]);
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
                            let value = shaded[i] * (0.4 + 0.6 * light);
                            if is_light() { value * 0.82 } else { value }
                        });
                        mix(lit, [255.0; 3], SPECULAR * light.powi(6))
                    }
                };
                let normal = if on_ring {
                    [0.0, 0.0, 1.0]
                } else {
                    [x, y, (1.0 - distance).sqrt()]
                };
                if click.is_some() {
                    let side = click.map_or(0.0, |click| click.side);
                    let sweep = ((x + 1.0) * 0.5 - (side + 1.0) * 0.25).abs();
                    let flare = (1.0 - sweep * 2.0).clamp(0.0, 1.0) * push;
                    let highlight = palette(0.82);
                    base = mix(base, highlight, flare);
                }
                let cluster = [column as f32 / 4.0, row as f32 / 8.0];
                let seed = hash([cluster[0], cluster[1], 37.0]);
                dots[row * width + column] = Some(Dot {
                    normal,
                    base,
                    ring: on_ring,
                    phase: seed * std::f32::consts::TAU,
                    rate: 1.4 + hash([cluster[0], cluster[1], 53.0]) * 2.8,
                    flashes: !on_ring && hash([cluster[0], cluster[1], 71.0]) < TWINKLE,
                });
            }
        }
        Self { width, dots }
    }

    fn cell(&self, x: usize, y: usize, seconds: f32) -> Option<(char, Rgb)> {
        let (mut sum, mut count) = ([0.0; 3], 0.0);
        for dy in 0..4 {
            for dx in 0..2 {
                let Some(dot) = self.dots[(4 * y + dy) * self.width + 2 * x + dx] else {
                    continue;
                };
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
                let rgb = mix(dot.base, highlight, lit);
                let weight = if dot.ring { RING_WEIGHT } else { 1.0 };
                sum = std::array::from_fn(|i| sum[i] + rgb[i] * weight);
                count += weight;
            }
        }
        (count > 0.0).then(|| ('█', sum.map(|channel| channel / count)))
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
