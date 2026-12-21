use std::f32::consts::TAU;

use super::{RESET, color, gradient, is_light, truecolor};

const MOST_ROWS: usize = 18;

const LEAST_ROWS: usize = 7;

const BREATH: f32 = 3.6;
const TURNING: f32 = 0.82;

const WOBBLE: f32 = 0.112;
const ROLL: f32 = 0.045;

const DISTANCE: f32 = 5.3;

const FILL: f32 = 1.25;

const REACH: f32 = 1.55;

const STROKES: [([f32; 2], [f32; 2]); 3] = [
    ([-0.84, 0.81], [-0.84, -0.99]),
    ([-0.84, -0.06], [0.28, 0.66]),
    ([-0.84, -0.06], [0.31, -0.86]),
];

const STROKE: f32 = 0.22;
const DEPTH: f32 = 0.2;
const ROUND: f32 = 0.09;

const CUBE: f32 = 0.78;
const CUBE_ROUND: f32 = 0.14;

const CUBE_TURN: f32 = 0.62;
const CUBE_TIP: f32 = 0.5;

const SWELL: f32 = 0.03;
const DIM: f32 = 0.26;

const PULSE: f32 = 0.9;
const PUSH: f32 = 0.07;
const FLARE: f32 = 0.5;
const TWIST: f32 = 0.3;

const BALL: [f32; 3] = [0.81, 0.96, 0.0];
const BALL_RADIUS: f32 = 0.25;

const CORAL: Rgb = [190.0, 121.0, 113.0];

const BRAILLE: [[u32; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];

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
    let size = rows.saturating_sub(2).min(MOST_ROWS);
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
    let pose = pose(seconds, click);
    let dots = Dots::at(&pose, 4 * height, 2 * width);
    let lights = [Studio::k(), Studio::ball()];
    let left = " ".repeat((columns - width) / 2);
    let truecolor = truecolor();
    for y in 0..height {
        let cells: Vec<Option<(char, Rgb)>> = (0..width)
            .map(|x| dots.cell(x, y, &lights, pose.lit))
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

struct Studio {
    ground: Rgb,
    shadow: Rgb,
    key: Rgb,
    fill: Rgb,
    rim: Rgb,
    highlight: Rgb,
}

impl Studio {
    fn k() -> Self {
        let [first, middle, last] = [0.0, 0.5, 1.0].map(|t| {
            let (r, g, b) = gradient(t);
            [r, g, b]
        });
        Self::lit(first, middle, last)
    }

    fn ball() -> Self {
        Self::lit(CORAL, mix(CORAL, [236.0, 206.0, 194.0], 0.3), CORAL)
    }

    fn lit(first: Rgb, middle: Rgb, last: Rgb) -> Self {
        if is_light() {
            let ground = [250.0, 250.0, 248.0];
            return Self {
                ground,
                shadow: mix(ground, first, 0.45),
                key: middle,
                fill: first,
                rim: last,
                highlight: mix(middle, [0.0; 3], 0.35),
            };
        }
        Self {
            ground: [16.0, 18.0, 24.0],
            shadow: mix(first, [16.0, 22.0, 40.0], 0.55),
            key: mix(middle, [255.0; 3], 0.34),
            fill: first,
            rim: last,
            highlight: [221.0, 211.0, 198.0],
        }
    }

    fn shade(&self, [nx, ny, nz]: Rgb, z: f32, lit: f32) -> Rgb {
        let diffuse = (-0.41 * nx + 0.564 * ny + 0.718 * nz).clamp(0.0, 1.0);
        let bounce = (0.55 * nx - 0.2 * ny - 0.35 * nz).clamp(0.0, 1.0) * (1.0 - diffuse) * 0.38;
        let edge =
            (1.0 - nz.abs().min(1.0)).powf(2.4) * (0.85 * nx + 0.38 * ny).clamp(0.0, 1.0) * 0.82;
        let gloss = (-0.22 * nx + 0.302 * ny + 0.928 * nz)
            .clamp(0.0, 1.0)
            .powi(18)
            * 0.7;
        let base = (1.0 - bounce) * (1.0 - edge) * (1.0 - gloss);
        let gain = (0.86 + z * 0.1).clamp(0.68, 1.0);
        std::array::from_fn(|i| {
            let value = self.shadow[i] * (1.0 - diffuse) * base
                + self.key[i] * diffuse * base
                + self.fill[i] * bounce * (1.0 - edge) * (1.0 - gloss)
                + self.rim[i] * edge * (1.0 - gloss)
                + self.highlight[i] * gloss;
            (self.ground[i] + (value - self.ground[i]) * gain * lit).clamp(0.0, 255.0)
        })
    }
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

#[derive(Clone, Copy)]
struct Dot {
    normal: Rgb,
    z: f32,
    ball: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    turn: f32,
    tip: f32,
    roll: f32,
    melted: f32,
    swell: f32,
    lit: f32,
}

fn pose(seconds: f32, click: Option<Click>) -> Pose {
    let breaths = seconds / BREATH;
    let spin = smooth(breaths.rem_euclid(1.0) / TURNING);
    let turn = (breaths.floor() + spin) * TAU;

    let melt = smooth((spin - 2.0 / 3.0) * 3.0);
    let to_cube = breaths.rem_euclid(2.0) < 1.0;
    let melted = if to_cube { melt } else { 1.0 - melt };
    let roll = (breaths / 2.0 * TAU).sin() * ROLL;

    let breathe = (1.0 + (breaths * TAU).cos()) / 2.0;
    let (mut swell, mut lit, mut twist) = (SWELL * breathe, 1.0 - DIM + DIM * breathe, 0.0);
    if let Some(click) = click {
        let push = push(click.since);
        swell += PUSH * push;
        lit *= 1.0 + FLARE * push;
        twist = click.side * TWIST * push;
    }
    Pose {
        turn: turn + twist,
        tip: turn.sin() * WOBBLE,
        roll,
        melted,
        swell,
        lit,
    }
}

fn push(since: f32) -> f32 {
    let t = (since / PULSE).clamp(0.0, 1.0);
    smooth(t / 0.15) * (1.0 - t).powi(2)
}

struct Dots {
    width: usize,
    dots: Vec<Option<Dot>>,
}

impl Dots {
    fn at(pose: &Pose, height: usize, width: usize) -> Self {
        let Pose {
            turn,
            tip,
            roll,
            melted,
            swell,
            ..
        } = *pose;
        let shape = Shape { melted };
        let (st, ct, sp, cp, sr, cr) = (
            turn.sin(),
            turn.cos(),
            tip.sin(),
            tip.cos(),
            roll.sin(),
            roll.cos(),
        );

        let rotate = |[x, y, z]: Rgb| {
            let (x, z) = (x * ct + z * st, z * ct - x * st);
            let (y, z) = (y * cp - z * sp, y * sp + z * cp);
            [x * cr - y * sr, x * sr + y * cr, z]
        };
        let unrotate = |[x, y, z]: Rgb| {
            let (x, y) = (x * cr + y * sr, y * cr - x * sr);
            let (y, z) = (y * cp + z * sp, z * cp - y * sp);
            [x * ct - z * st, y, x * st + z * ct]
        };

        let scale = (height as f32 / 2.0 - 1.0) / (REACH * DISTANCE / (DISTANCE - REACH))
            * FILL
            * (1.0 + swell);
        let origin = unrotate([0.0, 0.0, DISTANCE]);
        let mut dots = vec![None; height * width];
        for row in 0..height {
            for column in 0..width {
                let x = (column as f32 + 0.5 - width as f32 / 2.0) / scale;
                let y = (height as f32 / 2.0 - row as f32 - 0.5) / scale;
                let direction = normalize(unrotate([x, y, -DISTANCE]));
                let Some(at) = shape.march(origin, direction) else {
                    continue;
                };
                dots[row * width + column] = Some(Dot {
                    normal: rotate(ripple(at, shape.normal(at))),
                    z: rotate(at)[2],
                    ball: shape.ball(at) < shape.body(at),
                });
            }
        }
        Self { width, dots }
    }

    fn cell(&self, x: usize, y: usize, lights: &[Studio; 2], lit: f32) -> Option<(char, Rgb)> {
        let (mut bits, mut sum, mut count) = (0, [0.0; 3], 0.0);
        for (dy, row) in BRAILLE.iter().enumerate() {
            for (dx, bit) in row.iter().enumerate() {
                let Some(dot) = self.dots[(4 * y + dy) * self.width + 2 * x + dx] else {
                    continue;
                };
                bits |= bit;
                let rgb = lights[usize::from(dot.ball)].shade(dot.normal, dot.z, lit);
                sum = std::array::from_fn(|i| sum[i] + rgb[i]);
                count += 1.0;
            }
        }
        (bits > 0).then(|| {
            (
                char::from_u32(0x2800 + bits).expect("braille"),
                sum.map(|channel| channel / count),
            )
        })
    }
}

fn ripple(p: Rgb, normal: Rgb) -> Rgb {
    let u = p[0] * 2.2 + p[1] * 0.7;
    let v = p[1] * 2.8 - p[0] * 0.4;
    let tilt = normal[2];
    normalize([
        normal[0] - tilt * (u.cos() * 0.165 - v.cos() * 0.016),
        normal[1] - tilt * (u.cos() * 0.0525 + v.cos() * 0.112),
        normal[2],
    ])
}

struct Shape {
    melted: f32,
}

impl Shape {
    fn march(&self, origin: Rgb, direction: Rgb) -> Option<Rgb> {
        let along = -dot(origin, direction);
        let closest = [0, 1, 2].map(|i| origin[i] + direction[i] * along);
        if dot(closest, closest) > REACH * REACH {
            return None;
        }
        let mut t = along - REACH;
        for _ in 0..64 {
            let at = [0, 1, 2].map(|i| origin[i] + direction[i] * t);
            let d = self.distance(at);
            if d < 0.003 {
                return Some(at);
            }

            t += d * 0.85;
            if t > along + REACH {
                return None;
            }
        }
        None
    }

    fn normal(&self, p: Rgb) -> Rgb {
        let e = 0.003;
        let along = |i: usize| {
            let (mut a, mut b) = (p, p);
            a[i] += e;
            b[i] -= e;
            self.distance(a) - self.distance(b)
        };
        normalize([along(0), along(1), along(2)])
    }

    fn distance(&self, p: Rgb) -> f32 {
        self.body(p).min(self.ball(p))
    }

    fn body(&self, p: Rgb) -> f32 {
        match self.melted {
            0.0 => k(p),
            1.0 => cube(p),
            t => k(p) * (1.0 - t) + cube(p) * t,
        }
    }

    fn ball(&self, p: Rgb) -> f32 {
        let radius = BALL_RADIUS * (1.0 - self.melted);
        if radius < 0.01 {
            return f32::INFINITY;
        }
        let d = [p[0] - BALL[0], p[1] - BALL[1], p[2] - BALL[2]];
        dot(d, d).sqrt() - radius
    }
}

fn k(p: Rgb) -> f32 {
    let flat = STROKES
        .iter()
        .map(|&(a, b)| segment([p[0], p[1]], a, b))
        .fold(f32::INFINITY, f32::min)
        - (STROKE - ROUND);
    let deep = p[2].abs() - (DEPTH - ROUND);
    let outside = (flat.max(0.0).powi(2) + deep.max(0.0).powi(2)).sqrt();
    outside + flat.max(deep).min(0.0) - ROUND
}

fn cube(p: Rgb) -> f32 {
    let (st, ct, sp, cp) = (
        CUBE_TURN.sin(),
        CUBE_TURN.cos(),
        CUBE_TIP.sin(),
        CUBE_TIP.cos(),
    );
    let (y, z) = (p[1] * cp + p[2] * sp, p[2] * cp - p[1] * sp);
    let p = [p[0] * ct - z * st, y, p[0] * st + z * ct];
    let q = p.map(|c| c.abs() - (CUBE - CUBE_ROUND));
    let outside = q.map(|c| c.max(0.0));
    dot(outside, outside).sqrt() + q[0].max(q[1]).max(q[2]).min(0.0) - CUBE_ROUND
}

fn segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (pa, ba) = ([p[0] - a[0], p[1] - a[1]], [b[0] - a[0], b[1] - a[1]]);
    let h = ((pa[0] * ba[0] + pa[1] * ba[1]) / (ba[0] * ba[0] + ba[1] * ba[1])).clamp(0.0, 1.0);
    let (x, y) = (pa[0] - ba[0] * h, pa[1] - ba[1] * h);
    (x * x + y * y).sqrt()
}

fn dot(a: Rgb, b: Rgb) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normalize(v: Rgb) -> Rgb {
    let length = dot(v, v).sqrt().max(1e-9);
    [v[0] / length, v[1] / length, v[2] / length]
}

#[cfg(test)]
mod tests;
