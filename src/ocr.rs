//! Text from screen: read the text in a captured region with Windows' own
//! offline OCR (Windows.Media.Ocr), on a background thread.
//!
//! The engine uses the OCR languages that come with your Windows display
//! languages. Nothing leaves the PC.

use std::sync::Mutex;

use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// The text found (possibly empty), or why reading failed.
pub type Outcome = Result<String, String>;

static RESULT: Mutex<Option<Outcome>> = Mutex::new(None);

/// Selections shorter than this are scaled up first: OCR reads small UI
/// text much better at twice the size.
const SMALL: u32 = 120;

/// Read the text in a top-down BGRA image, then post `msg` to `hwnd`.
/// Collect the outcome with [`take`].
pub fn read(w: u32, h: u32, px: Vec<u8>, hwnd: HWND, msg: u32) {
    let target = hwnd.0 as isize;
    std::thread::spawn(move || {
        let r = recognize(w, h, &px);
        if let Err(e) = &r {
            log!("ocr: {e}");
        }
        *RESULT.lock().unwrap() = Some(r);
        unsafe {
            let _ = PostMessageW(Some(HWND(target as _)), msg, WPARAM(0), LPARAM(0));
        }
    });
}

pub fn take() -> Option<Outcome> {
    RESULT.lock().unwrap().take()
}

fn recognize(w: u32, h: u32, px: &[u8]) -> Outcome {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    let engine =
        OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| "Windows has no text recognition for your languages".to_string())?;
    let max = OcrEngine::MaxImageDimension().unwrap_or(2600).max(100);
    let (nw, nh) = scaled_size(w, h, max);
    let scaled;
    let px = if (nw, nh) == (w, h) {
        px
    } else {
        scaled = resize(px, w, h, nw, nh);
        &scaled
    };
    let err = |e: windows::core::Error| e.message().to_string();
    let writer = DataWriter::new().map_err(err)?;
    writer.WriteBytes(px).map_err(err)?;
    let buffer = writer.DetachBuffer().map_err(err)?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, nw as i32, nh as i32).map_err(err)?;
    let result = engine.RecognizeAsync(&bitmap).and_then(|op| op.join()).map_err(err)?;
    let lines: Vec<String> = result.Lines().map_err(err)?.into_iter().filter_map(|l| l.Text().ok()).map(|t| t.to_string()).collect();
    Ok(join_lines(&lines))
}

/// Twice the size for small selections, smaller for ones past the engine's
/// limit, otherwise unchanged.
fn scaled_size(w: u32, h: u32, max: u32) -> (u32, u32) {
    let big = w.max(h);
    if big > max {
        let f = max as f32 / big as f32;
        return (((w as f32 * f) as u32).max(1), ((h as f32 * f) as u32).max(1));
    }
    if h < SMALL && big * 2 <= max {
        return (w * 2, h * 2);
    }
    (w, h)
}

/// Bilinear resize of top-down BGRA.
fn resize(px: &[u8], w: u32, h: u32, nw: u32, nh: u32) -> Vec<u8> {
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    let sx = w as f32 / nw as f32;
    let sy = h as f32 / nh as f32;
    let at = |x: u32, y: u32, c: usize| px[((y * w + x) * 4) as usize + c] as f32;
    for y in 0..nh {
        let fy = ((y as f32 + 0.5) * sy - 0.5).clamp(0.0, (h - 1) as f32);
        let (y0, ty) = (fy as u32, fy.fract());
        let y1 = (y0 + 1).min(h - 1);
        for x in 0..nw {
            let fx = ((x as f32 + 0.5) * sx - 0.5).clamp(0.0, (w - 1) as f32);
            let (x0, tx) = (fx as u32, fx.fract());
            let x1 = (x0 + 1).min(w - 1);
            let i = ((y * nw + x) * 4) as usize;
            for c in 0..4 {
                let top = at(x0, y0, c) * (1.0 - tx) + at(x1, y0, c) * tx;
                let bottom = at(x0, y1, c) * (1.0 - tx) + at(x1, y1, c) * tx;
                out[i + c] = (top * (1.0 - ty) + bottom * ty).round() as u8;
            }
        }
    }
    out
}

/// One line of text per OCR line, without blank lines around them.
pub fn join_lines(lines: &[String]) -> String {
    lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins() {
        let lines = vec!["  Hello world ".to_string(), String::new(), "second".to_string()];
        assert_eq!(join_lines(&lines), "Hello world\nsecond");
        assert_eq!(join_lines(&[]), "");
    }

    #[test]
    fn sizes() {
        assert_eq!(scaled_size(300, 40, 2600), (600, 80));
        assert_eq!(scaled_size(800, 400, 2600), (800, 400));
        assert_eq!(scaled_size(5200, 1000, 2600), (2600, 500));
        assert_eq!(scaled_size(2000, 50, 2600), (2000, 50));
    }

    #[test]
    fn resizes() {
        // 1×1 white to 2×2 stays white; 2×1 black/white to 4×1 keeps the ends.
        let white = [255u8; 4];
        assert_eq!(resize(&white, 1, 1, 2, 2), vec![255u8; 16]);
        let bw = [0, 0, 0, 255, 255, 255, 255, 255];
        let out = resize(&bw, 2, 1, 4, 1);
        assert_eq!(out[0], 0);
        assert_eq!(out[12], 255);
    }
}
