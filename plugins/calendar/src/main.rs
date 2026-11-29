//! dool-plugin-calendar: today's events from one or more ICS feeds on a 24 h timeline,
//! each feed in its own colour. The elapsed part of the day is shaded like a progress
//! bar and a "now" line runs across the events. Hovering an event shows its name.
//! More days before and after can be shown side by side. The wheel steps through the
//! days (down = next day); after the pointer leaves, the plugin can return to today.

mod ics;
mod layout;

use anyhow::{bail, Result};
use chrono::{Local, NaiveDate, NaiveDateTime};
use dool_plugin_sdk::svg::{check_color, esc, num, Svg};
use dool_plugin_sdk::{tick, Frame, Mouse, Out, Plugin, Tx};
use ics::Event;
use serde::Deserialize;
use std::path::PathBuf;
use std::time::Duration;

const DEFAULT_CONFIG: &str = r##"plugin = "calendar"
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
# A header with a calendar icon, the short day name and the day of the month.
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

# One table per feed, with a colour and exactly one of: `url` (https://, webcal://
# or file://), `url_file` (a file that contains a secret URL) or `path` (a local
# .ics file; relative paths are relative to this file).
# show_text = false draws the feed's events without titles (hover still shows them).
[[calendars]]
name = "work"
url = "https://example.com/work.ics"
color = "#89b4fa"
show_text = true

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
}

fn yes() -> bool {
    true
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
        }
    }
}

enum Msg {
    Fetched(usize, Result<String, String>),
    Tick,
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
}

fn cache_path(instance: &str, i: usize) -> PathBuf {
    dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("days-of-our-lives").join("calendar").join(format!("{instance}-{i}.ics"))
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
            if [&f.url, &f.url_file, &f.path].iter().filter(|s| !s.is_empty()).count() != 1 {
                bail!("calendars[{i}]: set exactly one of url, url_file and path");
            }
        }
        Ok(())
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
                            e.show_text = feed.show_text;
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
}

impl Plugin for Calendar {
    type Config = Config;
    type Msg = Msg;

    fn start(cfg: Config, frame: &Frame, tx: Tx<Msg>) -> Result<Self> {
        Calendar::check(&cfg)?;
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
        let now = Local::now().naive_local();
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
            cfg,
        };
        cal.reexpand();
        Ok(cal)
    }

    fn update(&mut self, msg: Msg, frame: &Frame) -> bool {
        match msg {
            Msg::Tick => {
                let was_today = self.day == self.today();
                self.now = Local::now().naive_local();
                // At midnight, follow to the new day unless another day is being browsed.
                if was_today {
                    self.show(self.today());
                }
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
        }
        true
    }

    fn mouse(&mut self, ev: &Mouse, frame: &Frame, out: &mut Out) -> bool {
        let hovered = ev.pointer().and_then(|p| p.target("ev-")).and_then(|n| n.parse::<usize>().ok()).filter(|&n| self.locate(n).is_some());
        let date_hovered = ev.pointer().and_then(|p| p.target("date-")).and_then(|n| n.parse::<usize>().ok()).filter(|&n| n < self.days.len());
        match ev {
            Mouse::Leave => {
                // Any later mouseleave (or enter) makes this one's timer stale.
                self.leaves += 1;
                let mut redraw = self.hovered.take().is_some();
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
                self.date_hovered = None;
                out.hide_tooltip();
                return true;
            }
            Mouse::Enter(_) => self.leaves += 1,
            Mouse::Move(_) => {}
            _ => return false,
        }
        if (hovered, date_hovered) == (self.hovered, self.date_hovered) {
            return false;
        }
        (self.hovered, self.date_hovered) = (hovered, date_hovered);
        if self.cfg.tooltip {
            match (hovered.and_then(|n| self.locate(n)), date_hovered) {
                (Some((d, i)), _) => out.tooltip(self.tooltip_text(&self.days[d].events[i]), Some(self.layouts(frame)[d].rects[i])),
                (None, Some(d)) => out.tooltip(self.days[d].date.format("%A %-d %B %Y").to_string(), self.layouts(frame)[d].date.as_ref().map(|b| b.rect)),
                (None, None) => out.hide_tooltip(),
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
                calendar_icon(&mut s, d.icon, &text_color);
                let (name, number) = (date.format("%a").to_string(), date.format("%-d").to_string());
                let texts = if d.lines.len() == 1 { vec![format!("{name} {number}")] } else { vec![name, number] };
                for ((x, y), t) in d.lines.iter().zip(texts) {
                    let anchor = if geo.vertical { "middle" } else { "start" };
                    s.text(*x, *y, &t, &format!(r#"font-size="{}" font-family="{family}" fill="{text_color}" text-anchor="{anchor}""#, num(d.font_size)));
                }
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

            // Events.
            for (i, (e, r)) in day.events.iter().zip(&l.rects).enumerate() {
                if r.w <= 0.0 || r.h <= 0.0 {
                    continue;
                }
                let i = first_id + i;
                let outline = if self.hovered == Some(i) {
                    let c = if self.cfg.hover_outline.is_empty() { &text_color } else { &self.cfg.hover_outline };
                    format!(r#" stroke="{c}" stroke-width="1.5""#)
                } else {
                    String::new()
                };
                s.rect(r.x, r.y, r.w, r.h, &format!(r#"id="ev-{i}" rx="2" fill="{}" fill-opacity="0.85"{outline}"#, e.color));
                let size = font.min(r.h * 0.8);
                if e.show_text && !e.all_day && r.w >= 14.0 && r.h >= 7.0 {
                    // A nested <svg> clips the title to its event.
                    s.raw(&format!(
                        r#"<svg x="{}" y="{}" width="{}" height="{}"><text x="2" y="{}" font-size="{}" font-family="{family}" fill="{}">{}</text></svg>"#,
                        num(r.x), num(r.y), num(r.w), num(r.h), num((r.h + size) / 2.0 - 1.0), num(size), self.cfg.event_text_color, esc(&e.title)
                    ));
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
            first_id += day.events.len();
        }
        s.finish()
    }
}

/// A tear-off calendar page: outline, header line, two binder rings and a grid of days.
fn calendar_icon(s: &mut Svg, r: dool_plugin_sdk::Rect, color: &str) {
    let u = r.w / 16.0;
    let stroke = format!(r#"stroke="{color}" stroke-width="{}" stroke-linecap="round" fill="none""#, num((1.2 * u).max(1.0)));
    s.rect(r.x + u, r.y + 2.5 * u, 14.0 * u, 12.5 * u, &format!(r#"rx="{}" {stroke}"#, num(1.5 * u)));
    s.line(r.x + u, r.y + 6.0 * u, r.x + 15.0 * u, r.y + 6.0 * u, &stroke);
    for x in [5.0, 11.0] {
        s.line(r.x + x * u, r.y + u, r.x + x * u, r.y + 4.0 * u, &stroke);
    }
    for (row, col) in (0..2).flat_map(|row| (0..3).map(move |col| (row, col))) {
        let (x, y) = (r.x + (4.0 + 4.0 * col as f64) * u, r.y + (9.0 + 3.5 * row as f64) * u);
        s.rect(x - u, y - u, 2.0 * u, 2.0 * u, &format!(r#"fill="{color}""#));
    }
}

fn main() {
    dool_plugin_sdk::run::<Calendar>(
        dool_plugin_sdk::Describe { name: "calendar", description: "a day's events from ICS feeds on a timeline", version: env!("CARGO_PKG_VERSION") },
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
    fn date_header_shows_icon_day_name_and_highlights_today() {
        let mut c = cal();
        c.cfg.show_date = true;
        let f = frame(480.0, 30.0, "horizontal");
        let h = c.render(&f);
        assert!(h.contains(">Mon 5<") && h.contains(r#"fill-opacity="0.15""#), "2026-01-05 is today, a Monday: {h}");
        assert!(!h.contains(r##"<line x1="240" y1="0" x2="240" y2="30" stroke="#ff5555""##), "the timeline starts after the header: {h}");

        let mut out = Out::default();
        assert!(c.mouse(&mv(&["date-0"]), &f, &mut out));
        assert!(format!("{out:?}").contains("Monday 5 January 2026"), "{out:?}");

        c.mouse(&wheel(1.0), &f, &mut Out::default());
        let next = c.render(&f);
        assert!(next.contains(">Tue 6<") && !next.contains(r#"fill-opacity="0.15""#), "{next}");

        let v = c.render(&frame(48.0, 480.0, "vertical"));
        assert!(v.contains(">Tue<") && v.contains(">6<"), "two lines on a vertical bar: {v}");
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
            c.days[d].events.push(Event { start, end, title: title.into(), location: "".into(), calendar: "".into(), color: "#a6e3a1".into(), all_day: false, show_text: true });
        };
        ev(0, "Gym");
        ev(1, "Dinner");
        ev(2, "Review");
        let f = frame(480.0, 34.0, "horizontal");
        let h = c.render(&f);
        for text in [r#"id="date-0""#, r#"id="date-2""#, ">Sun 4<", ">Mon 5<", ">Tue 6<", r#"id="ev-2""#] {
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
}
