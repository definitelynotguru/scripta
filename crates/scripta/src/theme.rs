//! Theme system: the massCode palette, light/dark dispatch, community-theme
//! override palettes, and editor token overrides. Extracted from main.rs —
//! pure styling data and logic, depended on by every render module.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::LazyLock;

use rune::Color;


pub(crate) struct Mc {
    pub(crate) app_bg: Color,
    pub(crate) rail: Color,
    pub(crate) sidebar: Color,
    pub(crate) list: Color,
    pub(crate) editor: Color,
    pub(crate) border: Color,
    pub(crate) hover: Color,
    pub(crate) selected: Color,
    pub(crate) text: Color,
    pub(crate) text_strong: Color,
    pub(crate) muted: Color,
    pub(crate) faint: Color,
    pub(crate) accent: Color,
    pub(crate) success: Color,
    pub(crate) danger: Color,
}

pub(crate) fn channel(v: u8) -> f32 {
    let v = v as f32 / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color {
        r: channel(r),
        g: channel(g),
        b: channel(b),
        a: 1.0,
    }
}

// massCode's exact dark palette: upstream styles.css oklch tokens converted to
// sRGB — background oklch(24.78%), foreground 75%, primary oklch(50% .19 260),
// muted-foreground 60%, accent 32%, border 30%, destructive/success verbatim.
pub(crate) static MC_DARK: LazyLock<Mc> = LazyLock::new(|| Mc {
    app_bg: rgb(33, 33, 33),
    rail: rgb(33, 33, 33),
    sidebar: rgb(33, 33, 33),
    list: rgb(38, 38, 38),
    editor: rgb(33, 33, 33),
    border: rgb(46, 46, 46),
    hover: rgb(42, 42, 42),
    selected: rgb(51, 51, 51),
    text: rgb(174, 174, 174),
    text_strong: rgb(238, 238, 238),
    muted: rgb(128, 128, 128),
    faint: rgb(105, 105, 105),
    accent: rgb(17, 91, 205),
    success: rgb(101, 226, 135),
    danger: rgb(255, 100, 103),
});

// massCode's exact light palette: foreground oklch(20%), accent 92%,
// border 90%, muted 97%, destructive/success verbatim oklch conversions.
pub(crate) static MC_LIGHT: LazyLock<Mc> = LazyLock::new(|| Mc {
    app_bg: rgb(255, 255, 255),
    rail: rgb(255, 255, 255),
    sidebar: rgb(255, 255, 255),
    list: rgb(250, 250, 250),
    editor: rgb(255, 255, 255),
    border: rgb(222, 222, 222),
    hover: rgb(242, 242, 242),
    selected: rgb(228, 228, 228),
    text: rgb(22, 22, 22),
    text_strong: rgb(22, 22, 22),
    muted: rgb(128, 128, 128),
    faint: rgb(165, 165, 165),
    accent: rgb(17, 91, 205),
    success: rgb(64, 216, 114),
    danger: rgb(231, 0, 11),
});

pub(crate) static MC_IS_DARK: AtomicBool = AtomicBool::new(true);

pub(crate) fn mc_is_dark() -> bool {
    MC_IS_DARK.load(Ordering::Relaxed)
}

pub(crate) struct McDispatch;

/// A community theme overrides the built-in palette wholesale: the override
/// palette is derived from the base matching the theme's type (light/dark)
/// with the theme's CSS tokens mapped onto MC's fields, then leaked so the
/// static dispatch can return plain references. Themes apply at most a handful
/// of times per session, so the leak is bounded and trivial.
pub(crate) static MC_OVERRIDE: std::sync::Mutex<Option<&'static Mc>> = std::sync::Mutex::new(None);
pub(crate) static EDITOR_TOKEN_OVERRIDE: std::sync::Mutex<Option<std::collections::HashMap<String, Color>>> =
    std::sync::Mutex::new(None);
pub(crate) static HIGHLIGHT_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn scripta_config_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|home| home.join(".config/scripta"))
}

fn build_override_palette(
    theme_type: &str,
    colors: &std::collections::BTreeMap<String, String>,
) -> Mc {
    let base = if theme_type == "light" {
        &*MC_LIGHT
    } else {
        &*MC_DARK
    };
    let mut palette = Mc {
        app_bg: base.app_bg,
        rail: base.rail,
        sidebar: base.sidebar,
        list: base.list,
        editor: base.editor,
        border: base.border,
        hover: base.hover,
        selected: base.selected,
        text: base.text,
        text_strong: base.text_strong,
        muted: base.muted,
        faint: base.faint,
        accent: base.accent,
        success: base.success,
        danger: base.danger,
    };
    let color = |key: &str| -> Option<Color> {
        colors
            .get(key)
            .and_then(|value| scripta_core::community_themes::css_color_to_rgba(value))
            .map(|(r, g, b, _)| rgb(r, g, b))
    };
    if let Some(background) = color("background") {
        palette.app_bg = background;
        palette.rail = background;
        palette.sidebar = background;
        palette.editor = background;
    }
    if let Some(card) = color("card") {
        palette.list = card;
        palette.hover = card;
    }
    if let Some(popover) = color("popover") {
        palette.selected = popover;
    } else if let Some(card) = color("card") {
        palette.selected = card;
    }
    if let Some(foreground) = color("foreground") {
        palette.text = foreground;
        palette.text_strong = foreground;
    }
    if let Some(muted) = color("mutedForeground").or_else(|| color("muted-foreground")) {
        palette.muted = muted;
        palette.faint = muted;
    }
    if let Some(primary) = color("primary") {
        palette.accent = primary;
    }
    if let Some(border) = color("border") {
        palette.border = border;
    }
    palette
}

pub(crate) static APPLIED_COMMUNITY_THEME: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
pub(crate) fn apply_community_theme_tracked(id: Option<&str>) {
    apply_community_theme(id);
    *APPLIED_COMMUNITY_THEME.lock().unwrap() = id.map(str::to_string);
}
pub(crate) fn apply_community_theme(id: Option<&str>) {
    let palette = id.and_then(|id| {
        let dir = scripta_config_dir()?.join("themes");
        let themes = scripta_core::community_themes::CommunityThemes::open(dir).ok()?;
        let meta = themes.installed().into_iter().find(|meta| meta.id == id)?;
        let colors = themes.colors(id)?;
        if let Some(editor_colors) = themes.editor_colors(id) {
            let parsed: std::collections::HashMap<String, Color> = editor_colors
                .iter()
                .filter_map(|(token, value)| {
                    let key = token.strip_prefix("editor-")?;
                    parse_hex_rgb(value).map(|color| (key.to_string(), color))
                })
                .collect();
            *EDITOR_TOKEN_OVERRIDE.lock().unwrap() = (!parsed.is_empty()).then_some(parsed);
        } else {
            *EDITOR_TOKEN_OVERRIDE.lock().unwrap() = None;
        }
        Some(build_override_palette(&meta.theme_type, &colors))
    });
    if palette.is_none() {
        *EDITOR_TOKEN_OVERRIDE.lock().unwrap() = None;
    }
    let leaked: Option<&'static Mc> = palette.map(|palette| &*Box::leak(Box::new(palette)));
    *MC_OVERRIDE.lock().unwrap() = leaked;
    HIGHLIGHT_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

impl std::ops::Deref for McDispatch {
    type Target = Mc;

    fn deref(&self) -> &Mc {
        if let Some(override_palette) = *MC_OVERRIDE.lock().unwrap() {
            return override_palette;
        }
        if mc_is_dark() { &MC_DARK } else { &MC_LIGHT }
    }
}

pub(crate) static MC: McDispatch = McDispatch;

pub(crate) fn parse_hex_rgb(value: &str) -> Option<Color> {
    let value = value.trim();
    if let Some((prefix, inner)) = value.to_lowercase().split_once('(') {
        let inner = inner.trim_end_matches(')');
        let parts: Vec<f32> = inner
            .split(',')
            .filter_map(|part| part.trim().trim_end_matches('%').parse::<f32>().ok())
            .collect();
        return match prefix.trim() {
            "hsl" | "hsla" if parts.len() >= 3 => {
                let (r, g, b) = hsl_to_rgb(parts[0], parts[1] / 100.0, parts[2] / 100.0);
                Some(rgb(r, g, b))
            }
            "rgb" | "rgba" if parts.len() >= 3 => {
                Some(rgb(parts[0] as u8, parts[1] as u8, parts[2] as u8))
            }
            _ => None,
        };
    }
    let hex = value.trim_start_matches('#');
    if hex.len() < 6 {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some(rgb(r, g, b))
}

pub(crate) fn hsl_to_rgb(hue: f32, saturation: f32, lightness: f32) -> (u8, u8, u8) {
    let c = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let h = (hue / 60.0).rem_euclid(6.0);
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let (r, g, b) = match h as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = lightness - c / 2.0;
    (
        ((r + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

pub(crate) fn hsv_to_rgb(hue: f32, saturation: f32, value: f32) -> (u8, u8, u8) {
    let c = value * saturation;
    let h = (hue / 60.0).rem_euclid(6.0);
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let (r, g, b) = match h as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = value - c;
    (
        ((r + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    )
}

pub(crate) fn rgb_to_hsl_hsv(r: u8, g: u8, b: u8) -> ((f32, f32, f32), (f32, f32, f32)) {
    let (rf, gf, bf) = (
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
    );
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;
    let lightness = (max + min) / 2.0;
    let hue = if delta == 0.0 {
        0.0
    } else if max == rf {
        60.0 * (((gf - bf) / delta) % 6.0)
    } else if max == gf {
        60.0 * ((bf - rf) / delta + 2.0)
    } else {
        60.0 * ((rf - gf) / delta + 4.0)
    };
    let hue = hue.rem_euclid(360.0);
    let hsl_saturation = if delta == 0.0 {
        0.0
    } else {
        delta / (1.0 - (2.0 * lightness - 1.0).abs())
    };
    let hsv_saturation = if max == 0.0 { 0.0 } else { delta / max };
    ((hue, hsl_saturation, lightness), (hue, hsv_saturation, max))
}
