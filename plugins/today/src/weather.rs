//! Weather graphs over the timeline: the hourly temperature, rain and cloud cover from
//! Open-Meteo, 7 days back to 7 days ahead. The place is given as coordinates, or is
//! that of the public IP address (ipwho.is), or else the coordinates of the system's
//! time zone in the tz database (`zone1970.tab`).
//! Every graph runs from its zero on one side of a day's band to its maximum on the
//! other; rain and cloud cover are filled below the line, the temperature is a line
//! coloured by temperature.

use crate::layout::{minutes_unclamped, Geo};
use anyhow::{bail, Result};
use chrono::{DateTime, Duration, Local, NaiveDate, NaiveDateTime};
use dool_plugin_sdk::svg::{check_color, num, Svg};
use serde::Deserialize;
use std::fmt::Write;

pub const FORECAST_URL: &str = "https://api.open-meteo.com/v1/forecast";
pub const PAST_DAYS: u32 = 7;
/// Today and 7 more.
pub const FORECAST_DAYS: u32 = 8;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct WeatherConfig {
    pub enabled: bool,
    /// Both unset = the IP address's location, else the system time zone's.
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub refresh_minutes: u64,
    /// Where the graphs' zero is: top | bottom on a horizontal timeline, left | right
    /// on a vertical one.
    pub zero_horizontal: String,
    pub zero_vertical: String,
    pub temperature: GraphConfig,
    pub rain: GraphConfig,
    pub cloud_cover: GraphConfig,
}

impl Default for WeatherConfig {
    fn default() -> Self {
        WeatherConfig {
            enabled: false,
            latitude: None,
            longitude: None,
            refresh_minutes: 30,
            zero_horizontal: "bottom".into(),
            zero_vertical: "left".into(),
            temperature: GraphConfig::default(),
            rain: GraphConfig::default(),
            cloud_cover: GraphConfig::default(),
        }
    }
}

/// One graph's keys as written; anything left out takes the graph's default
/// (`Kind::defaults`).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphConfig {
    pub show: Option<bool>,
    pub unit: Option<String>,
    pub color: Option<String>,
    pub opacity: Option<f64>,
    pub z_index: Option<i32>,
    pub width: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Temperature,
    Rain,
    CloudCover,
}

/// A shown graph with every key filled in.
#[derive(Debug, Clone, PartialEq)]
pub struct Graph {
    pub kind: Kind,
    pub unit: String,
    /// "" = the temperature colours.
    pub color: String,
    pub opacity: f64,
    pub z_index: i32,
    /// The line (temperature) or the outline on top of the filled area.
    pub width: f64,
    /// The values at the zero side and at the far side; `None` = from the data
    /// (temperature) or a fixed default.
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Temperature, Kind::Rain, Kind::CloudCover];

    pub fn key(self) -> &'static str {
        match self {
            Kind::Temperature => "temperature",
            Kind::Rain => "rain",
            Kind::CloudCover => "cloud_cover",
        }
    }

    fn units(self) -> &'static [&'static str] {
        match self {
            Kind::Temperature => &["celsius", "fahrenheit"],
            Kind::Rain => &["mm", "inch"],
            Kind::CloudCover => &["percent"],
        }
    }

    fn defaults(self) -> Graph {
        let g = |unit: &str, color: &str, opacity, z_index, width| Graph { kind: self, unit: unit.into(), color: color.into(), opacity, z_index, width, min: None, max: None };
        match self {
            Kind::Temperature => g("celsius", "", 1.0, 3, 1.5),
            Kind::Rain => g("mm", "#3b82f6", 0.5, 2, 0.0),
            Kind::CloudCover => g("percent", "#9ca3af", 0.35, 1, 0.0),
        }
    }
}

impl WeatherConfig {
    fn graph_config(&self, kind: Kind) -> &GraphConfig {
        match kind {
            Kind::Temperature => &self.temperature,
            Kind::Rain => &self.rain,
            Kind::CloudCover => &self.cloud_cover,
        }
    }

    fn resolve(&self, kind: Kind) -> Graph {
        let (c, d) = (self.graph_config(kind), kind.defaults());
        Graph {
            kind,
            unit: c.unit.clone().unwrap_or(d.unit),
            color: c.color.clone().unwrap_or(d.color),
            opacity: c.opacity.unwrap_or(d.opacity),
            z_index: c.z_index.unwrap_or(d.z_index),
            width: c.width.unwrap_or(d.width),
            min: c.min,
            max: c.max,
        }
    }

    /// The shown graphs, bottom (lowest `z_index`) first.
    pub fn graphs(&self) -> Vec<Graph> {
        let mut graphs: Vec<Graph> = Kind::ALL.into_iter().filter(|k| self.graph_config(*k).show.unwrap_or(true)).map(|k| self.resolve(k)).collect();
        graphs.sort_by_key(|g| g.z_index);
        graphs
    }

    /// Validate, with error messages that name the key.
    pub fn check(&self) -> Result<()> {
        match (self.latitude, self.longitude) {
            (None, None) => {}
            (Some(lat), Some(lon)) => {
                if !(-90.0..=90.0).contains(&lat) {
                    bail!("weather.latitude: must be between -90 and 90, got {lat}");
                }
                if !(-180.0..=180.0).contains(&lon) {
                    bail!("weather.longitude: must be between -180 and 180, got {lon}");
                }
            }
            _ => bail!("weather: set both latitude and longitude, or neither (= the system's location)"),
        }
        if self.refresh_minutes < 5 {
            bail!("weather.refresh_minutes: must be at least 5, got {}", self.refresh_minutes);
        }
        if !["top", "bottom"].contains(&self.zero_horizontal.as_str()) {
            bail!("weather.zero_horizontal: expected top | bottom, got {:?}", self.zero_horizontal);
        }
        if !["left", "right"].contains(&self.zero_vertical.as_str()) {
            bail!("weather.zero_vertical: expected left | right, got {:?}", self.zero_vertical);
        }
        for kind in Kind::ALL {
            let g = self.resolve(kind);
            let key = format!("weather.{}", kind.key());
            if !kind.units().contains(&g.unit.as_str()) {
                bail!("{key}.unit: expected {}, got {:?}", kind.units().join(" | "), g.unit);
            }
            if !g.color.is_empty() || kind != Kind::Temperature {
                check_color(&g.color).map_err(|e| anyhow::anyhow!("{key}.color: {e}"))?;
            }
            if !(0.0..=1.0).contains(&g.opacity) {
                bail!("{key}.opacity: must be between 0 and 1, got {}", g.opacity);
            }
            if g.width < 0.0 {
                bail!("{key}.width: must not be negative, got {}", g.width);
            }
            if let (Some(min), Some(max)) = (g.min, g.max) {
                if min >= max {
                    bail!("{key}: min ({min}) must be below max ({max})");
                }
            }
        }
        Ok(())
    }

    /// True if a graph's zero is at the start of the cross axis (top or left).
    pub fn zero_at_start(&self, vertical: bool) -> bool {
        if vertical { self.zero_vertical == "left" } else { self.zero_horizontal == "top" }
    }

    pub fn url(&self, lat: f64, lon: f64) -> String {
        format!(
            "{FORECAST_URL}?latitude={lat:.4}&longitude={lon:.4}&hourly=temperature_2m,precipitation,cloud_cover&past_days={PAST_DAYS}&forecast_days={FORECAST_DAYS}&temperature_unit={}&precipitation_unit={}&timeformat=unixtime",
            self.resolve(Kind::Temperature).unit,
            self.resolve(Kind::Rain).unit
        )
    }
}

/// Hourly values in local time, oldest first.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Series {
    pub temperature: Vec<(NaiveDateTime, f64)>,
    pub rain: Vec<(NaiveDateTime, f64)>,
    pub cloud_cover: Vec<(NaiveDateTime, f64)>,
}

#[derive(Deserialize)]
struct Response {
    hourly: Hourly,
}

#[derive(Deserialize)]
struct Hourly {
    time: Vec<i64>,
    temperature_2m: Vec<Option<f64>>,
    precipitation: Vec<Option<f64>>,
    cloud_cover: Vec<Option<f64>>,
}

impl Series {
    /// An Open-Meteo response with `timeformat=unixtime`.
    pub fn parse(json: &str) -> Result<Series, String> {
        let r: Response = serde_json::from_str(json).map_err(|e| format!("unexpected forecast: {e}"))?;
        let times: Vec<Option<NaiveDateTime>> = r.hourly.time.iter().map(|&t| DateTime::from_timestamp(t, 0).map(|t| t.with_timezone(&Local).naive_local())).collect();
        let series = |values: &[Option<f64>], shift: Duration| {
            let mut v: Vec<(NaiveDateTime, f64)> = times.iter().zip(values).filter_map(|(t, v)| Some((t.as_ref()?.checked_add_signed(shift)?, (*v)?))).collect();
            v.sort_by_key(|(t, _)| *t);
            v
        };
        // Precipitation is the sum over the hour before its time: draw it mid-hour.
        let s = Series {
            temperature: series(&r.hourly.temperature_2m, Duration::zero()),
            rain: series(&r.hourly.precipitation, Duration::minutes(-30)),
            cloud_cover: series(&r.hourly.cloud_cover, Duration::zero()),
        };
        if s.temperature.is_empty() && s.rain.is_empty() && s.cloud_cover.is_empty() {
            return Err("unexpected forecast: no hourly values".into());
        }
        Ok(s)
    }

    pub fn get(&self, kind: Kind) -> &[(NaiveDateTime, f64)] {
        match kind {
            Kind::Temperature => &self.temperature,
            Kind::Rain => &self.rain,
            Kind::CloudCover => &self.cloud_cover,
        }
    }

    /// The value at `t`, linearly between the hours; `None` outside the data or in a gap.
    pub fn at(&self, kind: Kind, t: NaiveDateTime) -> Option<f64> {
        let v = self.get(kind);
        let i = v.partition_point(|(s, _)| *s < t);
        match (i.checked_sub(1).and_then(|j| v.get(j)), v.get(i)) {
            (_, Some(&(t1, v1))) if t1 == t => Some(v1),
            (Some(&(t0, v0)), Some(&(t1, v1))) if t1 - t0 <= MAX_GAP => {
                let f = (t - t0).num_seconds() as f64 / (t1 - t0).num_seconds() as f64;
                Some(v0 + (v1 - v0) * f)
            }
            _ => None,
        }
    }

    /// The values at the zero side and the far side of a graph.
    pub fn range(&self, g: &Graph) -> (f64, f64) {
        let (lo, hi) = match g.kind {
            Kind::Temperature => {
                let values = self.temperature.iter().map(|(_, v)| *v);
                let (lo, hi) = values.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| (lo.min(v), hi.max(v)));
                let (lo, hi) = if lo.is_finite() { (lo.floor() - 1.0, hi.ceil() + 1.0) } else { (0.0, 30.0) };
                (g.min.unwrap_or(lo), g.max.unwrap_or(hi))
            }
            Kind::Rain => (g.min.unwrap_or(0.0), g.max.unwrap_or(if g.unit == "inch" { 0.4 } else { 10.0 })),
            Kind::CloudCover => (g.min.unwrap_or(0.0), g.max.unwrap_or(100.0)),
        };
        if hi > lo { (lo, hi) } else { (lo, lo + 1.0) }
    }

    /// The tooltip line for `t`: "sat 12 14:30 · 27.3 °C · rain 0.4 mm/h · cloud 60%".
    pub fn describe(&self, graphs: &[Graph], t: NaiveDateTime) -> Option<String> {
        let parts: Vec<String> = Kind::ALL
            .into_iter()
            .filter_map(|kind| {
                let g = graphs.iter().find(|g| g.kind == kind)?;
                let v = self.at(kind, t)?;
                Some(match (kind, g.unit.as_str()) {
                    (Kind::Temperature, "fahrenheit") => format!("{v:.1} °F"),
                    (Kind::Temperature, _) => format!("{v:.1} °C"),
                    (Kind::Rain, "inch") => format!("rain {v:.2} in/h"),
                    (Kind::Rain, _) => format!("rain {v:.1} mm/h"),
                    (Kind::CloudCover, _) => format!("cloud {v:.0}%"),
                })
            })
            .collect();
        (!parts.is_empty()).then(|| format!("{} · {}", t.format("%a %-d %H:%M").to_string().to_lowercase(), parts.join(" · ")))
    }
}

/// Hours further apart than this are a gap in the data, not a line.
const MAX_GAP: Duration = Duration::hours(2);

/// Temperature colours (°C, RGB): blue when cold, pale yellow when mild, through orange
/// and red to maroon from 40 °C.
const TEMP_STOPS: &[(f64, [u8; 3])] = &[
    (-10.0, [0x31, 0x36, 0x95]),
    (0.0, [0x45, 0x75, 0xb4]),
    (10.0, [0x74, 0xad, 0xd1]),
    (18.0, [0xfe, 0xe0, 0x90]),
    (25.0, [0xfd, 0xae, 0x61]),
    (32.0, [0xf4, 0x6d, 0x43]),
    (36.0, [0xd7, 0x30, 0x27]),
    (40.0, [0x80, 0x00, 0x00]),
];

/// The colour of a temperature in °C, as `#rrggbb`.
pub fn temp_color(celsius: f64) -> String {
    let i = TEMP_STOPS.partition_point(|(t, _)| *t < celsius);
    let rgb = match (i.checked_sub(1).map(|j| TEMP_STOPS[j]), TEMP_STOPS.get(i).copied()) {
        (Some((t0, c0)), Some((t1, c1))) => {
            let f = (celsius - t0) / (t1 - t0);
            [0, 1, 2].map(|k| (c0[k] as f64 + (c1[k] as f64 - c0[k] as f64) * f).round() as u8)
        }
        (None, Some((_, c))) | (Some((_, c)), None) => c,
        (None, None) => unreachable!("TEMP_STOPS is not empty"),
    };
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

fn to_celsius(v: f64, unit: &str) -> f64 {
    if unit == "fahrenheit" { (v - 32.0) * 5.0 / 9.0 } else { v }
}

fn from_celsius(c: f64, unit: &str) -> f64 {
    if unit == "fahrenheit" { c * 9.0 / 5.0 + 32.0 } else { c }
}

/// Where a day's graphs go.
pub struct Plot<'a> {
    pub geo: Geo,
    pub day: NaiveDate,
    /// Cross-axis band of the graphs, relative to the day's band.
    pub band: (f64, f64),
    pub zero_at_start: bool,
    pub series: &'a Series,
}

impl Plot<'_> {
    /// Position across the time axis of value `v` on a graph spanning `range`.
    fn c(&self, v: f64, (lo, hi): (f64, f64)) -> f64 {
        let f = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
        let (c0, c1) = self.band;
        if self.zero_at_start { c0 + f * (c1 - c0) } else { c1 - f * (c1 - c0) }
    }

    fn point(&self, t: NaiveDateTime, v: f64, range: (f64, f64)) -> (f64, f64) {
        self.geo.point(self.geo.t_unclamped(minutes_unclamped(t, self.day)), self.c(v, range))
    }

    /// The day's points (with an hour or two either side, clipped later), split at gaps.
    fn segments(&self, kind: Kind) -> Vec<Vec<(NaiveDateTime, f64)>> {
        let start = self.day.and_hms_opt(0, 0, 0).unwrap();
        let (from, to) = (start - MAX_GAP, start + Duration::days(1) + MAX_GAP);
        let mut segments: Vec<Vec<(NaiveDateTime, f64)>> = Vec::new();
        for &(t, v) in self.series.get(kind).iter().filter(|(t, _)| *t >= from && *t <= to) {
            match segments.last_mut() {
                Some(seg) if t - seg.last().unwrap().0 <= MAX_GAP => seg.push((t, v)),
                _ => segments.push(vec![(t, v)]),
            }
        }
        segments
    }

    /// The colour of a graph at value `v`.
    fn color(&self, g: &Graph, v: f64) -> String {
        if g.color.is_empty() { temp_color(to_celsius(v, &g.unit)) } else { g.color.clone() }
    }

    /// The clip path of day `k`'s graphs (its timeline); once per day, before `draw`.
    pub fn clip(&self, s: &mut Svg, k: usize) {
        let clip = self.geo.rect(self.geo.t(0.0), self.geo.t(1440.0), 0.0, self.geo.breadth);
        s.raw(&format!(r#"<defs><clipPath id="wx-clip-{k}"><rect x="{}" y="{}" width="{}" height="{}"/></clipPath></defs>"#, num(clip.x), num(clip.y), num(clip.w), num(clip.h)));
    }

    /// Draw one graph, clipped to the day's timeline. `k` numbers the day, to keep the
    /// ids of its clip path and gradient unique.
    pub fn draw(&self, s: &mut Svg, k: usize, g: &Graph) {
        let range = self.series.range(g);
        let segments = self.segments(g.kind);
        if segments.is_empty() {
            return;
        }
        let line = |seg: &[(NaiveDateTime, f64)]| {
            seg.iter().enumerate().fold(String::new(), |mut d, (i, &(t, v))| {
                let (x, y) = self.point(t, v, range);
                let _ = write!(d, "{}{} {}", if i == 0 { "M" } else { " L" }, num(x), num(y));
                d
            })
        };
        let mut body = String::new();
        match g.kind {
            Kind::Temperature => {
                let stroke = if g.color.is_empty() {
                    let id = format!("wx-temp-{k}");
                    let _ = write!(body, "<defs>{}</defs>", self.gradient(&id, g, range));
                    format!("url(#{id})")
                } else {
                    g.color.clone()
                };
                for seg in &segments {
                    let _ = write!(body, r#"<path d="{}" fill="none" stroke="{stroke}" stroke-width="{}" stroke-linejoin="round" stroke-linecap="round"/>"#, line(seg), num(g.width));
                }
            }
            Kind::Rain | Kind::CloudCover => {
                for seg in &segments {
                    let ((first, _), (last, _)) = (seg[0], seg[seg.len() - 1]);
                    let (x0, y0) = self.point(first, range.0, range);
                    let (x1, y1) = self.point(last, range.0, range);
                    let _ = write!(body, r#"<path d="{} L{} {} L{} {} Z" fill="{}"/>"#, line(seg), num(x1), num(y1), num(x0), num(y0), g.color);
                    if g.width > 0.0 {
                        let _ = write!(body, r#"<path d="{}" fill="none" stroke="{}" stroke-width="{}" stroke-linejoin="round"/>"#, line(seg), g.color, num(g.width));
                    }
                }
            }
        }
        s.raw(&format!(r#"<g clip-path="url(#wx-clip-{k})" opacity="{}">{body}</g>"#, num(g.opacity)));
    }

    /// A gradient across the time axis, so every part of the line has the colour of
    /// its temperature.
    fn gradient(&self, id: &str, g: &Graph, (lo, hi): (f64, f64)) -> String {
        let t = self.geo.start;
        let ((x1, y1), (x2, y2)) = (self.geo.point(t, self.c(lo, (lo, hi))), self.geo.point(t, self.c(hi, (lo, hi))));
        let mut stops = vec![(0.0, self.color(g, lo))];
        for (c, _) in TEMP_STOPS {
            let offset = (from_celsius(*c, &g.unit) - lo) / (hi - lo);
            if offset > 0.0 && offset < 1.0 {
                stops.push((offset, temp_color(*c)));
            }
        }
        stops.push((1.0, self.color(g, hi)));
        let stops: String = stops.iter().map(|(o, c)| format!(r#"<stop offset="{}" stop-color="{c}"/>"#, (o * 1000.0).round() / 1000.0)).collect();
        format!(r#"<linearGradient id="{id}" gradientUnits="userSpaceOnUse" x1="{}" y1="{}" x2="{}" y2="{}">{stops}</linearGradient>"#, num(x1), num(y1), num(x2), num(y2))
    }

    /// A dot on every graph at `t` (the hovered moment), outlined in `outline`.
    pub fn dots(&self, s: &mut Svg, graphs: &[Graph], t: NaiveDateTime, outline: &str) {
        for g in graphs {
            if let Some(v) = self.series.at(g.kind, t) {
                let (x, y) = self.point(t, v, self.series.range(g));
                s.raw(&format!(r#"<circle cx="{}" cy="{}" r="2.5" fill="{}" stroke="{outline}" stroke-width="1"/>"#, num(x), num(y), self.color(g, v)));
            }
        }
    }
}

pub const IP_LOCATION_URL: &str = "https://ipwho.is/";

/// The coordinates of the public IP address's place, from ipwho.is.
pub fn ip_location() -> Result<(f64, f64), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(10))).build().into();
    let json = agent.get(IP_LOCATION_URL).call().map_err(|e| e.to_string())?.body_mut().read_to_string().map_err(|e| e.to_string())?;
    parse_ip_location(&json)
}

fn parse_ip_location(json: &str) -> Result<(f64, f64), String> {
    #[derive(Deserialize)]
    struct R {
        success: bool,
        message: Option<String>,
        latitude: Option<f64>,
        longitude: Option<f64>,
    }
    let r: R = serde_json::from_str(json).map_err(|e| format!("unexpected answer: {e}"))?;
    match (r.success, r.latitude, r.longitude) {
        (true, Some(lat), Some(lon)) => Ok((lat, lon)),
        _ => Err(r.message.unwrap_or_else(|| "no coordinates".into())),
    }
}

/// The coordinates of the system's time zone (e.g. Africa/Johannesburg → -26.25,
/// 28), from the tz database.
pub fn system_location() -> Result<(f64, f64), String> {
    let zone = system_zone().ok_or("could not tell the system's time zone")?;
    let dirs = std::env::var("TZDIR").into_iter().chain(["/usr/share/zoneinfo", "/etc/zoneinfo", "/usr/lib/zoneinfo", "/usr/share/lib/zoneinfo"].map(String::from));
    for dir in dirs {
        for tab in ["zone1970.tab", "zone.tab"] {
            if let Some(c) = std::fs::read_to_string(format!("{dir}/{tab}")).ok().and_then(|text| zone_coordinates(&text, &zone)) {
                return Ok(c);
            }
        }
    }
    Err(format!("time zone {zone} is not in the tz database's zone1970.tab"))
}

/// The IANA name of the system's time zone: `$TZ`, the target of /etc/localtime,
/// /etc/timezone or systemd's `timedatectl`.
fn system_zone() -> Option<String> {
    fn name(path: &str) -> Option<String> {
        let rest = path.rsplit_once("zoneinfo/").map_or(path, |(_, rest)| rest);
        let rest = rest.strip_prefix("posix/").or_else(|| rest.strip_prefix("right/")).unwrap_or(rest);
        (rest.contains('/') && !rest.starts_with('/')).then(|| rest.to_owned())
    }
    let tz = std::env::var("TZ").ok().map(|tz| tz.trim_start_matches(':').to_owned());
    let localtime = || std::fs::read_link("/etc/localtime").ok().map(|p| p.to_string_lossy().into_owned());
    let timezone = || std::fs::read_to_string("/etc/timezone").ok().map(|s| s.trim().to_owned());
    let timedatectl = || {
        let out = std::process::Command::new("timedatectl").args(["show", "--property=Timezone", "--value"]).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };
    tz.and_then(|s| name(&s)).or_else(|| localtime().and_then(|s| name(&s))).or_else(|| timezone().and_then(|s| name(&s))).or_else(|| timedatectl().and_then(|s| name(&s)))
}

/// The coordinates of `zone` in a `zone1970.tab` / `zone.tab` (ISO 6709: ±DDMM±DDDMM
/// or ±DDMMSS±DDDMMSS).
fn zone_coordinates(tab: &str, zone: &str) -> Option<(f64, f64)> {
    let coords = tab.lines().filter(|l| !l.starts_with('#')).map(|l| l.split('\t').collect::<Vec<_>>()).find(|f| f.get(2) == Some(&zone))?[1];
    let split = coords[1..].find(['+', '-'])? + 1;
    fn angle(s: &str, deg: usize) -> Option<f64> {
        let sign = match s.as_bytes().first()? {
            b'+' => 1.0,
            b'-' => -1.0,
            _ => return None,
        };
        let d = &s[1..];
        if !(d.len() == deg + 2 || d.len() == deg + 4) || !d.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let part = |r: std::ops::Range<usize>| d.get(r).map_or(0.0, |p| p.parse::<f64>().unwrap_or(0.0));
        Some(sign * (part(0..deg) + part(deg..deg + 2) / 60.0 + part(deg + 2..deg + 4) / 3600.0))
    }
    Some((angle(&coords[..split], 2)?, angle(&coords[split..], 3)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 1, 5).unwrap().and_hms_opt(h, m, 0).unwrap()
    }

    fn cfg(json: serde_json::Value) -> WeatherConfig {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn graphs_take_per_graph_defaults_and_sort_by_z_index() {
        let c = cfg(serde_json::json!({"rain": {"opacity": 0.3, "z_index": 9}, "cloud_cover": {"show": false}}));
        let g = c.graphs();
        assert_eq!(g.iter().map(|g| g.kind).collect::<Vec<_>>(), [Kind::Temperature, Kind::Rain]);
        assert_eq!((g[1].opacity, g[1].color.as_str(), g[1].unit.as_str()), (0.3, "#3b82f6", "mm"), "unset keys keep the rain defaults");
        assert_eq!((g[0].width, g[0].color.as_str()), (1.5, ""));
        assert!(c.check().is_ok());
        assert!(WeatherConfig::default().check().is_ok());
    }

    #[test]
    fn config_errors_name_the_key() {
        let err = |j| cfg(j).check().unwrap_err().to_string();
        assert!(err(serde_json::json!({"latitude": 1.0})).contains("both latitude and longitude"));
        assert!(err(serde_json::json!({"temperature": {"unit": "kelvin"}})).contains("weather.temperature.unit"));
        assert!(err(serde_json::json!({"rain": {"color": ""}})).contains("weather.rain.color"));
        assert!(err(serde_json::json!({"cloud_cover": {"opacity": 2.0}})).contains("weather.cloud_cover.opacity"));
        assert!(err(serde_json::json!({"zero_horizontal": "left"})).contains("weather.zero_horizontal"));
        assert!(err(serde_json::json!({"temperature": {"min": 30, "max": 10}})).contains("min (30) must be below max (10)"));
        assert!(serde_json::from_value::<WeatherConfig>(serde_json::json!({"rain": {"colour": "#fff"}})).is_err());
    }

    #[test]
    fn parses_unixtime_hours_into_local_time_with_rain_mid_hour() {
        let json = r#"{"hourly":{"time":[1767571200,1767574800,1767578400],"temperature_2m":[20.5,null,22.0],"precipitation":[0.0,1.2,0.4],"cloud_cover":[10,50,90]}}"#;
        let s = Series::parse(json).unwrap();
        let local = |secs| DateTime::from_timestamp(secs, 0).unwrap().with_timezone(&Local).naive_local();
        assert_eq!(s.temperature, vec![(local(1767571200), 20.5), (local(1767578400), 22.0)], "nulls are skipped");
        assert_eq!(s.rain[1], (local(1767574800) - Duration::minutes(30), 1.2));
        assert_eq!(s.at(Kind::CloudCover, local(1767571200) + Duration::minutes(30)), Some(30.0));
        assert_eq!(s.at(Kind::Temperature, local(1767574800)), Some(21.25), "interpolated across the missing hour");
        assert!(Series::parse(r#"{"error":true}"#).is_err());
    }

    #[test]
    fn values_between_hours_and_tooltip() {
        let s = Series { temperature: vec![(t(14, 0), 20.0), (t(15, 0), 23.0)], rain: vec![(t(14, 30), 0.4)], cloud_cover: vec![(t(14, 0), 60.0), (t(18, 0), 0.0)] };
        assert_eq!(s.at(Kind::Temperature, t(14, 20)), Some(21.0));
        assert_eq!(s.at(Kind::Temperature, t(16, 0)), None, "past the data");
        assert_eq!(s.at(Kind::CloudCover, t(15, 0)), None, "a 4 hour gap is not interpolated");
        let graphs = WeatherConfig::default().graphs();
        assert_eq!(s.describe(&graphs, t(14, 30)).unwrap(), "mon 5 14:30 · 21.5 °C · rain 0.4 mm/h");
        assert_eq!(s.describe(&graphs, t(20, 0)), None);
    }

    #[test]
    fn temperature_colours_run_from_blue_to_maroon() {
        assert_eq!(temp_color(-30.0), "#313695");
        assert_eq!(temp_color(0.0), "#4575b4");
        assert_eq!(temp_color(40.0), "#800000");
        assert_eq!(temp_color(45.0), "#800000", "40 °C and above is maroon");
        assert_eq!(temp_color(38.0), "#ac1814", "halfway between red and maroon");
    }

    fn plot(series: &Series, zero_at_start: bool) -> Svg {
        let day = t(0, 0).date();
        let p = Plot { geo: Geo::new(false, 1440.0, 30.0), day, band: (0.0, 20.0), zero_at_start, series };
        let mut s = Svg::new(1440.0, 30.0);
        p.clip(&mut s, 0);
        for g in WeatherConfig::default().graphs() {
            p.draw(&mut s, 0, &g);
        }
        p.dots(&mut s, &WeatherConfig::default().graphs(), t(12, 0), "#fff");
        s
    }

    #[test]
    fn draws_areas_below_the_line_and_the_temperature_on_top() {
        let s = Series {
            temperature: vec![(t(11, 0), 10.0), (t(12, 0), 30.0), (t(13, 0), 10.0)],
            rain: vec![(t(11, 30), 5.0), (t(12, 30), 0.0)],
            cloud_cover: vec![(t(10, 0), 100.0), (t(11, 0), 75.0), (t(12, 0), 50.0)],
        };
        let svg = plot(&s, false).finish();
        // Zero at the bottom of the band (c = 20): 50% cloud is at y = 10, 5 of 10 mm/h too.
        assert!(svg.contains(r##"<path d="M600 0 L660 5 L720 10 L720 20 L600 20 Z" fill="#9ca3af"/>"##), "{svg}");
        assert!(svg.contains(r##"<path d="M690 10 L750 20 L750 20 L690 20 Z" fill="#3b82f6"/>"##), "{svg}");
        let (cloud, rain, temp) = (svg.find("#9ca3af").unwrap(), svg.find(r##"fill="#3b82f6""##).unwrap(), svg.find("url(#wx-temp-0)").unwrap());
        assert!(cloud < rain && rain < temp, "z order: cloud, rain, temperature");
        assert!(svg.contains(r#"<g clip-path="url(#wx-clip-0)" opacity="0.35">"#), "{svg}");
        assert!(svg.contains(r#"<path d="M660 19.09 L720 0.91 L780 19.09" fill="none" stroke="url(#wx-temp-0)""#), "one line: {svg}");
        // Temperature 9..31 (the data ±1): 30 °C is 21/22 of the way up.
        assert!(svg.contains(r##"<circle cx="720" cy="0.91" r="2.5" fill="#f7804c""##), "{svg}");
        assert!(svg.contains(r##"<stop offset="0" stop-color="#6fa7ce"/>"##), "{svg}");

        let top = plot(&s, true).finish();
        assert!(top.contains(r##"<path d="M600 20 L660 15 L720 10 L720 0 L600 0 Z" fill="#9ca3af"/>"##), "zero at the top: {top}");
    }

    #[test]
    fn reads_ip_location() {
        assert_eq!(parse_ip_location(r#"{"success":true,"latitude":-26.2,"longitude":28.04}"#), Ok((-26.2, 28.04)));
        assert_eq!(parse_ip_location(r#"{"success":false,"message":"Reserved range"}"#), Err("Reserved range".into()));
    }

    #[test]
    fn reads_iso_6709_coordinates_from_zone_tab() {
        let tab = "# comment\nZA,LS,SZ\t-2615+02800\tAfrica/Johannesburg\nUS\t+404251-0740023\tAmerica/New_York\tEastern (most areas)\n";
        assert_eq!(zone_coordinates(tab, "Africa/Johannesburg"), Some((-26.25, 28.0)));
        let (lat, lon) = zone_coordinates(tab, "America/New_York").unwrap();
        assert!((lat - 40.7142).abs() < 1e-3 && (lon + 74.0064).abs() < 1e-3, "{lat} {lon}");
        assert_eq!(zone_coordinates(tab, "Europe/Nowhere"), None);
    }
}
