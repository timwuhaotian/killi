use super::text::{self, BOLD, DIM, FAINT, RESET, SELECT, is_light, truecolor, width};

pub(crate) mod embers;
mod highlight;
mod mark;
pub use highlight::DURATION as HIGHLIGHT_DURATION;
pub use mark::{Click, Place, mark, place};

const WORDMARK: [&str; 19] = [
    "###..###..#####..###....###....#####",
    "###..###..#####..###....###....#####",
    "###.###...#####..###....###....#####",
    "###.###...#####..###....###....#####",
    "######.....###...###....###.....###.",
    "######.....###...###....###.....###.",
    "#####......###...###....###.....###.",
    "#####......###...###....###.....###.",
    "####.......###...###....###.....###.",
    "####.......###...###....###.....###.",
    "#####......###...###....###.....###.",
    "#####......###...###....###.....###.",
    "######.....###...###....###.....###.",
    "######.....###...###....###.....###.",
    "###.###...#####..#####..#####..#####",
    "###.###...#####..#####..#####..#####",
    "###..###..#####..#####..#####..#####",
    "###..###..#####..#####..#####..#####",
    "###..###..#####..#####..#####..#####",
];
const FACE_WIDTH: usize = 36;
const SHADE: f32 = 0.45;
pub(super) const LOGO_WIDTH: usize = FACE_WIDTH + 1;
pub(super) const LOGO_HEIGHT: usize = WORDMARK.len().div_ceil(2);
const GAP: &str = "    ";
type Stops = [(f32, f32, f32); 3];

const STOPS_DARK: Stops = [
    (69.0, 139.0, 134.0),
    (94.0, 137.0, 170.0),
    (124.0, 117.0, 162.0),
];

const STOPS_LIGHT: Stops = [(4.0, 100.0, 94.0), (1.0, 91.0, 124.0), (79.0, 76.0, 138.0)];

const STOPS_BATMAN: Stops = [
    (253.0, 255.0, 0.0),
    (191.0, 168.0, 63.0),
    (126.0, 147.0, 189.0),
];
const STOPS_ICED_COFFEE: Stops = [
    (111.0, 168.0, 220.0),
    (207.0, 226.0, 243.0),
    (239.0, 104.0, 104.0),
];
const STOPS_CREAMERY: Stops = [
    (252.0, 233.0, 178.0),
    (222.0, 192.0, 146.0),
    (202.0, 178.0, 151.0),
];
const STOPS_PASTEL: Stops = [
    (255.0, 156.0, 210.0),
    (203.0, 190.0, 255.0),
    (217.0, 236.0, 255.0),
];
const STOPS_CAPPUCCINO: Stops = [
    (255.0, 244.0, 230.0),
    (190.0, 155.0, 123.0),
    (201.0, 120.0, 110.0),
];
const STOPS_GRAY: Stops = [
    (240.0, 240.0, 240.0),
    (170.0, 170.0, 170.0),
    (119.0, 119.0, 119.0),
];
const STOPS_OFF_WHITE: Stops = [
    (255.0, 255.0, 242.0),
    (251.0, 247.0, 245.0),
    (249.0, 241.0, 241.0),
];
const STOPS_RED_ORANGE: Stops = [(255.0, 193.0, 0.0), (255.0, 116.0, 0.0), (255.0, 0.0, 0.0)];
const STOPS_SNOW_ICE: Stops = [
    (255.0, 255.0, 255.0),
    (134.0, 214.0, 216.0),
    (32.0, 195.0, 208.0),
];

pub const COMPACT_ROWS: usize = 30;

const COMPACT_COLUMNS: usize = LOGO_WIDTH + GAP.len() + 31;

pub fn compact(columns: usize, tall: bool) -> bool {
    columns < COMPACT_COLUMNS || !tall
}

pub fn wordmark(version: &str, elapsed: Option<std::time::Duration>) -> String {
    let truecolor = truecolor();
    let mut out = String::new();
    for (i, c) in WORD.chars().enumerate() {
        let (r, g, b) = gradient(i as f32 / (WORD.len() - 1) as f32);
        let (r, g, b) = elapsed.map_or((r, g, b), |elapsed| {
            highlight::color((r, g, b), i, WORD.len(), elapsed)
        });
        out.push_str(&format!("{BOLD}{}{c}", color(r, g, b, truecolor)));
    }
    format!("{out}{RESET} {DIM}{version}{RESET}")
}

const WORD: &str = "killi";

fn flow(frame: usize, across: f32, shift: f32, fade: f32) -> String {
    let drift = frame as f32 * 0.02;
    let t = (across + shift + drift) % 2.0;
    let (r, g, b) = gradient(if t > 1.0 { 2.0 - t } else { t });
    color(r * fade, g * fade, b * fade, truecolor())
}

fn island(inner: String) -> String {
    let ground = SELECT.to_string();
    format!(
        "{ground} {} {RESET}",
        inner.replace(RESET, &format!("{RESET}{ground}"))
    )
}

pub fn working_island(frame: usize, word: &str) -> String {
    island(format!(
        "{}{}{}",
        embers::field(frame, 0),
        action_word(frame, word),
        embers::field(frame, 1)
    ))
}

pub fn steady_island(frame: usize, word: &str) -> String {
    island(format!(
        "{}{}{}",
        embers::field(frame, 0),
        steady_word(frame, word),
        embers::field(frame, 1)
    ))
}

pub fn word_island(frame: usize, word: &str) -> String {
    island(steady_word(frame, word))
}

pub fn action_word(frame: usize, word: &str) -> String {
    let chars: Vec<char> = word.chars().collect();
    let lit = sparkles(frame, chars.len());
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        let appeared = (frame as f32 - 4.0 * i as f32 + 2.0) / 6.0;
        if appeared <= 0.0 {
            out.push_str(&format!("{DIM}·{RESET}"));
            continue;
        }
        let (bold, fade) = match lit.contains(&i) {
            true => (BOLD, 1.0),
            false => ("", appeared.clamp(0.0, 1.0) * 0.75 + 0.25),
        };
        out.push_str(bold);
        out.push_str(&flow(
            frame,
            i as f32 / (chars.len() - 1).max(1) as f32,
            0.5,
            fade,
        ));
        out.push(*c);
        out.push_str(RESET);
    }
    out
}

pub fn steady_word(frame: usize, word: &str) -> String {
    let chars: Vec<char> = word.chars().collect();
    let lit = sparkles(frame, chars.len());
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        let bold = match lit.contains(&i) {
            true => BOLD,
            false => "",
        };
        out.push_str(bold);
        out.push_str(&flow(
            frame,
            i as f32 / (chars.len() - 1).max(1) as f32,
            0.5,
            1.0,
        ));
        out.push(*c);
        out.push_str(RESET);
    }
    out
}

fn sparkles(frame: usize, len: usize) -> [usize; 2] {
    let len = len.max(1);
    [frame % len, len - 1 - (frame / 2) % len]
}

pub fn bar(fraction: f32, cells: usize) -> String {
    let truecolor = truecolor();
    let filled = (fraction.clamp(0.0, 1.0) * cells as f32).round() as usize;
    let mut out = String::new();
    for i in 0..filled {
        let (r, g, b) = gradient(i as f32 / (cells - 1).max(1) as f32);
        out.push_str(&color(r, g, b, truecolor));
        out.push('━');
    }
    if filled < cells {
        out.push_str(&format!("{FAINT}{}", "─".repeat(cells - filled)));
    }
    out.push_str(RESET);
    out
}

pub fn render(
    columns: usize,
    side: &[String],
    elapsed: Option<std::time::Duration>,
) -> Vec<String> {
    if columns < LOGO_WIDTH {
        return side.to_vec();
    }
    let truecolor = truecolor();
    let logo: Vec<String> = (0..LOGO_HEIGHT)
        .map(|y| logo_row(y, truecolor, elapsed))
        .collect();
    let room = columns.saturating_sub(LOGO_WIDTH + GAP.len());
    if room < 24 || side.iter().any(|line| width(line) > room) && room < 40 {
        return logo.into_iter().chain(side.iter().cloned()).collect();
    }
    let mut rows = logo;
    let top = (LOGO_HEIGHT - side.len().min(LOGO_HEIGHT)) / 2;
    for (i, line) in side.iter().enumerate() {
        match rows.get_mut(i + top) {
            Some(row) => row.push_str(&format!("{GAP}{}", super::fit(line, room))),
            None => rows.push(format!(
                "{}{GAP}{}",
                " ".repeat(LOGO_WIDTH),
                super::fit(line, room)
            )),
        }
    }
    rows
}

fn lit(y: usize, x: usize) -> bool {
    WORDMARK
        .get(y)
        .is_some_and(|row| row.as_bytes().get(x) == Some(&b'#'))
}

type Pixel = Option<(f32, f32, f32)>;

fn pixel(y: usize, x: usize, row: usize, elapsed: Option<std::time::Duration>) -> Pixel {
    let (across, shade) = if lit(y, x) {
        (x, 1.0)
    } else if x > 0 && y > 0 && lit(y - 1, x - 1) {
        (x - 1, SHADE)
    } else {
        return None;
    };
    let (r, g, b) = gradient(across as f32 / (FACE_WIDTH - 1) as f32);
    let base = (r * shade, g * shade, b * shade);
    Some(elapsed.map_or(base, |elapsed| {
        highlight::color(
            base,
            x + LOGO_HEIGHT - 1 - row,
            LOGO_WIDTH + LOGO_HEIGHT - 1,
            elapsed,
        )
    }))
}

fn logo_row(y: usize, truecolor: bool, elapsed: Option<std::time::Duration>) -> String {
    let mut out = String::new();
    let ink = |(r, g, b)| color(r, g, b, truecolor);
    for x in 0..LOGO_WIDTH {
        let upper = pixel(2 * y, x, y, elapsed);
        let lower = pixel(2 * y + 1, x, y, elapsed);
        match (upper, lower) {
            (None, None) => out.push_str(RESET),
            (None, Some(lower)) => out.push_str(&ink(lower)),
            (Some(upper), None) => out.push_str(&ink(upper)),
            (Some(upper), Some(lower)) if upper == lower => out.push_str(&ink(upper)),
            (Some(upper), Some((r, g, b))) => {
                out.push_str(&ink(upper));
                out.push_str(&ground(r, g, b, truecolor));
            }
        }
        out.push(match (upper, lower) {
            (None, None) => ' ',
            (None, Some(_)) => '▄',
            (Some(_), None) => '▀',
            (Some(upper), Some(lower)) if upper == lower => '█',
            (Some(_), Some(_)) => '▀',
        });
    }
    out.push_str(RESET);
    out
}

fn gradient(t: f32) -> (f32, f32, f32) {
    let stops = match text::skin_name() {
        "batman" => &STOPS_BATMAN,
        "iced-coffee" => &STOPS_ICED_COFFEE,
        "creamery-station" => &STOPS_CREAMERY,
        "pastel-tweencore" => &STOPS_PASTEL,
        "cappuccino" => &STOPS_CAPPUCCINO,
        "shades-of-gray" => &STOPS_GRAY,
        "off-white" => &STOPS_OFF_WHITE,
        "red-orange" => &STOPS_RED_ORANGE,
        "snow-and-ice" => &STOPS_SNOW_ICE,
        _ if is_light() => &STOPS_LIGHT,
        _ => &STOPS_DARK,
    };
    blend(stops, t)
}

fn blend(stops: &Stops, t: f32) -> (f32, f32, f32) {
    let t = t.clamp(0.0, 1.0) * (stops.len() - 1) as f32;
    let i = (t.floor() as usize).min(stops.len() - 2);
    let f = t - i as f32;
    let (a, b) = (stops[i], stops[i + 1]);
    (
        a.0 + (b.0 - a.0) * f,
        a.1 + (b.1 - a.1) * f,
        a.2 + (b.2 - a.2) * f,
    )
}

fn color(r: f32, g: f32, b: f32, truecolor: bool) -> String {
    sgr(38, r, g, b, truecolor)
}

fn ground(r: f32, g: f32, b: f32, truecolor: bool) -> String {
    sgr(48, r, g, b, truecolor)
}

fn sgr(layer: u8, r: f32, g: f32, b: f32, truecolor: bool) -> String {
    if truecolor {
        return format!("\x1b[{layer};2;{};{};{}m", r as u8, g as u8, b as u8);
    }
    let level = |v: f32| (v / 255.0 * 5.0).round() as u8;
    format!(
        "\x1b[{layer};5;{}m",
        16 + 36 * level(r) + 6 * level(g) + level(b)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logo_rows_are_all_one_width_and_carry_their_bevel() {
        let logo = render(LOGO_WIDTH + GAP.len(), &[], None);
        assert_eq!(logo.len(), LOGO_HEIGHT);
        assert!(logo.iter().all(|row| width(row) == LOGO_WIDTH));
        assert!(
            logo.iter()
                .all(|row| unstyled(row).chars().all(|c| " ▀▄█".contains(c)))
        );
        assert!(unstyled(&logo[0]).starts_with("███▄"));
        assert!(
            unstyled(&logo[LOGO_HEIGHT - 1]).starts_with("▀▀▀█"),
            "the bevel sits one pixel below and right of the face"
        );
        let under_upper_half = |rest: &str| {
            rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == ';')
                .starts_with("m▀")
        };
        assert!(
            logo.iter()
                .all(|row| row.split("\x1b[48").skip(1).all(under_upper_half)),
            "a ground only ever shows under an upper half block"
        );
    }

    #[test]
    fn the_large_logo_spells_uppercase_killi() {
        assert_eq!(LOGO_HEIGHT, 10);
        assert_eq!(LOGO_WIDTH, 37);
        assert_eq!(COMPACT_COLUMNS, 72);
        assert_eq!(WORDMARK.len(), 19);
        assert!(WORDMARK.iter().all(|row| row.len() == FACE_WIDTH));
        for y in 0..WORDMARK.len() {
            for x in [8, 9, 15, 16, 22, 23, 29, 30] {
                assert!(!lit(y, x), "letter gap at ({x}, {y})");
            }
        }
        assert!((0..19).all(|y| lit(y, 0) && lit(y, 1) && lit(y, 2)));
        assert!(lit(0, 7) && lit(18, 7) && lit(9, 3) && !lit(0, 4) && !lit(18, 4));
        for start in [10, 31] {
            assert!((start..start + 5).all(|x| lit(0, x) && lit(18, x)));
            assert!((start + 1..start + 4).all(|x| lit(8, x)));
            assert!(!lit(8, start) && !lit(8, start + 4));
        }
        for start in [17, 24] {
            assert!((0..19).all(|y| lit(y, start) && lit(y, start + 1)));
            assert!((start..start + 5).all(|x| lit(18, x)));
            assert!(!lit(8, start + 3));
        }
    }

    fn with_dots(line: &str) -> String {
        unstyled(line)
            .chars()
            .map(|c| match c {
                '\u{2800}'..='\u{28ff}' => '·',
                _ => c,
            })
            .collect()
    }

    fn strip(cells: &[char]) -> bool {
        cells.iter().all(|c| matches!(c, ' ' | '·')) && cells.contains(&'·')
    }

    #[test]
    fn the_islands_are_always_the_same_width_and_carry_their_ground() {
        for frame in 0..200 {
            assert_eq!(
                width(&working_island(frame, "downloading")),
                1 + 2 * embers::FIELD + 11 + 1,
                "frame {frame}"
            );
            assert_eq!(
                width(&steady_island(frame, "contrapposto")),
                1 + 2 * embers::FIELD + 12 + 1,
                "frame {frame}"
            );
        }
        let ground = SELECT.to_string();
        let island = working_island(30, "thinking");
        assert!(
            island.starts_with(&ground) && island.ends_with(RESET),
            "{island:?}"
        );
        assert!(
            island.matches(&ground).count() > 1,
            "the ground is reapplied inside: {island:?}"
        );
        let field = embers::FIELD;
        for island in [
            with_dots(&working_island(48, "checking")),
            with_dots(&steady_island(0, "checking")),
        ] {
            let cells: Vec<char> = island.chars().collect();
            assert_eq!(cells.first(), Some(&' '), "{island:?}");
            assert_eq!(cells.last(), Some(&' '), "{island:?}");
            assert!(strip(&cells[1..1 + field]), "{island:?}");
            assert!(
                strip(&cells[1 + field + "checking".len()..1 + field + "checking".len() + field]),
                "{island:?}"
            );
            assert!(island.contains("checking"), "{island:?}");
        }
        assert_eq!(unstyled(&word_island(0, "checking")), " checking ");
    }

    #[test]
    fn the_words_fade_in_or_show_whole_and_keep_their_width() {
        for frame in 0..60 {
            assert_eq!(width(&action_word(frame, "thinking")), 8, "frame {frame}");
            assert_eq!(
                width(&steady_word(frame, "chiaroscuro")),
                "chiaroscuro".len(),
                "frame {frame}"
            );
        }
        assert!(action_word(0, "thinking").contains('·'));
        assert!(!action_word(30, "thinking").contains('·'));
        assert!(
            !steady_word(0, "chiaroscuro").contains('·'),
            "the whole word shows at once"
        );
    }

    #[test]
    fn two_sparkles_cross_the_action_and_snapshot_words() {
        for frame in 60..84 {
            for styled in [
                action_word(frame, "thinking"),
                steady_word(frame, "thinking"),
            ] {
                assert_eq!(
                    sweep_letters(&styled),
                    lit_letters("thinking", frame),
                    "frame {frame}: two sparkles, one where they meet"
                );
            }
            assert_eq!(
                sweep_letters(&steady_word(frame, "chiaroscuro")),
                lit_letters("chiaroscuro", frame),
                "frame {frame}"
            );
        }

        let apart = (60..84)
            .filter(|&frame| sweep_letters(&steady_word(frame, "thinking")).len() == 2)
            .count();
        assert!(apart > 12, "the sparkles rarely part: {apart}/24");
    }

    fn lit_letters(word: &str, frame: usize) -> Vec<char> {
        let lit = sparkles(frame, word.chars().count());
        word.chars()
            .enumerate()
            .filter(|(i, _)| lit.contains(i))
            .map(|(_, c)| c)
            .collect()
    }

    fn sweep_letters(styled: &str) -> Vec<char> {
        styled
            .match_indices(BOLD)
            .map(|(at, _)| {
                let mut chars = styled[at + BOLD.len()..].chars();
                while let Some(c) = chars.next() {
                    if c == '\x1b' {
                        chars.by_ref().find(char::is_ascii_alphabetic);
                    } else {
                        return c;
                    }
                }
                panic!("no letter after the highlight");
            })
            .collect()
    }

    fn unstyled(line: &str) -> String {
        let mut out = String::new();
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                chars.by_ref().find(char::is_ascii_alphabetic);
            } else {
                out.push(c);
            }
        }
        out
    }

    #[test]
    fn the_bar_fills_from_the_left_and_keeps_its_width() {
        for cells in [1, 8, 24] {
            for step in 0..=10 {
                assert_eq!(width(&bar(step as f32 / 10.0, cells)), cells);
            }
        }
        assert_eq!(bar(0.0, 4).matches('─').count(), 4);
        assert_eq!(bar(1.0, 4).matches('━').count(), 4);
        assert_eq!(
            (
                bar(0.5, 4).matches('━').count(),
                bar(0.5, 4).matches('─').count()
            ),
            (2, 2)
        );
        assert_eq!(bar(7.0, 4), bar(1.0, 4), "past full is full");
    }

    #[test]
    fn the_logo_gives_way_to_the_wordmark_in_a_small_window() {
        assert!(!compact(118, true));
        assert!(compact(118, false), "too few rows for the full logo");
        assert!(
            compact(COMPACT_COLUMNS - 1, true),
            "too narrow for the text beside it"
        );
        assert!(!compact(COMPACT_COLUMNS, true));
        let mark = wordmark("0.3.0", None);
        assert_eq!(width(&mark), WORD.len() + 1 + 5);
        assert!(mark.contains(BOLD) && mark.ends_with(RESET));
    }

    #[test]
    fn the_gradient_starts_at_lagoon_and_deepens_for_a_light_terminal() {
        assert_eq!(
            blend(&STOPS_DARK, 0.0),
            (69.0, 139.0, 134.0),
            "the muted lagoon"
        );
        assert_eq!(blend(&STOPS_DARK, 1.0), STOPS_DARK[2]);
        assert_eq!(blend(&STOPS_DARK, 0.5), STOPS_DARK[1]);
        assert_eq!(
            blend(&STOPS_LIGHT, 7.0),
            STOPS_LIGHT[2],
            "past the end is the end"
        );
        let brightness = |(r, g, b): (f32, f32, f32)| r + g + b;
        assert!(
            STOPS_LIGHT
                .iter()
                .zip(STOPS_DARK)
                .all(|(light, dark)| brightness(*light) < brightness(dark))
        );
    }

    #[test]
    fn the_compact_wordmark_takes_the_same_sweep_and_settles() {
        let still = wordmark("0.3.0", None);
        let frame = wordmark("0.3.0", Some(std::time::Duration::from_millis(850)));
        assert_ne!(frame, still);
        assert_eq!(width(&frame), width(&still));
        assert_eq!(unstyled(&frame), unstyled(&still));
        assert_eq!(wordmark("0.3.0", Some(HIGHLIGHT_DURATION)), still);
    }

    #[test]
    fn the_highlight_keeps_the_layout_and_settles_back() {
        let side = vec!["killi 0.2.2".to_string(), "model  m".to_string()];
        let still = render(100, &side, None);
        for millis in [0, 350, 700, 1_100, 1_500, 1_900] {
            let frame = render(100, &side, Some(std::time::Duration::from_millis(millis)));
            assert_eq!(
                frame.iter().map(|row| unstyled(row)).collect::<Vec<_>>(),
                still.iter().map(|row| unstyled(row)).collect::<Vec<_>>(),
                "{millis}ms"
            );
            assert!(frame.iter().all(|row| width(row) <= 100));
            assert!(frame[4].ends_with(&side[0]));
            assert!(frame[5].ends_with(&side[1]));
            assert_eq!(frame.len(), still.len());
        }
        assert_ne!(
            render(100, &side, Some(std::time::Duration::from_millis(700))),
            still
        );
        assert_eq!(render(100, &side, Some(HIGHLIGHT_DURATION)), still);
        assert_eq!(
            render(
                100,
                &side,
                Some(HIGHLIGHT_DURATION + std::time::Duration::from_secs(1))
            ),
            still
        );
        assert_eq!(
            render(20, &side, Some(std::time::Duration::from_millis(700))),
            side
        );
    }

    #[test]
    fn side_lines_sit_beside_the_logo_or_under_it() {
        let side = vec!["killi 0.2.2".to_string(), "model  m".to_string()];
        let wide = render(110, &side, None);
        assert_eq!(wide.len(), LOGO_HEIGHT);
        assert!(wide[4].ends_with("killi 0.2.2") && wide[5].ends_with("model  m"));
        assert!(wide.iter().all(|row| width(row) <= 110));
        let narrow = render(LOGO_WIDTH + 2, &side, None);
        assert_eq!(narrow.len(), LOGO_HEIGHT + 2);
        assert_eq!(narrow[LOGO_HEIGHT], "killi 0.2.2");
        assert_eq!(render(20, &side, None), side);
    }
}
