//! Colour picker formats: HEX, RGB and HSL text for a picked pixel.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Format {
    Hex,
    Rgb,
    Hsl,
}

pub const FORMATS: [Format; 3] = [Format::Hex, Format::Rgb, Format::Hsl];

impl Format {
    /// The value stored in settings.json.
    pub fn id(self) -> &'static str {
        match self {
            Format::Hex => "hex",
            Format::Rgb => "rgb",
            Format::Hsl => "hsl",
        }
    }

    pub fn from_id(id: &str) -> Format {
        FORMATS.into_iter().find(|f| f.id().eq_ignore_ascii_case(id.trim())).unwrap_or(Format::Hex)
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Hex => "HEX",
            Format::Rgb => "RGB",
            Format::Hsl => "HSL",
        }
    }

    pub fn next(self) -> Format {
        let i = FORMATS.iter().position(|&f| f == self).unwrap_or(0);
        FORMATS[(i + 1) % FORMATS.len()]
    }
}

/// `#C3CF9F`, `rgb(195, 207, 159)` or `hsl(75, 33%, 72%)`.
pub fn format(rgb: [u8; 3], f: Format) -> String {
    let [r, g, b] = rgb;
    match f {
        Format::Hex => format!("#{r:02X}{g:02X}{b:02X}"),
        Format::Rgb => format!("rgb({r}, {g}, {b})"),
        Format::Hsl => {
            let (h, s, l) = hsl(rgb);
            format!("hsl({h}, {s}%, {l}%)")
        }
    }
}

/// Hue in degrees, saturation and lightness in percent, rounded.
fn hsl([r, g, b]: [u8; 3]) -> (u32, u32, u32) {
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < 1e-6 {
        return (0, 0, (l * 100.0).round() as u32);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    let h = (h * 60.0).round() as u32 % 360;
    (h, (s * 100.0).round() as u32, (l * 100.0).round() as u32)
}

/// The pixel at (x, y) of a top-down BGRA image, as RGB.
pub fn pixel(px: &[u8], width: u32, x: u32, y: u32) -> Option<[u8; 3]> {
    let i = ((y as usize * width as usize) + x as usize) * 4;
    let p = px.get(i..i + 3)?;
    Some([p[2], p[1], p[0]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        let c = [195, 207, 159];
        assert_eq!(format(c, Format::Hex), "#C3CF9F");
        assert_eq!(format(c, Format::Rgb), "rgb(195, 207, 159)");
        assert_eq!(format(c, Format::Hsl), "hsl(75, 33%, 72%)");
        assert_eq!(format([255, 0, 0], Format::Hsl), "hsl(0, 100%, 50%)");
        assert_eq!(format([255, 0, 128], Format::Hsl), "hsl(330, 100%, 50%)");
        assert_eq!(format([128, 128, 128], Format::Hsl), "hsl(0, 0%, 50%)");
        assert_eq!(format([0, 0, 0], Format::Hex), "#000000");
    }

    #[test]
    fn ids() {
        assert_eq!(Format::from_id("RGB"), Format::Rgb);
        assert_eq!(Format::from_id("nope"), Format::Hex);
        assert_eq!(Format::Hsl.next(), Format::Hex);
    }

    #[test]
    fn reads_bgra() {
        // Two pixels: blue, then (10, 20, 30).
        let px = [255, 0, 0, 255, 30, 20, 10, 255];
        assert_eq!(pixel(&px, 2, 0, 0), Some([0, 0, 255]));
        assert_eq!(pixel(&px, 2, 1, 0), Some([10, 20, 30]));
        assert_eq!(pixel(&px, 2, 0, 1), None);
    }
}
