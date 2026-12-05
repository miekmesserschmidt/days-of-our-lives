//! Open-Meteo forecasts: the JSON we ask for, what the WMO weather codes mean, which
//! icon to show, and the short report for the tooltip ("high uv, cloudy with 60% chance
//! of thundershowers late afternoon"). All times are local to the location, so nothing
//! here reads the clock: "now" is the forecast's own `current.time`.

use chrono::{Duration, NaiveDateTime, Timelike};
use serde::Deserialize;

/// Hourly variables, current conditions and today's range, for today and tomorrow.
pub const QUERY: &[(&str, &str)] = &[
    ("current", "temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,is_day,wind_speed_10m"),
    ("hourly", "weather_code,precipitation_probability,uv_index"),
    ("daily", "temperature_2m_max,temperature_2m_min"),
    ("timezone", "auto"),
    ("forecast_days", "2"),
];

/// How far ahead the report, `{chance}` and `{uv}` look.
pub const HOURS_AHEAD: i64 = 12;

#[derive(Debug, Clone, Deserialize)]
pub struct Forecast {
    pub current: Current,
    pub hourly: Hourly,
    pub daily: Daily,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Current {
    pub time: String,
    pub temperature_2m: Option<f64>,
    pub apparent_temperature: Option<f64>,
    pub relative_humidity_2m: Option<f64>,
    pub weather_code: Option<u8>,
    pub is_day: Option<u8>,
    pub wind_speed_10m: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Hourly {
    pub time: Vec<String>,
    pub weather_code: Vec<Option<u8>>,
    pub precipitation_probability: Vec<Option<f64>>,
    pub uv_index: Vec<Option<f64>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Daily {
    pub temperature_2m_max: Vec<Option<f64>>,
    pub temperature_2m_min: Vec<Option<f64>>,
}

/// One hour of the forecast window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hour {
    pub time: NaiveDateTime,
    pub code: Option<u8>,
    pub chance: Option<f64>,
    pub uv: Option<f64>,
}

fn time(s: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").ok()
}

impl Forecast {
    pub fn parse(json: &str) -> Result<Forecast, String> {
        let f: Forecast = serde_json::from_str(json).map_err(|e| format!("unexpected forecast: {e}"))?;
        f.now().ok_or_else(|| format!("unexpected forecast: current.time {:?}", f.current.time))?;
        Ok(f)
    }

    /// The time of the current conditions (every 15 minutes), local to the location.
    pub fn now(&self) -> Option<NaiveDateTime> {
        time(&self.current.time)
    }

    pub fn is_day(&self) -> bool {
        self.current.is_day != Some(0)
    }

    /// The hours from the current one up to `HOURS_AHEAD` later.
    pub fn window(&self) -> Vec<Hour> {
        let Some(now) = self.now() else { return vec![] };
        let start = now.with_minute(0).unwrap_or(now);
        let h = &self.hourly;
        let at = |v: &Vec<Option<f64>>, i: usize| v.get(i).copied().flatten();
        h.time
            .iter()
            .enumerate()
            .filter_map(|(i, t)| Some(Hour { time: time(t)?, code: h.weather_code.get(i).copied().flatten(), chance: at(&h.precipitation_probability, i), uv: at(&h.uv_index, i) }))
            .filter(|h| h.time >= start && h.time < start + Duration::hours(HOURS_AHEAD))
            .collect()
    }

    /// Today's lowest and highest temperature.
    pub fn min(&self) -> Option<f64> {
        self.daily.temperature_2m_min.first().copied().flatten()
    }
    pub fn max(&self) -> Option<f64> {
        self.daily.temperature_2m_max.first().copied().flatten()
    }

    /// The highest chance of precipitation in the window, in %.
    pub fn chance(&self) -> Option<f64> {
        self.window().iter().filter_map(|h| h.chance).reduce(f64::max)
    }

    /// The highest UV index in the window.
    pub fn uv(&self) -> Option<f64> {
        self.window().iter().filter_map(|h| h.uv).reduce(f64::max)
    }

    /// The current conditions in words, e.g. "partly cloudy".
    pub fn summary(&self) -> String {
        self.current.weather_code.map_or("unknown".into(), |c| describe(c, self.is_day()).into())
    }

    pub fn icon(&self) -> &'static str {
        self.current.weather_code.map_or("not-available", |c| icon(c, self.is_day()))
    }

    /// A short report: the UV (if moderate or worse), the current conditions and the
    /// likeliest precipitation in the window — "high uv, cloudy with 60% chance of
    /// thundershowers late afternoon".
    pub fn report(&self) -> String {
        let Some(now) = self.now() else { return String::new() };
        let mut sky = self.summary();
        let window = self.window();
        // The first hour with the highest chance among the hours that look wet.
        let wet = window.iter().filter(|h| h.code.is_some_and(|c| precipitation(c).is_some()) || h.chance.unwrap_or(0.0) >= 30.0);
        let best = wet.fold(None, |best: Option<&Hour>, h| match best {
            Some(b) if b.chance.unwrap_or(0.0) >= h.chance.unwrap_or(0.0) => Some(b),
            _ => Some(h),
        });
        if let Some(h) = best {
            let raining_now = self.current.weather_code.is_some_and(|c| precipitation(c).is_some()) && h.time.hour() == now.hour() && h.time.date() == now.date();
            let noun = h.code.and_then(precipitation).unwrap_or("rain");
            match h.chance {
                _ if raining_now => {}
                Some(p) if p < 20.0 => {}
                Some(p) => sky.push_str(&format!(" with {}% chance of {noun} {}", p.round(), when(h.time, now))),
                None => sky.push_str(&format!(" with {noun} {}", when(h.time, now))),
            }
        }
        match self.uv().map(|u| u.round()) {
            Some(u) if u >= 11.0 => format!("extreme uv, {sky}"),
            Some(u) if u >= 8.0 => format!("very high uv, {sky}"),
            Some(u) if u >= 6.0 => format!("high uv, {sky}"),
            Some(u) if u >= 3.0 => format!("moderate uv, {sky}"),
            _ => sky,
        }
    }
}

/// The part of the day of `t`, as seen from `now`: "late afternoon", "tonight",
/// "tomorrow early morning", "overnight".
pub fn when(t: NaiveDateTime, now: NaiveDateTime) -> String {
    let part = match t.hour() {
        0..=4 => return "overnight".into(),
        5..=8 => "early morning",
        9..=11 => "late morning",
        12..=14 => "early afternoon",
        15..=17 => "late afternoon",
        18..=20 => "evening",
        _ => "night",
    };
    match (t.date() > now.date(), part) {
        (true, part) => format!("tomorrow {part}"),
        (false, "evening") => "this evening".into(),
        (false, "night") => "tonight".into(),
        (false, part) => part.into(),
    }
}

/// WMO weather code (as used by Open-Meteo) in words.
pub fn describe(code: u8, day: bool) -> &'static str {
    match code {
        0 if day => "sunny",
        0 => "clear",
        1 if day => "mostly sunny",
        1 => "mostly clear",
        2 => "partly cloudy",
        3 => "cloudy",
        45 => "fog",
        48 => "freezing fog",
        51 => "light drizzle",
        53 => "drizzle",
        55 => "heavy drizzle",
        56 => "freezing drizzle",
        57 => "heavy freezing drizzle",
        61 => "light rain",
        63 => "rain",
        65 => "heavy rain",
        66 => "freezing rain",
        67 => "heavy freezing rain",
        71 => "light snow",
        73 => "snow",
        75 => "heavy snow",
        77 => "snow grains",
        80 => "light showers",
        81 => "showers",
        82 => "heavy showers",
        85 => "snow showers",
        86 => "heavy snow showers",
        95 => "thundershowers",
        96 => "thunderstorms with hail",
        99 => "thunderstorms with heavy hail",
        _ => "unknown",
    }
}

/// What falls, for "60% chance of …"; `None` for dry weather.
pub fn precipitation(code: u8) -> Option<&'static str> {
    Some(match code {
        51..=57 => "drizzle",
        61..=67 => "rain",
        71..=77 => "snow",
        80..=82 => "showers",
        85 | 86 => "snow showers",
        95 => "thundershowers",
        96 | 99 => "thunderstorms",
        _ => return None,
    })
}

/// The Meteocons icon for a WMO weather code.
pub fn icon(code: u8, day: bool) -> &'static str {
    let dn = |d, n| if day { d } else { n };
    match code {
        0 => dn("clear-day", "clear-night"),
        1 => dn("mostly-clear-day", "mostly-clear-night"),
        2 => dn("partly-cloudy-day", "partly-cloudy-night"),
        3 => "overcast",
        45 | 48 => dn("fog-day", "fog-night"),
        51..=55 => "drizzle",
        56 | 57 | 66 => "sleet",
        67 => "extreme-sleet",
        61 | 80 => dn("partly-cloudy-day-rain", "partly-cloudy-night-rain"),
        63 | 81 => "rain",
        65 | 82 => "extreme-rain",
        71 | 85 => dn("partly-cloudy-day-snow", "partly-cloudy-night-snow"),
        73 | 77 => "snow",
        75 | 86 => "extreme-snow",
        95 => dn("thunderstorms-day-rain", "thunderstorms-night-rain"),
        96 => "thunderstorms-hail",
        99 => "thunderstorms-extreme-hail",
        _ => "not-available",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRETORIA: &str = include_str!("../testdata/pretoria.json");

    fn t(s: &str) -> NaiveDateTime {
        time(s).unwrap()
    }

    /// A forecast at `now` with `hours` = (hour of today, code, chance %, uv).
    fn forecast(now: &str, code: u8, hours: &[(u32, u8, f64, f64)]) -> Forecast {
        let mut f = Forecast::parse(PRETORIA).unwrap();
        (f.current.time, f.current.weather_code, f.current.is_day) = (now.into(), Some(code), Some(1));
        let day = &now[..10];
        f.hourly = Hourly {
            time: hours.iter().map(|h| format!("{day}T{:02}:00", h.0)).collect(),
            weather_code: hours.iter().map(|h| Some(h.1)).collect(),
            precipitation_probability: hours.iter().map(|h| Some(h.2)).collect(),
            uv_index: hours.iter().map(|h| Some(h.3)).collect(),
        };
        f
    }

    #[test]
    fn parses_a_real_response() {
        let f = Forecast::parse(PRETORIA).unwrap();
        assert_eq!(f.now(), Some(t("2026-12-05T17:15")));
        assert_eq!((f.current.temperature_2m, f.min(), f.max()), (Some(28.7), Some(16.8), Some(31.2)));
        assert_eq!((f.summary(), f.icon()), ("sunny".to_owned(), "clear-day"));
        // 17:00 up to 04:00 tomorrow.
        let w = f.window();
        assert_eq!((w.len(), w[0].time, w[11].time), (12, t("2026-12-05T17:00"), t("2026-12-06T04:00")));
        assert_eq!((f.chance(), f.uv()), (Some(7.0), Some(3.2)));
        assert_eq!(f.report(), "moderate uv, sunny");
        assert!(Forecast::parse(r#"{"error":true,"reason":"bad"}"#).is_err());
    }

    #[test]
    fn report_names_uv_sky_and_the_likeliest_precipitation() {
        let f = forecast("2026-12-05T11:15", 3, &[(11, 3, 10.0, 9.0), (12, 3, 20.0, 7.0), (16, 95, 60.0, 2.0), (17, 95, 60.0, 1.0), (18, 61, 40.0, 0.0)]);
        assert_eq!(f.report(), "very high uv, cloudy with 60% chance of thundershowers late afternoon");
        // Already raining: no "chance of rain" for the current hour.
        let f = forecast("2026-12-05T20:30", 63, &[(20, 63, 90.0, 0.0), (21, 61, 50.0, 0.0)]);
        assert_eq!(f.report(), "rain");
        // A high chance without a wet code is still worth mentioning; a low one is not.
        assert_eq!(forecast("2026-12-05T06:00", 2, &[(7, 2, 35.0, 0.5)]).report(), "partly cloudy with 35% chance of rain early morning");
        assert_eq!(forecast("2026-12-05T06:00", 61, &[(8, 51, 10.0, 0.5)]).report(), "light rain");
        assert_eq!(forecast("2026-12-05T06:00", 0, &[(19, 0, 5.0, 0.0)]).report(), "sunny");
    }

    #[test]
    fn parts_of_the_day() {
        let now = t("2026-12-05T13:00");
        let at = |s| when(t(s), now);
        assert_eq!(at("2026-12-05T13:00"), "early afternoon");
        assert_eq!(at("2026-12-05T16:00"), "late afternoon");
        assert_eq!(at("2026-12-05T19:00"), "this evening");
        assert_eq!(at("2026-12-05T22:00"), "tonight");
        assert_eq!(at("2026-12-06T02:00"), "overnight");
        assert_eq!(at("2026-12-06T07:00"), "tomorrow early morning");
    }

    #[test]
    fn every_code_has_words_and_a_shipped_icon() {
        let names: Vec<_> = crate::icons::names().collect();
        for code in [0, 1, 2, 3, 45, 48, 51, 53, 55, 56, 57, 61, 63, 65, 66, 67, 71, 73, 75, 77, 80, 81, 82, 85, 86, 95, 96, 99] {
            for day in [true, false] {
                assert_ne!(describe(code, day), "unknown", "{code}");
                assert!(names.contains(&icon(code, day)), "{code}: {}", icon(code, day));
            }
        }
        assert_eq!((describe(42, true), icon(42, true)), ("unknown", "not-available"));
    }
}
