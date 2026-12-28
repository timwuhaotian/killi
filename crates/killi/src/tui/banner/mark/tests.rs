use super::*;
use crate::tui::text::width;

fn pixel(c: char) -> bool {
    matches!(c, '█' | '▀' | '▄') || ('\u{2800}'..='\u{28ff}').contains(&c)
}

fn drawn(canvas: &[String]) -> usize {
    canvas
        .iter()
        .flat_map(|row| row.chars())
        .filter(|c| pixel(*c) && *c != '\u{2800}')
        .count()
}

fn glyphs(canvas: &[String]) -> Vec<Vec<char>> {
    canvas
        .iter()
        .map(|row| {
            row.chars()
                .filter(|c| pixel(*c) && *c != '\u{2800}')
                .collect()
        })
        .collect()
}

#[test]
fn the_planet_fills_its_canvas_and_never_runs_past_it() {
    for (rows, columns) in [(20, 118), (12, 80), (9, 30), (30, 60)] {
        for seconds in [0.0, 0.7, 1.5, 2.4, 3.0, 5.5, 33.3] {
            let canvas = mark(seconds, None, rows, columns);
            assert_eq!(canvas.len(), rows);
            assert!(
                canvas.iter().all(|row| width(row) <= columns),
                "{rows}x{columns}"
            );
            let size = rows.min(MOST_ROWS);
            assert!(drawn(&canvas) >= size, "{rows}x{columns} at {seconds}s");
        }
    }
}

#[test]
fn the_planet_uses_braille_subcells() {
    let canvas = mark(0.0, None, 24, 80);
    let drawn: Vec<char> = glyphs(&canvas).into_iter().flatten().collect();
    assert!(!drawn.is_empty());
    assert!(drawn.iter().all(|c| ('\u{2800}'..='\u{28ff}').contains(c)));
}

#[test]
fn the_planet_is_static_while_local_mosaics_twinkle() {
    let idle = mark(0.0, None, 24, 80);
    assert_eq!(mark(0.0, None, 24, 80), idle, "deterministic");
    assert_eq!(
        glyphs(&mark(10.0, None, 24, 80)),
        glyphs(&idle),
        "fixed shape"
    );

    let dots = Dots::at(None, 96, 96);
    let mut changes = 0;
    let cells = 24 * 48;
    for step in 1..100 {
        let at = step as f32 / 10.0;
        let mut frame_changes = 0;
        for y in 0..24 {
            for x in 0..48 {
                let a = dots.cell(x, y, at - 0.1);
                let b = dots.cell(x, y, at);
                assert_eq!(a.map(|c| c.0), b.map(|c| c.0), "fixed mosaic positions");
                if let (Some(a), Some(b)) = (a, b)
                    && a.1 != b.1
                {
                    changes += 1;
                    frame_changes += 1;
                }
            }
        }
        assert!(
            frame_changes * 4 < cells,
            "only local highlights change: {frame_changes} at {at}s"
        );
    }
    assert!(changes > 0, "highlights animate");
}

#[test]
fn only_sparse_clusters_are_allowed_to_flash() {
    let dots = Dots::at(None, 96, 96);
    let present: Vec<Dot> = dots.dots.iter().flatten().copied().collect();
    let flashes = present.iter().filter(|dot| dot.flashes).count();
    assert!(flashes > 0, "some highlights");
    assert!(
        flashes * 4 < present.len(),
        "sparse highlights: {flashes}/{}",
        present.len()
    );

    let brightness: Vec<f32> = present.iter().map(|dot| dot.base.iter().sum()).collect();
    let (low, high) = brightness
        .iter()
        .fold((f32::MAX, 0.0f32), |(l, h), &b| (l.min(b), h.max(b)));
    assert!(high > 1.5 * low, "mosaic shading: {low}..{high}");
}

#[test]
fn the_planet_stays_inside_the_grid() {
    let dots = Dots::at(None, 96, 96);
    for i in 0..96 {
        for at in [i, 95 * 96 + i, i * 96, i * 96 + 95] {
            assert!(dots.dots[at].is_none(), "touches the border");
        }
    }
}

#[test]
fn a_canvas_too_small_for_the_planet_stays_blank() {
    for (rows, columns) in [(0, 80), (LEAST_ROWS - 1, 80), (20, 15)] {
        let canvas = mark(3.0, None, rows, columns);
        assert_eq!(canvas.len(), rows);
        assert!(canvas.iter().all(String::is_empty), "{rows}x{columns}");
    }
}

#[test]
fn the_planet_is_centered_within_its_available_rows() {
    assert_eq!(
        place(MOST_ROWS, 80),
        Some(Place {
            row: 0,
            rows: MOST_ROWS,
            column: (80 - 2 * MOST_ROWS) / 2,
            columns: 2 * MOST_ROWS
        })
    );
    assert_eq!(place(LEAST_ROWS - 1, 80), None);
    assert_eq!(place(MOST_ROWS, 2 * MOST_ROWS + 1), None);
}

#[test]
fn a_click_spins_and_flares_the_planet_then_eases_away() {
    assert_eq!(push(0.0), 0.0);
    assert!(push(0.15) > 0.6 && push(0.2) > push(0.4));
    assert_eq!(push(PULSE), 0.0);
    assert_eq!(push(30.0), 0.0);
    assert_eq!(spin(0.0, 1.0), 0.0);
    assert!(spin(0.3, 1.0) > spin(0.15, 1.0));
    assert_eq!(spin(0.15, -1.0), -spin(0.15, 1.0));
    assert_eq!(spin(PULSE, 1.0), 0.0);

    let idle = mark(3.0, None, 20, 80);
    let flared = mark(
        3.0,
        Some(Click {
            since: 0.15,
            side: 1.0,
        }),
        20,
        80,
    );
    assert_ne!(flared, idle, "the click shows");
    assert_ne!(glyphs(&flared), glyphs(&idle), "the planet turns");
    let earlier = mark(
        3.0,
        Some(Click {
            since: 0.05,
            side: 1.0,
        }),
        20,
        80,
    );
    let reverse = mark(
        3.0,
        Some(Click {
            since: 0.15,
            side: -1.0,
        }),
        20,
        80,
    );
    assert_ne!(glyphs(&earlier), glyphs(&flared), "the spin advances");
    assert_ne!(glyphs(&reverse), glyphs(&flared), "each side spins its way");
    assert_eq!(
        mark(
            3.0,
            Some(Click {
                since: PULSE,
                side: 1.0
            }),
            20,
            80
        ),
        idle,
        "gone with the spin and flare"
    );
    assert_ne!(
        mark(
            3.0,
            Some(Click {
                since: 0.15,
                side: -1.0
            }),
            20,
            80
        ),
        flared,
        "flares on the pressed side"
    );
}

#[test]
fn a_comet_laps_the_ring_with_sparks_beside_it() {
    let dots = Dots::at(None, 4 * MOST_ROWS, 4 * MOST_ROWS);
    let brightest = |seconds: f32| {
        dots.dots
            .iter()
            .flatten()
            .filter(|dot| dot.ring)
            .map(|dot| dot.angle)
            .max_by(|a, b| {
                comet(*a, seconds, COMET_TAIL).total_cmp(&comet(*b, seconds, COMET_TAIL))
            })
            .unwrap()
    };
    let (right, left, front) = (0, 2, 3);
    for quarter in [right, left, front] {
        let seconds = quarter as f32 * ORBIT_SECONDS / 4.0;
        let head = quarter as f32 * TAU / 4.0;
        assert!((brightest(seconds) - head).cos() > 0.95, "at {seconds}s");
    }

    let mut seen = 0;
    for step in 0..50 {
        let seconds = step as f32 * ORBIT_SECONDS / 50.0;
        for y in 0..MOST_ROWS {
            for x in 0..2 * MOST_ROWS {
                if dots.spark(x, y, seconds).is_some() {
                    let spark = dots.sparks[y * 2 * MOST_ROWS + x].unwrap();
                    assert!(comet(spark.angle, seconds, SPARK_TAIL) > 0.0);
                    seen += 1;
                }
            }
        }
    }
    assert!(seen > 0, "sparks follow the comet");
}
