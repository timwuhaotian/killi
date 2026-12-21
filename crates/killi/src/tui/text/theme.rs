use std::sync::{OnceLock, RwLock};

use super::super::palette::{self, Ground};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Theme {
    Dark,
    Light,
    Batman,
    IcedCoffee,
    Creamery,
    Pastel,
    Cappuccino,
    Gray,
    OffWhite,
    RedOrange,
    SnowIce,
}

impl Theme {
    pub(super) fn skin_named(name: &str) -> Option<Theme> {
        match name {
            "batman" => Some(Theme::Batman),
            "iced-coffee" => Some(Theme::IcedCoffee),
            "creamery-station" => Some(Theme::Creamery),
            "pastel-tweencore" => Some(Theme::Pastel),
            "cappuccino" => Some(Theme::Cappuccino),
            "shades-of-gray" => Some(Theme::Gray),
            "off-white" => Some(Theme::OffWhite),
            "red-orange" => Some(Theme::RedOrange),
            "snow-and-ice" => Some(Theme::SnowIce),
            _ => None,
        }
    }

    pub(super) fn skin(self) -> Option<usize> {
        match self {
            Theme::Batman => Some(0),
            Theme::IcedCoffee => Some(1),
            Theme::Creamery => Some(2),
            Theme::Pastel => Some(3),
            Theme::Cappuccino => Some(4),
            Theme::Gray => Some(5),
            Theme::OffWhite => Some(6),
            Theme::RedOrange => Some(7),
            Theme::SnowIce => Some(8),
            Theme::Dark | Theme::Light => None,
        }
    }
}

pub const THEMES: &[(&str, &str)] = &[
    ("default", "killi's colors, dark or light with the terminal"),
    ("batman", "signal yellow and olive on slate and black"),
    ("iced-coffee", "sky blue, coral and amber on dark"),
    ("creamery-station", "cream, butter and tan on dark"),
    (
        "pastel-tweencore",
        "pastel pink, lavender and baby blue on dark",
    ),
    ("cappuccino", "cream, tan and rust over coffee browns"),
    ("shades-of-gray", "grays only, light to dark"),
    ("off-white", "warm whites and ivory on dark"),
    ("red-orange", "amber through orange to red on dark"),
    ("snow-and-ice", "white and ice cyan on dark"),
];

fn normalized(name: &str) -> String {
    name.trim().to_lowercase().replace([' ', '_'], "-")
}

pub fn reads_ground(setting: Option<&str>) -> bool {
    let Some(name) = setting.map(normalized) else {
        return true;
    };
    !matches!(name.as_str(), "dark" | "light") && Theme::skin_named(&name).is_none()
}

static THEME: RwLock<Option<Theme>> = RwLock::new(None);

static BASE: OnceLock<Theme> = OnceLock::new();

pub(super) fn current_theme() -> Theme {
    if let Some(theme) = *THEME.read().expect("theme lock") {
        return theme;
    }
    let theme = *BASE.get_or_init(detect_theme);
    *THEME.write().expect("theme lock") = Some(theme);
    theme
}

pub fn init_theme(setting: Option<&str>, ground: Option<Ground>) {
    let ground = ground.filter(|_| reads_ground(setting));
    let name = setting.map(normalized);
    let skin = name.as_deref().and_then(Theme::skin_named);
    let base = match name.as_deref() {
        Some("dark") => Theme::Dark,
        Some("light") => Theme::Light,
        _ if skin.is_some() => Theme::Dark,
        _ => ground.map_or_else(detect_theme, |ground| theme_for(ground.background)),
    };
    let _ = BASE.set(base);
    *THEME.write().expect("theme lock") = Some(skin.unwrap_or(base));
    palette::init(ground);
}

pub fn skin_name() -> &'static str {
    match current_theme() {
        Theme::Batman => "batman",
        Theme::IcedCoffee => "iced-coffee",
        Theme::Creamery => "creamery-station",
        Theme::Pastel => "pastel-tweencore",
        Theme::Cappuccino => "cappuccino",
        Theme::Gray => "shades-of-gray",
        Theme::OffWhite => "off-white",
        Theme::RedOrange => "red-orange",
        Theme::SnowIce => "snow-and-ice",
        Theme::Dark | Theme::Light => "default",
    }
}

pub fn set_theme(name: &str) -> bool {
    let name = normalized(name);
    let theme = match name.as_str() {
        "default" => *BASE.get_or_init(detect_theme),
        _ => match Theme::skin_named(&name) {
            Some(skin) => skin,
            None => return false,
        },
    };
    *THEME.write().expect("theme lock") = Some(theme);
    true
}

pub(super) fn theme_for((r, g, b): (u8, u8, u8)) -> Theme {
    let luminance = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
    if luminance > 127.5 {
        Theme::Light
    } else {
        Theme::Dark
    }
}

fn detect_theme() -> Theme {
    let background = std::env::var("COLORFGBG")
        .ok()
        .and_then(|v| v.rsplit(';').next().and_then(|bg| bg.parse::<u8>().ok()));
    match background {
        Some(7 | 9..=15) => Theme::Light,
        _ => Theme::Dark,
    }
}

pub fn is_light() -> bool {
    current_theme() == Theme::Light
}

pub fn truecolor() -> bool {
    static TRUECOLOR: OnceLock<bool> = OnceLock::new();
    *TRUECOLOR
        .get_or_init(|| std::env::var("COLORTERM").is_ok_and(|v| v == "truecolor" || v == "24bit"))
}
