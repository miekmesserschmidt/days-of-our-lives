//! dool-plugin-today: today's events from one or more ICS feeds on a 24 h timeline,
//! each feed in its own colour. The elapsed part of the day is shaded like a progress
//! bar and a "now" line runs across the events. Hovering an event shows its name.
//! More days before and after can be shown side by side. The wheel steps through the
//! days (down = next day); after the pointer leaves, the plugin can return to today.
//! Optionally, graphs of the temperature, rain and cloud cover are drawn over the
//! events; hovering shows the weather at that moment.

mod ics;
mod layout;
mod weather;
mod zone;

use anyhow::{bail, Result};
use chrono::{NaiveDate, NaiveDateTime};
use dool_plugin_sdk::place::{self, Zone};
use dool_plugin_sdk::svg::{check_color, esc, num, Svg};
use dool_plugin_sdk::{tick, Frame, Mouse, Out, Plugin, Tx};
use ics::Event;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;
use weather::{Graph, Series, WeatherConfig};

const DEFAULT_CONFIG: &str = r##"plugin = "today"
# horizontal | vertical | auto (= follow the bar)
orientation = "auto"
# How often every feed (url, url_file or path) is reloaded, in seconds (minimum 10).
refresh_seconds = 120
show_all_day = true
hour_labels = true
now_line_color = "#ff5555"
now_line_width = 2
# Shade over the elapsed part of the day (the "progress bar").
past_shade = "#00000066"
# "" = the CSS text colour of the slot.
text_color = ""
event_text_color = "#11111b"
tooltip = true
tooltip_details = true
hover_outline = ""
# A header with the short day name and the day of the month on one line ("sun 29").
show_date = true
# Background of the header while today is shown; "" = a light shade of the text colour.
today_highlight = ""
# Scroll down / up over the calendar for the next / previous day's events. Return to
# today this many seconds after the pointer leaves (0 = at once).
return_to_current_day = true
return_to_current_day_timeout_s = 10
# Swap the scroll directions (up = next day), e.g. to match a touchpad with natural
# scrolling.
reverse_scroll = false
# Also show this many days after / before the current day (0 and 0 = just one day):
# rows on a horizontal bar, columns on a vertical one.
display_days_forward = 0
display_days_backward = 0
# The time zone of the timeline and the events, and where the weather is for, come
# from the location profile (locations.toml), chosen with e.g.
#   location_profile = "home"
# What the profile leaves out is the IP address's (time zone, coordinates), else the
# system's.

# Weather graphs over the events, from Open-Meteo (free, no API key): hourly values
# from 7 days back to 7 days ahead. Hover the timeline for the weather at that moment.
[weather]
enabled = false
# How often to fetch the forecast, in minutes (at least 5).
refresh_minutes = 30
# The side where every graph's zero is: top | bottom on a horizontal timeline,
# left | right on a vertical one.
zero_horizontal = "bottom"
zero_vertical = "left"

# Every graph: show, unit, color, opacity (0..1), z_index (higher = on top), width
# (the line; for rain and cloud cover an outline on top of the area, 0 = none),
# graph_smoothing (a whole number: 0 = none, 100 = the most; peaks get lower, the
# tooltip keeps the forecast's values), and min / max: the values at the zero side and
# the far side.
# The temperature line, coloured by temperature (blue when cold through yellow and
# red to maroon at 40 °C and above) unless `color` is set. min / max: left out = the
# forecast's range.
[weather.temperature]
show = true
unit = "celsius"      # celsius | fahrenheit
color = ""
opacity = 1.0
z_index = 3
width = 1.5
graph_smoothing = 0

# Rain (all precipitation) per hour, filled below the line.
[weather.rain]
show = true
unit = "mm"           # mm | inch (per hour)
color = "#3b82f6"
opacity = 0.5
z_index = 2
width = 0
graph_smoothing = 0
# min = 0
# max = 10            # left out: 10 mm/h (0.4 inch/h) reaches the far side

# Cloud cover in %, filled below the line.
[weather.cloud_cover]
show = true
unit = "percent"
color = "#9ca3af"
opacity = 0.35
z_index = 1
width = 0
graph_smoothing = 0
# min = 0
# max = 100

# One table per feed, with a colour and exactly one of: `url` (https://, webcal://
# or file://), `url_file` (a file that contains a secret URL) or `path` (a local
# .ics file; relative paths are relative to this file).
# show_text = false draws the feed's events without titles (hover still shows them).
# opacity (0..1) is the events' fill; z_index orders the feeds and the weather graphs
# (higher = on top; the graphs default to 1..3, so events are below them).
[[calendars]]
name = "work"
url = "https://example.com/work.ics"
color = "#89b4fa"
show_text = true
opacity = 0.85
z_index = 0

[position]
bar = "main"
section = "center"
expand = true
"##;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Feed {
    #[serde(default)]
    name: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    url_file: String,
    #[serde(default)]
    path: String,
    color: String,
    /// Draw event titles on the bar (tooltips are shown either way).
    #[serde(default = "yes")]
    show_text: bool,
    /// Fill opacity of the events.
    #[serde(default = "event_opacity")]
    opacity: f64,
    /// Stacking order among the feeds and the weather graphs (higher = on top).
    #[serde(default)]
    z_index: i32,
}

fn yes() -> bool {
    true
}

fn event_opacity() -> f64 {
    0.85
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Config {
    orientation: String,
    refresh_seconds: u64,
    show_all_day: bool,
    hour_labels: bool,
    now_line_color: String,
    now_line_width: f64,
    past_shade: String,
    text_color: String,
    event_text_color: String,
    tooltip: bool,
    tooltip_details: bool,
    hover_outline: String,
    show_date: bool,
    today_highlight: String,
    return_to_current_day: bool,
    return_to_current_day_timeout_s: u64,
    reverse_scroll: bool,
    display_days_forward: u32,
    display_days_backward: u32,
    calendars: Vec<Feed>,
    weather: WeatherConfig,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            orientation: "auto".into(),
            refresh_seconds: 120,
            show_all_day: true,
            hour_labels: true,
            now_line_color: "#ff5555".into(),
            now_line_width: 2.0,
            past_shade: "#00000066".into(),
            text_color: String::new(),
            event_text_color: "#11111b".into(),
            tooltip: true,
            tooltip_details: true,
            hover_outline: String::new(),
            show_date: true,
            today_highlight: String::new(),
            return_to_current_day: true,
            return_to_current_day_timeout_s: 10,
            reverse_scroll: false,
            display_days_forward: 0,
            display_days_backward: 0,
            calendars: vec![],
            weather: WeatherConfig::default(),
        }
    }
}

enum Msg {
    Fetched(usize, Result<String, String>),
    /// An Open-Meteo forecast.
    Weather(Result<String, String>),
    Tick,
    /// The time zone of the IP address's location.
    Zone(Zone),
    /// The return-to-today timeout started at `Calendar::leaves == n` has passed.
    ReturnToToday(u64),
}

/// The most days shown at once.
const MAX_DAYS: u32 = 31;
/// Space between the days' bands.
const DAY_GAP: f64 = 2.0;

/// One shown day and its events.
struct Day {
    date: NaiveDate,
    events: Vec<Event>,
}

struct Calendar {
    cfg: Config,
    /// None in tests.
    tx: Option<Tx<Msg>>,
    feeds: Vec<Option<String>>,
    /// `display_days_backward` days before `day` up to `display_days_forward` after it.
    days: Vec<Day>,
    /// The current day; today unless the user scrolled.
    day: NaiveDate,
    now: NaiveDateTime,
    /// Event `n` counts through the events of all days (the `ev-<n>` ids).
    hovered: Option<usize>,
    /// Index into `days` of the hovered date header.
    date_hovered: Option<usize>,
    /// Counts mouseenters and -leaves; a pending return to today only applies if no
    /// enter or leave happened since.
    leaves: u64,
    last_error: Vec<Option<String>>,
    /// The shown weather graphs, bottom first; empty without weather.
    graphs: Vec<Graph>,
    weather: Option<Series>,
    /// The forecast `weather` was parsed from, to parse again in another time zone.
    weather_json: Option<String>,
    /// What the cached forecast must have been fetched with to be used.
    weather_key: String,
    weather_error: Option<String>,
    /// The hovered moment on the timeline (index into `days`, to the minute), while
    /// there are graphs.
    weather_hovered: Option<(usize, NaiveDateTime)>,
}

/// The last forecast, so the graphs show at once on start (and offline).
#[derive(Serialize, Deserialize)]
struct CachedWeather {
    key: String,
    forecast: String,
}

fn cache_path(instance: &str, i: usize) -> PathBuf {
    dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("days-of-our-lives").join("today").join(format!("{instance}-{i}.ics"))
}

fn weather_cache_path(instance: &str) -> PathBuf {
    dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("days-of-our-lives").join("today").join(format!("{instance}-weather.json"))
}

fn fetch(url: &str) -> Result<String, String> {
    if let Some(path) = url.strip_prefix("file://") {
        return std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"));
    }
    let url = match url.strip_prefix("webcal://") {
        Some(rest) => format!("https://{rest}"),
        None => url.to_owned(),
    };
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).build().into();
    let mut resp = agent.get(&url).call().map_err(|e| e.to_string())?;
    resp.body_mut().with_config().limit(32 * 1024 * 1024).read_to_string().map_err(|e| e.to_string())
}

/// Never log secret URLs: only scheme and host.
fn redact(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, rest)) => format!("{scheme}://{}/…", rest.split('/').next().unwrap_or("")),
        None => "…".into(),
    }
}

impl Calendar {
    /// Validate the config, with error messages that name the key.
    fn check(cfg: &Config) -> Result<()> {
        for (key, c) in [("now_line_color", &cfg.now_line_color), ("past_shade", &cfg.past_shade), ("event_text_color", &cfg.event_text_color)] {
            check_color(c).map_err(|e| anyhow::anyhow!("{key}: {e}"))?;
        }
        for (key, c) in [("text_color", &cfg.text_color), ("hover_outline", &cfg.hover_outline), ("today_highlight", &cfg.today_highlight)] {
            if !c.is_empty() {
                check_color(c).map_err(|e| anyhow::anyhow!("{key}: {e}"))?;
            }
        }
        if cfg.refresh_seconds < 10 {
            bail!("refresh_seconds: must be at least 10, got {}", cfg.refresh_seconds);
        }
        if cfg.display_days_backward + cfg.display_days_forward + 1 > MAX_DAYS {
            bail!("display_days_backward + display_days_forward: at most {} days in all, got {}", MAX_DAYS - 1, cfg.display_days_backward + cfg.display_days_forward);
        }
        if !["auto", "horizontal", "vertical"].contains(&cfg.orientation.as_str()) {
            bail!("orientation: expected horizontal | vertical | auto, got {:?}", cfg.orientation);
        }
        for (i, f) in cfg.calendars.iter().enumerate() {
            check_color(&f.color).map_err(|e| anyhow::anyhow!("calendars[{i}].color: {e}"))?;
            if !(0.0..=1.0).contains(&f.opacity) {
                bail!("calendars[{i}].opacity: must be between 0 and 1, got {}", f.opacity);
            }
            if [&f.url, &f.url_file, &f.path].iter().filter(|s| !s.is_empty()).count() != 1 {
                bail!("calendars[{i}]: set exactly one of url, url_file and path");
            }
        }
        cfg.weather.check()
    }

    fn vertical(&self, frame: &Frame) -> bool {
        match self.cfg.orientation.as_str() {
            "vertical" => true,
            "horizontal" => false,
            _ => frame.is_vertical(),
        }
    }

    fn reexpand(&mut self) {
        let (back, fwd) = (self.cfg.display_days_backward as i64, self.cfg.display_days_forward as i64);
        let dates = (-back..=fwd).filter_map(|d| self.day.checked_add_signed(chrono::Duration::days(d)));
        self.days = dates
            .map(|date| {
                let mut events = Vec::new();
                for (feed, text) in self.cfg.calendars.iter().zip(&self.feeds) {
                    if let Some(text) = text {
                        let mut expanded = ics::expand(text, date, &feed.name, &feed.color);
                        for e in &mut expanded {
                            (e.show_text, e.opacity, e.z_index) = (feed.show_text, feed.opacity, feed.z_index);
                        }
                        events.extend(expanded);
                    }
                }
                events.sort_by_key(|e| (e.start, e.end));
                Day { date, events }
            })
            .collect();
        self.hovered = None;
    }

    /// Event `n` (counted through all days) as (index into `days`, index into its events).
    fn locate(&self, mut n: usize) -> Option<(usize, usize)> {
        for (d, day) in self.days.iter().enumerate() {
            if n < day.events.len() {
                return Some((d, n));
            }
            n -= day.events.len();
        }
        None
    }

    fn today(&self) -> NaiveDate {
        self.now.date()
    }

    /// Show `day`; true if that changed anything.
    fn show(&mut self, day: NaiveDate) -> bool {
        if day == self.day {
            return false;
        }
        self.day = day;
        self.reexpand();
        true
    }

    /// One layout per shown day.
    fn layouts(&self, frame: &Frame) -> Vec<layout::Layout> {
        let geo = layout::Geo::new(self.vertical(frame), frame.width, frame.height);
        let font = if frame.style.font_size > 0.0 { frame.style.font_size } else { 11.0 };
        let parts = layout::split(geo, self.days.len(), DAY_GAP);
        self.days
            .iter()
            .zip(parts)
            .map(|(d, geo)| layout::layout(&d.events, d.date, geo, self.cfg.show_all_day, self.cfg.hour_labels, self.cfg.show_date, font.min(10.0)))
            .collect()
    }

    fn tooltip_text(&self, e: &Event) -> String {
        let title = if e.title.trim().is_empty() { "(no title)" } else { e.title.trim() };
        if !self.cfg.tooltip_details {
            return title.to_owned();
        }
        let when = if e.all_day { "all day".to_owned() } else { format!("{}–{}", e.start.format("%H:%M"), e.end.format("%H:%M")) };
        let mut text = format!("{title}\n{when}");
        if !e.calendar.is_empty() {
            text.push_str(&format!(" · {}", e.calendar));
        }
        if !e.location.trim().is_empty() {
            text.push_str(&format!("\n{}", e.location.trim()));
        }
        text
    }

    /// The moment on a day's timeline under the pointer, to the minute.
    fn moment(&self, frame: &Frame, x: f64, y: f64) -> Option<(usize, NaiveDateTime)> {
        self.layouts(frame).iter().enumerate().find_map(|(d, l)| {
            let g = l.geo;
            let (t, c) = if g.vertical { (y, x) } else { (x, y) };
            if g.len <= 0.0 || !(g.start..=g.start + g.len).contains(&t) || !(g.cross..=g.cross + g.breadth).contains(&c) {
                return None;
            }
            let minutes = ((t - g.start) / g.len * 1440.0).round() as i64;
            Some((d, self.days[d].date.and_hms_opt(0, 0, 0)? + chrono::Duration::minutes(minutes)))
        })
    }

    /// The weather line of the tooltip at the hovered moment.
    fn weather_text(&self) -> Option<String> {
        let (_, t) = self.weather_hovered?;
        self.weather.as_ref()?.describe(&self.graphs, t)
    }

    fn plot<'a>(&self, l: &layout::Layout, date: NaiveDate, series: &'a Series) -> weather::Plot<'a> {
        weather::Plot { geo: l.geo, day: date, band: l.events, zero_at_start: self.cfg.weather.zero_at_start(l.geo.vertical), series }
    }
}

impl Plugin for Calendar {
    type Config = Config;
    type Msg = Msg;

    fn start(cfg: Config, frame: &Frame, tx: Tx<Msg>) -> Result<Self> {
        Calendar::check(&cfg)?;
        place::check(&frame.location).map_err(|e| anyhow::anyhow!("location profile {:?}: {e}", frame.location.profile))?;
        let mut urls = Vec::new();
        for (i, f) in cfg.calendars.iter().enumerate() {
            let url = if !f.url.is_empty() {
                f.url.clone()
            } else if !f.path.is_empty() {
                format!("file://{}", frame.resolve_path(&f.path).display())
            } else {
                let path = frame.resolve_path(&f.url_file);
                std::fs::read_to_string(&path).map_err(|e| anyhow::anyhow!("calendars[{i}].url_file {}: {e}", path.display()))?.trim().to_owned()
            };
            urls.push(url);
        }
        // Cached copies make events appear instantly (and offline).
        let feeds: Vec<Option<String>> = (0..urls.len()).map(|i| std::fs::read_to_string(cache_path(&frame.instance, i)).ok()).collect();
        let refresh = Duration::from_secs(cfg.refresh_seconds);
        for (i, url) in urls.into_iter().enumerate() {
            let tx = tx.clone();
            std::thread::spawn(move || loop {
                if !tx.send(Msg::Fetched(i, fetch(&url).map_err(|e| format!("{} ({})", e, redact(&url))))) {
                    return;
                }
                std::thread::sleep(refresh);
            });
        }
        tick::every_minute(tx.clone(), || Msg::Tick);

        let tz_tx = tx.clone();
        zone::set(place::watch_zone(&frame.location, move |tz| {
            let _ = tz_tx.send(Msg::Zone(tz));
        }));

        // Weather: where the location profile says, filled in from the IP address or
        // the system. Looked up in the thread, so start-up does not wait.

        let (mut graphs, mut weather, mut weather_json, mut weather_key) = (vec![], None, None, String::new());
        if cfg.weather.enabled {
            let w = cfg.weather.clone();
            graphs = w.graphs();
            let location = frame.location.clone();
            weather_key = format!("{:?}|{}", (&location.place, location.latitude, location.longitude), w.url(0.0, 0.0));
            let cached = std::fs::read_to_string(weather_cache_path(&frame.instance)).ok().and_then(|t| serde_json::from_str::<CachedWeather>(&t).ok());
            weather_json = cached.filter(|c| c.key == weather_key).map(|c| c.forecast);
            weather = weather_json.as_deref().and_then(|j| Series::parse(j).ok());
            let (tx, refresh) = (tx.clone(), Duration::from_secs(w.refresh_minutes * 60));
            std::thread::spawn(move || loop {
                let result = place::coordinates(&location).and_then(|c| {
                    let url = w.url(c.latitude, c.longitude);
                    fetch(&url).map_err(|e| format!("{e} ({url})"))
                });
                if !tx.send(Msg::Weather(result)) {
                    return;
                }
                std::thread::sleep(refresh);
            });
        }

        let now = zone::now();
        let mut cal = Calendar {
            last_error: vec![None; feeds.len()],
            tx: Some(tx),
            feeds,
            days: vec![],
            day: now.date(),
            now,
            hovered: None,
            date_hovered: None,
            leaves: 0,
            graphs,
            weather,
            weather_json,
            weather_key,
            weather_error: None,
            weather_hovered: None,
            cfg,
        };
        cal.reexpand();
        Ok(cal)
    }

    fn update(&mut self, msg: Msg, frame: &Frame) -> bool {
        match msg {
            Msg::Tick => {
                let was_today = self.day == self.today();
                self.now = zone::now();
                // At midnight, follow to the new day unless another day is being browsed.
                if was_today {
                    self.show(self.today());
                }
            }
            Msg::Zone(tz) => {
                log::info!("time zone {tz:?} (from the IP address)");
                let was_today = self.day == self.today();
                zone::set(tz);
                self.now = zone::now();
                self.weather = self.weather_json.as_deref().and_then(|j| Series::parse(j).ok());
                if was_today && self.day != self.today() {
                    self.day = self.today();
                }
                self.reexpand();
            }
            Msg::ReturnToToday(n) => return n == self.leaves && self.show(self.today()),
            Msg::Fetched(i, Ok(text)) => {
                self.last_error[i] = None;
                if self.feeds[i].as_ref() == Some(&text) {
                    return false;
                }
                let path = cache_path(&frame.instance, i);
                let _ = std::fs::create_dir_all(path.parent().unwrap()).and_then(|_| std::fs::write(&path, &text));
                self.feeds[i] = Some(text);
                self.reexpand();
            }
            Msg::Fetched(i, Err(e)) => {
                // Keep the last good data; log each distinct error once.
                if self.last_error[i].as_ref() != Some(&e) {
                    log::warn!("calendars[{i}]: fetch failed: {e}");
                    self.last_error[i] = Some(e);
                }
                return false;
            }
            Msg::Weather(result) => {
                match result.and_then(|json| Series::parse(&json).map(|s| (json, s))) {
                    Ok((json, series)) => {
                        self.weather_error = None;
                        if self.weather.as_ref() == Some(&series) {
                            return false;
                        }
                        let path = weather_cache_path(&frame.instance);
                        let cached = serde_json::to_string(&CachedWeather { key: self.weather_key.clone(), forecast: json.clone() }).unwrap_or_default();
                        self.weather_json = Some(json);
                        let _ = std::fs::create_dir_all(path.parent().unwrap()).and_then(|_| std::fs::write(&path, cached));
                        self.weather = Some(series);
                    }
                    Err(e) => {
                        if self.weather_error.as_ref() != Some(&e) {
                            log::warn!("weather: fetch failed: {e}");
                            self.weather_error = Some(e);
                        }
                        return false;
                    }
                }
            }
        }
        true
    }

    fn mouse(&mut self, ev: &Mouse, frame: &Frame, out: &mut Out) -> bool {
        let hovered = ev.pointer().and_then(|p| p.target("ev-")).and_then(|n| n.parse::<usize>().ok()).filter(|&n| self.locate(n).is_some());
        let date_hovered = ev.pointer().and_then(|p| p.target("date-")).and_then(|n| n.parse::<usize>().ok()).filter(|&n| n < self.days.len());
        let weather_hovered = match ev.pointer() {
            Some(p) if p.inside && self.weather.is_some() && !self.graphs.is_empty() => self.moment(frame, p.x, p.y),
            _ => None,
        };
        match ev {
            Mouse::Leave => {
                // Any later mouseleave (or enter) makes this one's timer stale.
                self.leaves += 1;
                let mut redraw = self.hovered.take().is_some() | self.weather_hovered.take().is_some();
                self.date_hovered = None;
                if self.cfg.return_to_current_day && self.day != self.today() {
                    match (self.cfg.return_to_current_day_timeout_s, &self.tx) {
                        (0, _) | (_, None) => redraw |= self.show(self.today()),
                        (secs, Some(tx)) => {
                            let (tx, n) = (tx.clone(), self.leaves);
                            std::thread::spawn(move || {
                                std::thread::sleep(Duration::from_secs(secs));
                                tx.send(Msg::ReturnToToday(n));
                            });
                        }
                    }
                }
                return redraw;
            }
            Mouse::Wheel(_, _, dy) if *dy != 0.0 => {
                let step = if (*dy > 0.0) != self.cfg.reverse_scroll { 1 } else { -1 };
                let Some(day) = self.day.checked_add_signed(chrono::Duration::days(step)) else { return false };
                self.show(day);
                // The bar re-hit-tests the new frame and sends a mousemove, which brings the tooltip back.
                (self.date_hovered, self.weather_hovered) = (None, None);
                out.hide_tooltip();
                return true;
            }
            Mouse::Enter(_) => self.leaves += 1,
            Mouse::Move(_) => {}
            _ => return false,
        }
        if (hovered, date_hovered, weather_hovered) == (self.hovered, self.date_hovered, self.weather_hovered) {
            return false;
        }
        (self.hovered, self.date_hovered, self.weather_hovered) = (hovered, date_hovered, weather_hovered);
        if self.cfg.tooltip {
            let weather = self.weather_text();
            match (hovered.and_then(|n| self.locate(n)), date_hovered, weather) {
                (Some((d, i)), _, weather) => {
                    let text = self.tooltip_text(&self.days[d].events[i]);
                    let text = weather.map_or(text.clone(), |w| format!("{text}\n{w}"));
                    out.tooltip(text, Some(self.layouts(frame)[d].rects[i]))
                }
                (None, Some(d), _) => out.tooltip(self.days[d].date.format("%A %-d %B %Y").to_string(), self.layouts(frame)[d].date.as_ref().map(|b| b.rect)),
                // No anchor: GTK hides a tooltip once the pointer leaves its anchor, so
                // the whole slot is the area and the tooltip appears at the cursor.
                (None, None, Some(w)) => out.tooltip(w, None),
                (None, None, None) => out.hide_tooltip(),
            }
        }
        true
    }

    fn render(&self, frame: &Frame) -> String {
        let mut s = Svg::new(frame.width, frame.height);
        let text_color = if self.cfg.text_color.is_empty() { frame.style.color.clone() } else { self.cfg.text_color.clone() };
        let text_color = if text_color.is_empty() { "#cdd6f4".to_owned() } else { text_color };
        let font = (if frame.style.font_size > 0.0 { frame.style.font_size } else { 11.0 }).min(10.0);
        let family = esc(&frame.style.font_family);
        let today = self.today();
        // `ev-<n>` ids count through the events of all days.
        let mut first_id = 0;
        for (k, (day, l)) in self.days.iter().zip(self.layouts(frame)).enumerate() {
            let (date, geo) = (day.date, l.geo);
            if let Some(d) = &l.date {
                // Hit area (for the full-date tooltip), lightly highlighted on today.
                let fill = match (date == today, self.cfg.today_highlight.as_str()) {
                    (false, _) => r##"fill="#000" fill-opacity="0.01""##.to_owned(),
                    (true, "") => format!(r#"fill="{text_color}" fill-opacity="0.15""#),
                    (true, c) => format!(r#"fill="{c}""#),
                };
                s.rect(d.rect.x + 1.0, d.rect.y + 1.0, d.rect.w - 2.0, d.rect.h - 2.0, &format!(r#"id="date-{k}" rx="3" {fill}"#));
                let anchor = if geo.vertical { "middle" } else { "start" };
                let text = date.format("%a %-d").to_string().to_lowercase();
                s.text(d.text.0, d.text.1, &text, &format!(r#"font-size="{}" font-family="{family}" fill="{text_color}" text-anchor="{anchor}""#, num(d.font_size)));
            }

            // Hour ticks and labels.
            for h in (0..=24).step_by(l.hour_step as usize) {
                let t = geo.t(h as f64 * 60.0);
                let r = geo.rect(t, t, l.events.0, l.events.1);
                s.line(r.x, r.y, r.x + r.w, r.y + r.h, &format!(r#"stroke="{text_color}" stroke-opacity="0.2" stroke-width="1""#));
                if let (Some((c0, c1)), true) = (l.labels, h < 24) {
                    let anchor = if geo.vertical || h == 0 { "start" } else { "middle" };
                    let band = geo.rect(t, t, c0, c1);
                    let (x, y) = if geo.vertical { (band.x + 1.0, t + font) } else { (t + if h == 0 { 1.0 } else { 0.0 }, band.y + band.h - 2.0) };
                    s.text(x, y, &format!("{h:02}"), &format!(r#"font-size="{}" font-family="{family}" fill="{text_color}" fill-opacity="0.7" text-anchor="{anchor}""#, num(font)));
                }
            }

            // Events (per feed) and weather graphs, bottom (lowest z_index) first; at the
            // same z_index, events go below graphs.
            let plot = self.weather.as_ref().map(|series| self.plot(&l, date, series));
            if let Some(p) = &plot {
                p.clip(&mut s, k);
            }
            let mut layers: Vec<(i32, Option<&Graph>)> = day.events.iter().map(|e| (e.z_index, None)).collect();
            layers.extend(plot.as_ref().map_or(&[][..], |_| &self.graphs[..]).iter().map(|g| (g.z_index, Some(g))));
            layers.sort_by_key(|(z, g)| (*z, g.is_some()));
            layers.dedup();
            for (z, graph) in layers {
                if let (Some(g), Some(p)) = (graph, &plot) {
                    p.draw(&mut s, k, g);
                    continue;
                }
                for (i, (e, r)) in day.events.iter().zip(&l.rects).enumerate() {
                    if e.z_index != z || r.w <= 0.0 || r.h <= 0.0 {
                        continue;
                    }
                    let i = first_id + i;
                    let outline = if self.hovered == Some(i) {
                        let c = if self.cfg.hover_outline.is_empty() { &text_color } else { &self.cfg.hover_outline };
                        format!(r#" stroke="{c}" stroke-width="1.5""#)
                    } else {
                        String::new()
                    };
                    s.rect(r.x, r.y, r.w, r.h, &format!(r#"id="ev-{i}" rx="2" fill="{}" fill-opacity="{}"{outline}"#, e.color, num(e.opacity)));
                    let size = font.min(r.h * 0.8);
                    if e.show_text && !e.all_day && r.w >= 14.0 && r.h >= 7.0 {
                        // A nested <svg> clips the title to its event.
                        s.raw(&format!(
                            r#"<svg x="{}" y="{}" width="{}" height="{}"><text x="2" y="{}" font-size="{}" font-family="{family}" fill="{}">{}</text></svg>"#,
                            num(r.x), num(r.y), num(r.w), num(r.h), num((r.h + size) / 2.0 - 1.0), num(size), self.cfg.event_text_color, esc(&e.title)
                        ));
                    }
                }
            }

            // Progress: shade the elapsed part of the day (all of a past day, none of a future
            // one), then the now line on top.
            let now_t = geo.t(layout::minutes(self.now, date));
            if date <= today {
                let past = geo.rect(geo.t(0.0), now_t, 0.0, geo.breadth);
                s.rect(past.x, past.y, past.w, past.h, &format!(r#"fill="{}""#, self.cfg.past_shade));
            }
            if date == today {
                let line = geo.rect(now_t, now_t, 0.0, geo.breadth);
                s.line(line.x, line.y, line.x + line.w, line.y + line.h, &format!(r#"stroke="{}" stroke-width="{}""#, self.cfg.now_line_color, num(self.cfg.now_line_width)));
            }
            // Dots on the graphs at the hovered moment.
            if let (Some((d, t)), Some(series)) = (self.weather_hovered, &self.weather) {
                if d == k {
                    self.plot(&l, date, series).dots(&mut s, &self.graphs, t, &text_color);
                }
            }
            first_id += day.events.len();
        }
        s.finish()
    }
}

fn main() {
    dool_plugin_sdk::run::<Calendar>(
        dool_plugin_sdk::Describe { name: "today", description: "a day's events from ICS feeds on a timeline", version: env!("CARGO_PKG_VERSION") },
        DEFAULT_CONFIG,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use dool_plugin_sdk::{Pointer, Style};

    fn frame(w: f64, h: f64, orientation: &str) -> Frame {
        Frame {
            instance: "cal".into(),
            bar: "main".into(),
            output: "".into(),
            edge: "top".into(),
            orientation: orientation.into(),
            width: w,
            height: h,
            scale: 1.0,
            style: Style { color: "#ffffff".into(), font_family: "Inter".into(), font_size: 10.0, font_weight: 400 },
            config_dir: "/tmp".into(),
            location: Default::default(),
        }
    }

    fn cal() -> Calendar {
        let day = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
        let ev = |h0: u32, h1: u32, title: &str| Event {
            start: day.and_hms_opt(h0, 0, 0).unwrap(),
            end: day.and_hms_opt(h1, 0, 0).unwrap(),
            title: title.into(),
            location: "Room 1".into(),
            calendar: "work".into(),
            color: "#89b4fa".into(),
            all_day: false,
            show_text: true,
            opacity: 0.85,
            z_index: 0,
        };
        Calendar {
            cfg: Config { show_date: false, ..Config::default() },
            tx: None,
            feeds: vec![],
            days: vec![Day { date: day, events: vec![ev(9, 10, "Standup"), ev(12, 13, "Lunch")] }],
            day,
            now: day.and_hms_opt(12, 0, 0).unwrap(),
            hovered: None,
            date_hovered: None,
            leaves: 0,
            last_error: vec![],
            graphs: vec![],
            weather: None,
            weather_json: None,
            weather_key: String::new(),
            weather_error: None,
            weather_hovered: None,
        }
    }

    fn mv(targets: &[&str]) -> Mouse {
        Mouse::Move(Pointer { targets: targets.iter().map(|t| t.to_string()).collect(), inside: true, ..Default::default() })
    }

    #[test]
    fn renders_ids_now_line_and_shade_in_both_orientations() {
        let c = cal();
        let h = c.render(&frame(480.0, 30.0, "horizontal"));
        assert!(h.contains(r#"id="ev-0""#) && h.contains(r#"id="ev-1""#) && h.contains(">Standup<"));
        // 12:00 is halfway along 480 px: shade 0..240 and the now line at x = 240.
        assert!(h.contains(r##"<rect x="0" y="0" width="240" height="30" fill="#00000066"/>"##), "{h}");
        assert!(h.contains(r#"<line x1="240" y1="0" x2="240" y2="30""#), "{h}");
        let v = c.render(&frame(30.0, 480.0, "vertical"));
        assert!(v.contains(r#"<line x1="0" y1="240" x2="30" y2="240""#), "{v}");
    }

    #[test]
    fn show_text_false_hides_titles_but_keeps_the_events() {
        let mut c = cal();
        c.days[0].events[1].show_text = false;
        let svg = c.render(&frame(480.0, 30.0, "horizontal"));
        assert!(svg.contains(">Standup<") && !svg.contains(">Lunch<"), "{svg}");
        assert!(svg.contains(r#"id="ev-1""#));
        let feed: Feed = serde_json::from_value(serde_json::json!({"path": "a.ics", "color": "#fff"})).unwrap();
        assert!(feed.show_text, "titles are shown by default");
    }

    #[test]
    fn hover_shows_name_tooltip_anchored_at_the_event() {
        let mut c = cal();
        let f = frame(480.0, 30.0, "horizontal");
        let mut out = Out::default();
        assert!(c.mouse(&mv(&["ev-1"]), &f, &mut out));
        let dbg = format!("{out:?}");
        assert!(dbg.contains("Lunch\\n12:00–13:00 · work\\nRoom 1"), "{dbg}");
        assert!(dbg.contains("x: 240.0"), "anchored at the 12:00 event: {dbg}");
        assert!(c.render(&f).contains(r##"id="ev-1" rx="2" fill="#89b4fa" fill-opacity="0.85" stroke="#ffffff""##));

        let mut out = Out::default();
        assert!(!c.mouse(&mv(&["ev-1"]), &f, &mut out), "same event: nothing to do");
        assert_eq!(format!("{out:?}"), "Out { tooltip: None }");

        let mut out = Out::default();
        assert!(c.mouse(&mv(&[]), &f, &mut out));
        assert_eq!(format!("{out:?}"), "Out { tooltip: Some(None) }");
    }

    fn wheel(dy: f64) -> Mouse {
        Mouse::Wheel(Pointer { inside: true, ..Default::default() }, 0.0, dy)
    }

    #[test]
    fn wheel_steps_through_days_with_shade_and_now_line_for_today_only() {
        let mut c = cal();
        let f = frame(480.0, 30.0, "horizontal");
        let today = c.day;
        let shade = r##"fill="#00000066""##;
        assert!(c.mouse(&wheel(1.0), &f, &mut Out::default()));
        assert_eq!(c.day, today.succ_opt().unwrap(), "scrolling down shows the next day");
        let next = c.render(&f);
        assert!(!next.contains(shade) && !next.contains(r##"stroke="#ff5555""##), "a future day has no progress: {next}");
        assert!(c.mouse(&wheel(-1.0), &f, &mut Out::default()));
        assert!(c.mouse(&wheel(-1.0), &f, &mut Out::default()));
        assert_eq!(c.day, today.pred_opt().unwrap(), "scrolling up shows the previous day");
        let prev = c.render(&f);
        assert!(prev.contains(&format!(r#"<rect x="0" y="0" width="480" height="30" {shade}/>"#)), "a past day is fully shaded: {prev}");
        assert!(!prev.contains(r##"stroke="#ff5555""##), "no now line: {prev}");
        assert!(!c.mouse(&wheel(0.0), &f, &mut Out::default()), "horizontal scrolling does nothing");

        // reverse_scroll swaps the directions, the same on a vertical calendar.
        c.cfg.reverse_scroll = true;
        let v = frame(30.0, 480.0, "vertical");
        let day = c.day;
        c.mouse(&wheel(-1.0), &v, &mut Out::default());
        assert_eq!(c.day, day.succ_opt().unwrap(), "up = next day");
        c.mouse(&wheel(1.0), &f, &mut Out::default());
        assert_eq!(c.day, day);
    }

    #[test]
    fn returns_to_today_after_leaving() {
        let mut c = cal();
        let f = frame(480.0, 30.0, "horizontal");
        let today = c.day;
        c.mouse(&wheel(1.0), &f, &mut Out::default());

        // With a timeout, only the latest mouseleave's timer counts.
        c.cfg.return_to_current_day_timeout_s = 5;
        c.leaves = 3;
        assert!(!c.update(Msg::ReturnToToday(2), &f), "stale: the pointer came back since");
        assert!(c.update(Msg::ReturnToToday(3), &f));
        assert_eq!(c.day, today);

        c.mouse(&wheel(-1.0), &f, &mut Out::default());
        c.mouse(&mv(&[]), &f, &mut Out::default());
        c.cfg.return_to_current_day_timeout_s = 0;
        assert!(c.mouse(&Mouse::Leave, &f, &mut Out::default()), "timeout 0: back at once");
        assert_eq!(c.day, today);

        c.cfg.return_to_current_day = false;
        c.mouse(&wheel(1.0), &f, &mut Out::default());
        assert!(!c.mouse(&Mouse::Leave, &f, &mut Out::default()));
        assert_ne!(c.day, today, "switched off: stays on the browsed day");
    }

    #[test]
    fn date_header_shows_day_name_and_highlights_today() {
        let mut c = cal();
        c.cfg.show_date = true;
        let f = frame(480.0, 30.0, "horizontal");
        let h = c.render(&f);
        assert!(h.contains(">mon 5<") && h.contains(r#"fill-opacity="0.15""#), "2026-01-05 is today, a Monday: {h}");
        assert!(!h.contains(r##"<line x1="240" y1="0" x2="240" y2="30" stroke="#ff5555""##), "the timeline starts after the header: {h}");

        let mut out = Out::default();
        assert!(c.mouse(&mv(&["date-0"]), &f, &mut out));
        assert!(format!("{out:?}").contains("Monday 5 January 2026"), "{out:?}");

        c.mouse(&wheel(1.0), &f, &mut Out::default());
        let next = c.render(&f);
        assert!(next.contains(">tue 6<") && !next.contains(r#"fill-opacity="0.15""#), "{next}");

        let v = c.render(&frame(48.0, 480.0, "vertical"));
        assert!(v.contains(">tue 6<"), "one line on a vertical bar too: {v}");
    }

    #[test]
    fn days_backward_and_forward_are_stacked_across_the_bar() {
        let mut c = cal();
        (c.cfg.show_date, c.cfg.display_days_backward, c.cfg.display_days_forward) = (true, 1, 1);
        c.reexpand();
        let dates: Vec<String> = c.days.iter().map(|d| d.date.to_string()).collect();
        assert_eq!(dates, ["2026-01-04", "2026-01-05", "2026-01-06"]);

        let mut ev = |d: usize, title: &str| {
            let date = c.days[d].date;
            let (start, end) = (date.and_hms_opt(18, 0, 0).unwrap(), date.and_hms_opt(19, 0, 0).unwrap());
            c.days[d].events.push(Event { start, end, title: title.into(), location: "".into(), calendar: "".into(), color: "#a6e3a1".into(), all_day: false, show_text: true, opacity: 0.85, z_index: 0 });
        };
        ev(0, "Gym");
        ev(1, "Dinner");
        ev(2, "Review");
        let f = frame(480.0, 34.0, "horizontal");
        let h = c.render(&f);
        for text in [r#"id="date-0""#, r#"id="date-2""#, ">sun 4<", ">mon 5<", ">tue 6<", r#"id="ev-2""#] {
            assert!(h.contains(text), "{text}: {h}");
        }
        assert_eq!(h.matches(r#"fill-opacity="0.15""#).count(), 1, "only today is highlighted");
        assert_eq!(h.matches(r##"stroke="#ff5555""##).count(), 1, "one now line");

        // ids count through all days: ev-2 is the third day's event, in the bottom row
        // (rows of 10 px, 2 px apart), at the same x as 18:00 on the other days.
        let mut out = Out::default();
        assert!(c.mouse(&mv(&["ev-2"]), &f, &mut out));
        let dbg = format!("{out:?}");
        let l = c.layouts(&f);
        assert!(dbg.contains("Review") && dbg.contains("y: 24.0"), "{dbg}");
        assert_eq!((l[0].rects[0].x, l[0].rects[0].y), (l[2].rects[0].x, 0.0));
        let mut out = Out::default();
        assert!(c.mouse(&mv(&["date-0"]), &f, &mut out));
        assert!(format!("{out:?}").contains("Sunday 4 January 2026"));
    }

    #[test]
    fn config_errors_are_precise() {
        let cfg: Config = serde_json::from_value(serde_json::json!({"calendars": [{"url": "file:///x.ics", "color": "#12"}]})).unwrap();
        let err = Calendar::check(&cfg).unwrap_err().to_string();
        assert!(err.contains("calendars[0].color") && err.contains("#12"), "{err}");
        let two: Config = serde_json::from_value(serde_json::json!({"calendars": [{"url": "file:///x.ics", "path": "x.ics", "color": "#123"}]})).unwrap();
        assert!(Calendar::check(&two).unwrap_err().to_string().contains("exactly one of url, url_file and path"));
        let many: Config = serde_json::from_value(serde_json::json!({"display_days_backward": 20, "display_days_forward": 11})).unwrap();
        assert!(Calendar::check(&many).unwrap_err().to_string().contains("display_days_backward + display_days_forward"));
        let fast: Config = serde_json::from_value(serde_json::json!({"refresh_seconds": 5})).unwrap();
        assert!(Calendar::check(&fast).unwrap_err().to_string().contains("refresh_seconds"));
    }

    #[test]
    fn default_config_is_valid() {
        let mut table: toml::Table = DEFAULT_CONFIG.parse().unwrap();
        table.remove("plugin");
        table.remove("position");
        let c: Config = table.try_into().unwrap();
        assert!(Calendar::check(&c).is_ok());
        assert!(!c.weather.enabled);
        let graphs = c.weather.graphs();
        assert_eq!(graphs, WeatherConfig::default().graphs(), "the documented values are the defaults");
        assert_eq!((graphs[0].kind, graphs[2].kind), (weather::Kind::CloudCover, weather::Kind::Temperature));
        let bad: Config = serde_json::from_value(serde_json::json!({"weather": {"rain": {"unit": "cm"}}})).unwrap();
        assert!(Calendar::check(&bad).unwrap_err().to_string().contains("weather.rain.unit"));
    }

    fn at(x: f64, y: f64, targets: &[&str]) -> Mouse {
        Mouse::Move(Pointer { x, y, targets: targets.iter().map(|t| t.to_string()).collect(), inside: true, ..Default::default() })
    }

    #[test]
    fn weather_graphs_with_dots_and_values_on_hover() {
        let mut c = cal();
        let day = c.day;
        let hourly = |f: fn(u32) -> f64| (0..24).map(|h| (day.and_hms_opt(h, 0, 0).unwrap(), f(h))).collect::<Vec<_>>();
        c.weather = Some(Series { temperature: hourly(|h| 15.0 + h as f64 / 2.0), rain: hourly(|h| if h == 12 { 2.0 } else { 0.0 }), cloud_cover: hourly(|_| 40.0) });
        c.graphs = WeatherConfig::default().graphs();
        let f = frame(480.0, 30.0, "horizontal");
        let svg = c.render(&f);
        assert!(svg.contains(r#"clip-path="url(#wx-clip-0)""#) && svg.contains("url(#wx-temp-0)") && !svg.contains("<circle"), "{svg}");
        assert!(svg.find("wx-clip-0").unwrap() < svg.find(r##"fill="#00000066""##).unwrap(), "graphs under the progress shade");

        // 12:00 is halfway along; off the events: the weather alone, without an anchor.
        let mut out = Out::default();
        assert!(c.mouse(&at(240.0, 25.0, &[]), &f, &mut out));
        let dbg = format!("{out:?}");
        assert!(dbg.contains(r#"Some(Some(("mon 5 12:00 · 21.0 °C · rain 2.0 mm/h · cloud 40%", None)))"#), "{dbg}");
        assert_eq!(c.render(&f).matches("<circle").count(), 3, "a dot on every graph");
        assert!(!c.mouse(&at(240.1, 20.0, &[]), &f, &mut Out::default()), "same minute: nothing to do");

        // On an event: its details, then the weather.
        let mut out = Out::default();
        assert!(c.mouse(&at(250.0, 10.0, &["ev-1"]), &f, &mut out));
        assert!(format!("{out:?}").contains("Room 1\\nmon 5 12:30 · 21.2 °C"), "{out:?}");

        assert!(c.mouse(&Mouse::Leave, &f, &mut Out::default()));
        assert!(!c.render(&f).contains("<circle"));
    }

    #[test]
    fn feeds_set_event_opacity_and_stack_with_the_weather_graphs() {
        let mut c = cal();
        let day = c.day;
        c.weather = Some(Series { cloud_cover: (0..24).map(|h| (day.and_hms_opt(h, 0, 0).unwrap(), 50.0)).collect(), ..Series::default() });
        c.graphs = WeatherConfig::default().graphs();
        let f = frame(480.0, 30.0, "horizontal");
        let svg = c.render(&f);
        let (cloud, ev0, ev1) = (svg.find("#9ca3af").unwrap(), svg.find(r#"id="ev-0""#).unwrap(), svg.find(r#"id="ev-1""#).unwrap());
        assert!(ev0 < cloud && ev1 < cloud, "by default events are below the graphs: {svg}");

        // Lunch's feed on top of the cloud cover (z 1), more see-through.
        (c.days[0].events[1].z_index, c.days[0].events[1].opacity) = (5, 0.4);
        let svg = c.render(&f);
        let (cloud, ev0, ev1) = (svg.find("#9ca3af").unwrap(), svg.find(r#"id="ev-0""#).unwrap(), svg.find(r#"id="ev-1""#).unwrap());
        assert!(ev0 < cloud && cloud < ev1, "{svg}");
        assert!(svg.contains(r##"id="ev-1" rx="2" fill="#89b4fa" fill-opacity="0.4""##) && svg.contains(r##"id="ev-0" rx="2" fill="#89b4fa" fill-opacity="0.85""##));

        let feed: Feed = serde_json::from_value(serde_json::json!({"path": "a.ics", "color": "#fff"})).unwrap();
        assert_eq!((feed.opacity, feed.z_index), (0.85, 0));
        let bad: Config = serde_json::from_value(serde_json::json!({"calendars": [{"path": "a.ics", "color": "#fff", "opacity": 1.5}]})).unwrap();
        assert!(Calendar::check(&bad).unwrap_err().to_string().contains("calendars[0].opacity"));
    }
}
