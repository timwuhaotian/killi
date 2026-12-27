use std::time::Duration;

pub const DURATION: Duration = Duration::from_millis(2_167);

const TRAVEL: f32 = 100.0 / 60.0;
const SCENE: f32 = 0.7;
const BRIGHTNESS: f32 = 2.8;

type Rgb = (f32, f32, f32);

pub fn color(base: Rgb, group: usize, groups: usize, elapsed: Duration) -> Rgb {
    match strength(group, groups, elapsed) {
        0.0 => base,
        1.0 => brighten(base),
        t => mix(base, brighten(base), t),
    }
}

pub(super) fn strength(group: usize, groups: usize, elapsed: Duration) -> f32 {
    if elapsed >= DURATION {
        return 0.0;
    }
    let local = elapsed.as_secs_f32() - activation(group, groups);
    if !(0.0..SCENE).contains(&local) {
        return 0.0;
    }
    match (local * 30.0) as usize {
        step @ 0..=2 => step as f32 / 3.0,
        3..=11 => 1.0,
        step => 1.0 - (step - 11) as f32 / 3.0,
    }
}

fn activation(group: usize, groups: usize) -> f32 {
    let at = (group as f32 + 1.0) / groups as f32;
    let progress = if at < 0.5 {
        (1.0 - (1.0 - 2.0 * at).powi(2)).sqrt() / 2.0
    } else {
        1.0 - (1.0 - (2.0 * at - 1.0).powi(2)).sqrt() / 2.0
    };
    progress * TRAVEL
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    (
        a.0 + (b.0 - a.0) * t,
        a.1 + (b.1 - a.1) * t,
        a.2 + (b.2 - a.2) * t,
    )
}

fn brighten(rgb: Rgb) -> Rgb {
    let (r, g, b) = (rgb.0 / 255.0, rgb.1 / 255.0, rgb.2 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let lightness = (max + min) / 2.0;
    if max == min {
        let channel = (lightness * BRIGHTNESS).clamp(0.0, 1.0) * 255.0;
        return (channel, channel, channel);
    }
    let delta = max - min;
    let saturation = if lightness > 0.5 {
        delta / (2.0 - max - min)
    } else {
        delta / (max + min)
    };
    let mut hue = if max == r {
        (g - b) / delta + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    };
    hue /= 6.0;
    let lightness = (lightness * BRIGHTNESS).clamp(0.0, 1.0);
    let intensity = if lightness < 0.5 {
        lightness * (1.0 + saturation)
    } else {
        lightness + saturation - lightness * saturation
    };
    let scaled = 2.0 * lightness - intensity;
    (
        channel(scaled, intensity, hue + 1.0 / 3.0) * 255.0,
        channel(scaled, intensity, hue) * 255.0,
        channel(scaled, intensity, hue - 1.0 / 3.0) * 255.0,
    )
}

fn channel(scaled: f32, intensity: f32, hue: f32) -> f32 {
    let hue = hue.rem_euclid(1.0);
    if hue < 1.0 / 6.0 {
        scaled + (intensity - scaled) * 6.0 * hue
    } else if hue < 0.5 {
        intensity
    } else if hue < 2.0 / 3.0 {
        scaled + (intensity - scaled) * (2.0 / 3.0 - hue) * 6.0
    } else {
        scaled
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::banner::{LOGO, LOGO_WIDTH};

    #[test]
    fn the_sweep_starts_at_the_bottom_left_and_ends_at_the_top_right() {
        let groups = LOGO_WIDTH + LOGO.len() - 1;
        assert!(activation(0, groups) > 0.0);
        assert!(activation(0, groups) < activation(groups - 1, groups));
        assert_eq!(activation(groups - 1, groups), TRAVEL);
    }

    #[test]
    fn the_specular_profile_returns_to_each_base_color() {
        for base in [
            (0.0, 0.0, 0.0),
            (100.0, 100.0, 100.0),
            (69.0, 139.0, 134.0),
            (255.0, 255.0, 255.0),
        ] {
            assert_eq!(brighten(base), brighten(base));
            assert_eq!(mix(base, brighten(base), 0.0), base);
            assert_eq!(mix(brighten(base), base, 1.0), base);
        }
        assert_eq!(brighten((0.0, 0.0, 0.0)), (0.0, 0.0, 0.0));
        assert_eq!(brighten((255.0, 255.0, 255.0)), (255.0, 255.0, 255.0));
        let bright = brighten((100.0, 100.0, 100.0));
        assert!((bright.0 - 255.0).abs() < 0.001);
        assert_eq!(bright.0, bright.1);
        assert_eq!(bright.1, bright.2);
    }

    #[test]
    fn a_character_is_base_before_and_after_its_scene() {
        let base = (69.0, 139.0, 134.0);
        let at = Duration::from_secs_f32(activation(0, LOGO_WIDTH + LOGO.len() - 1));
        assert_eq!(
            color(base, 0, LOGO_WIDTH + LOGO.len() - 1, Duration::ZERO),
            base
        );
        assert_ne!(
            color(
                base,
                0,
                LOGO_WIDTH + LOGO.len() - 1,
                at + Duration::from_millis(110)
            ),
            base
        );
        assert_eq!(
            color(
                base,
                0,
                LOGO_WIDTH + LOGO.len() - 1,
                at + Duration::from_secs(1)
            ),
            base
        );
        assert_eq!(color(base, 0, LOGO_WIDTH + LOGO.len() - 1, DURATION), base);
    }
}
