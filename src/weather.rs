//! Current weather for a city you choose, from Open-Meteo (free, no account,
//! no API key). Off until a city is set. Refreshed every 30 minutes at most,
//! and only while the Home tab is in view.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const REFRESH_MS: i64 = 30 * 60 * 1000;

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Weather {
    pub city: String,
    pub place: String,
    pub temp: f64,
    pub high: f64,
    pub low: f64,
    pub code: u32,
    pub is_day: bool,
    pub fahrenheit: bool,
    pub fetched_ms: i64,
}

impl Weather {
    /// Short description of a WMO weather code.
    pub fn description(&self) -> &'static str {
        match self.code {
            0 => "Clear",
            1 => "Mostly clear",
            2 => "Partly cloudy",
            3 => "Cloudy",
            45 | 48 => "Fog",
            51..=57 => "Drizzle",
            61..=67 => "Rain",
            71..=77 => "Snow",
            80..=82 => "Showers",
            85 | 86 => "Snow showers",
            95..=99 => "Thunderstorm",
            _ => "",
        }
    }

    /// Icon glyph (Segoe MDL2 / Fluent): sun, moon or cloud.
    pub fn glyph(&self) -> char {
        match (self.code, self.is_day) {
            (0 | 1, true) => '\u{E706}',
            (0 | 1, false) => '\u{E708}',
            _ => '\u{E753}',
        }
    }

    pub fn temp_label(&self) -> String {
        format!("{:.0}°", self.temp)
    }
}

static RESULT: Mutex<Option<Result<Weather, String>>> = Mutex::new(None);

pub fn take_result() -> Option<Result<Weather, String>> {
    RESULT.lock().unwrap().take()
}

fn cache_path() -> std::path::PathBuf {
    crate::settings::dir().join("weather.json")
}

pub fn load_cache() -> Option<Weather> {
    serde_json::from_str(&std::fs::read_to_string(cache_path()).ok()?).ok()
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b == b'-' || b == b'.' { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

pub fn fetch(city: String, fahrenheit: bool, hwnd: HWND, msg: u32) {
    let target = hwnd.0 as isize;
    std::thread::spawn(move || {
        let r = (|| -> Result<Weather, String> {
            let geo =
                crate::http::get(&format!("https://geocoding-api.open-meteo.com/v1/search?name={}&count=1&format=json", encode(&city)))?;
            let geo: Value = serde_json::from_str(&geo).map_err(|_| "Weather service answered oddly".to_string())?;
            let hit = geo["results"].get(0).ok_or_else(|| format!("Couldn't find \"{city}\""))?;
            let (lat, lon) = (hit["latitude"].as_f64().unwrap_or(0.0), hit["longitude"].as_f64().unwrap_or(0.0));
            let place = hit["name"].as_str().unwrap_or(&city).to_string();
            let unit = if fahrenheit { "&temperature_unit=fahrenheit" } else { "" };
            let url = format!(
                "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}&current=temperature_2m,weather_code,is_day&daily=temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=1{unit}"
            );
            let body = crate::http::get(&url)?;
            let v: Value = serde_json::from_str(&body).map_err(|_| "Weather service answered oddly".to_string())?;
            let cur = &v["current"];
            Ok(Weather {
                city: city.clone(),
                place,
                temp: cur["temperature_2m"].as_f64().unwrap_or(0.0),
                code: cur["weather_code"].as_u64().unwrap_or(0) as u32,
                is_day: cur["is_day"].as_u64().unwrap_or(1) == 1,
                high: v["daily"]["temperature_2m_max"][0].as_f64().unwrap_or(0.0),
                low: v["daily"]["temperature_2m_min"][0].as_f64().unwrap_or(0.0),
                fahrenheit,
                fetched_ms: crate::usage::now_ms(),
            })
        })();
        if let Ok(w) = &r {
            if let Ok(json) = serde_json::to_string(w) {
                let _ = std::fs::write(cache_path(), json);
            }
        }
        *RESULT.lock().unwrap() = Some(r);
        unsafe {
            let _ = PostMessageW(Some(HWND(target as _)), msg, WPARAM(0), LPARAM(0));
        }
    });
}
