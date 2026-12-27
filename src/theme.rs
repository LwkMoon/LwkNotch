//! Colour themes: preset backgrounds with a matching accent, the accent
//! swatches offered in settings, and the Windows accent colour.

use crate::gfx::Color;

pub struct Theme {
    /// Stored in settings.json ("theme").
    pub id: &'static str,
    pub name: &'static str,
    /// Background of the notch (glass uses it with the glass tint as alpha).
    pub bg: Color,
    /// Accent picked together with the theme.
    pub accent: &'static str,
    /// A coloured rim and a soft halo around the notch, in place of the faint
    /// white edge (LwkMoon's gold, like LwkDock).
    pub rim: Option<(Color, Color)>,
    /// Text and icons in place of white (LwkMoon's cream, like LwkDock's menu bar).
    pub ink: Option<Color>,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    rgba(r, g, b, 1.0)
}

const fn rgba(r: u8, g: u8, b: u8, a: f32) -> Color {
    Color::rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a)
}

/// LwkDock's Gold Moon: the amber rim (#F4C877) as strong as on its menu bar,
/// with a faint gold halo (#E9A23D).
/// LwkDock's cream ink (#FFE3B0).
const CREAM: Color = rgb(0xFF, 0xE3, 0xB0);

const GOLD_RIM: (Color, Color) = (rgba(0xF4, 0xC8, 0x77, 0.45), rgba(0xE9, 0xA2, 0x3D, 0.14));

pub const THEMES: &[Theme] = &[
    Theme { id: "midnight", name: "Midnight", bg: rgb(0, 0, 0), accent: "#D97757", rim: None, ink: None },
    // Black and gold, the same as LwkDock's Gold Moon.
    Theme { id: "lwkmoon", name: "LwkMoon", bg: rgb(11, 10, 9), accent: "#E9A23D", rim: Some(GOLD_RIM), ink: Some(CREAM) },
    Theme { id: "graphite", name: "Graphite", bg: rgb(28, 28, 32), accent: "#64D2FF", rim: None, ink: None },
    Theme { id: "ocean", name: "Ocean", bg: rgb(4, 18, 34), accent: "#0A84FF", rim: None, ink: None },
    Theme { id: "forest", name: "Forest", bg: rgb(5, 22, 13), accent: "#30D158", rim: None, ink: None },
    Theme { id: "rose", name: "Rose", bg: rgb(28, 8, 17), accent: "#FF6482", rim: None, ink: None },
    Theme { id: "sunset", name: "Sunset", bg: rgb(30, 14, 4), accent: "#FF9F0A", rim: None, ink: None },
    Theme { id: "lavender", name: "Lavender", bg: rgb(17, 11, 30), accent: "#BF5AF2", rim: None, ink: None },
    Theme { id: "mono", name: "Mono", bg: rgb(0, 0, 0), accent: "#F2F2F7", rim: None, ink: None },
];

/// Accent swatches in settings (a "Windows" swatch follows them).
pub const ACCENTS: &[(&str, &str)] = &[
    ("#D97757", "Claude"),
    ("#0A84FF", "Blue"),
    ("#64D2FF", "Cyan"),
    ("#30D158", "Green"),
    ("#FFD60A", "Yellow"),
    ("#FF9F0A", "Orange"),
    ("#FF6482", "Pink"),
    ("#BF5AF2", "Purple"),
    ("#F2F2F7", "White"),
];

/// Index into `THEMES` for a stored id (unknown ids fall back to Midnight).
pub fn index(id: &str) -> usize {
    THEMES.iter().position(|t| t.id.eq_ignore_ascii_case(id.trim())).unwrap_or(0)
}

pub fn get(id: &str) -> &'static Theme {
    &THEMES[index(id)]
}

impl Theme {
    /// A theme with its own ink keeps its accent for the music too, instead of
    /// the album art's colour (LwkMoon's visualizer and progress bar are gold).
    pub fn music_colour(&self) -> Option<Color> {
        self.ink.and(parse_hex(self.accent))
    }
}

/// "#D97757" → Color.
pub fn parse_hex(s: &str) -> Option<Color> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    let c = |shift: u32| ((v >> shift) & 0xFF) as f32 / 255.0;
    Some(Color::rgba(c(16), c(8), c(0), 1.0))
}

#[cfg(test)]
/// Color → "#RRGGBB".
pub fn to_hex(c: Color) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02X}{:02X}{:02X}", b(c.r), b(c.g), b(c.b))
}

/// Windows stores the accent as 0xAABBGGRR.
fn from_abgr(v: u32) -> Color {
    let c = |shift: u32| ((v >> shift) & 0xFF) as f32 / 255.0;
    Color::rgba(c(0), c(8), c(16), 1.0)
}

/// Make very dark accents readable on the dark notch.
pub fn lift(c: Color) -> Color {
    let l = 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
    if l >= 0.25 {
        return c;
    }
    let t = (0.25 - l) / 0.25 * 0.6;
    Color::rgba(c.r + (1.0 - c.r) * t, c.g + (1.0 - c.g) * t, c.b + (1.0 - c.b) * t, c.a)
}

/// The accent colour picked in Windows (Settings → Personalization → Colors).
/// Read once and again when Windows says it changed: never polled.
pub fn windows_accent() -> Option<Color> {
    use windows::Win32::System::Registry::*;
    use windows::core::w;
    let mut v = 0u32;
    let mut size = 4u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\DWM"),
            w!("AccentColor"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut u32 as *mut _),
            Some(&mut size),
        )
        .ok()
        .ok()?;
    }
    Some(lift(from_abgr(v)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        for (hex, _) in ACCENTS {
            assert_eq!(to_hex(parse_hex(hex).unwrap()), *hex);
        }
        assert!(parse_hex("#12345").is_none());
        assert!(parse_hex("zzzzzz").is_none());
    }

    #[test]
    fn theme_lookup() {
        assert_eq!(get("Ocean").name, "Ocean");
        assert_eq!(get("nope").id, "midnight");
        assert_eq!(to_hex(get("lwkmoon").bg), "#0B0A09");
        assert_eq!(get("lwkmoon").music_colour().map(to_hex).as_deref(), Some("#E9A23D"));
        assert!(get("midnight").music_colour().is_none());
        for t in THEMES {
            assert!(parse_hex(t.accent).is_some(), "{}", t.id);
        }
    }

    #[test]
    fn abgr_order() {
        let c = from_abgr(0xFF0078D7);
        assert_eq!(to_hex(c), "#D77800");
    }

    #[test]
    fn dark_accents_are_lifted() {
        let navy = Color::rgba(0.0, 0.0, 0.3, 1.0);
        let l = lift(navy);
        assert!(l.r > 0.3 && l.b > navy.b);
        let orange = parse_hex("#FF9F0A").unwrap();
        assert_eq!(lift(orange), orange);
    }
}
