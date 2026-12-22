//! dool-plugin-day-display: the current date (and, if wanted, time) drawn from an SVG
//! template with `{tag}`s — by default a one-day calendar page showing the month and
//! the day of the month. Point `template` at your own SVG to change the look.

mod template;

use anyhow::{bail, Context, Result};
use chrono::{DateTime, FixedOffset};
use dool_plugin_sdk::place::{self, Zone};
use dool_plugin_sdk::{tick, Frame, Mouse, Out, Plugin, Tx};
use serde::Deserialize;
use std::time::Duration;
use template::{Ctx, Resolution, Template, TAGS};

const DEFAULT_TEMPLATE: &str = include_str!("../templates/page.svg");

const DEFAULT_CONFIG: &str = r##"plugin = "day-display"
# "" = the built-in one-day calendar page; or the path of your own SVG (relative paths
# are relative to this file). `dool-plugin-day-display --default-template` prints the
# built-in one as a starting point.
#
# Tags in the template (and in `tooltip`) are filled in, e.g. for Sunday 29 November
# 2026, 14:05:09.042:
#   {year} 2026   {shortyear} 26   {month} November   {shortmonth} Nov   {monthnum} 11
#   {daynum} 29   {ordinal} th   {day} Sunday   {shortday} Sun   {weekday} 7 (Monday = 1)
#   {yearday} 333   {week} 48 (ISO)   {date} 2026-11-29   {time} 14:05
#   {hour} 14   {hour12} 2   {ampm} PM   {minute} 05   {second} 09   {millisecond} 042
#   {utcoffset} +02:00   {color} / {font}: the bar's CSS text colour / font family
# Formats: {month:upper}, {day:lower}; numbers {daynum:02} (zero-padded), {daynum:2}
# (space-padded). Anything else in braces (e.g. CSS) is left alone.
template = ""
# Hover tooltip; "" = none.
tooltip = "{day} {daynum} {month} {year}"
# The time zone comes from the location profile (locations.toml), chosen with e.g.
#   location_profile = "home"
# Without one (or without a timezone in it): the IP address's time zone, else the
# system's.
# Redraw interval in milliseconds; 0 = as often as the template needs: every minute,
# every second with {second}, every 100 ms with {millisecond}.
interval_ms = 0

[position]
bar = "main"
section = "start"
"##;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Config {
    template: String,
    tooltip: String,
    interval_ms: u64,
}

impl Default for Config {
    fn default() -> Self {
        Config { template: String::new(), tooltip: "{day} {daynum} {month} {year}".into(), interval_ms: 0 }
    }
}

enum Msg {
    Tick,
    /// The time zone of the IP address's location.
    Zone(Zone),
}

struct DayDisplay {
    svg: Template,
    tooltip: Option<Template>,
    tz: Zone,
    now: DateTime<FixedOffset>,
}

/// How often to redraw for a template.
fn interval(svg: &Template, interval_ms: u64) -> Duration {
    if interval_ms > 0 {
        return Duration::from_millis(interval_ms);
    }
    match svg.resolution() {
        Some(Resolution::Millisecond) => Duration::from_millis(100),
        Some(Resolution::Second) => Duration::from_secs(1),
        _ => Duration::from_secs(60),
    }
}

impl DayDisplay {
    fn new(cfg: &Config, frame: &Frame) -> Result<Self> {
        if cfg.interval_ms > 0 && cfg.interval_ms < 10 {
            bail!("interval_ms: must be 0 (auto) or at least 10, got {}", cfg.interval_ms);
        }
        place::check(&frame.location).map_err(|e| anyhow::anyhow!("location profile {:?}: {e}", frame.location.profile))?;
        let tz = place::zone(&frame.location).unwrap_or_default();
        let text = if cfg.template.is_empty() {
            DEFAULT_TEMPLATE.to_owned()
        } else {
            let path = frame.resolve_path(&cfg.template);
            std::fs::read_to_string(&path).with_context(|| format!("template: {}", path.display()))?
        };
        let svg = Template::parse(&text);
        let tooltip = (!cfg.tooltip.is_empty()).then(|| Template::parse(&cfg.tooltip));
        for unknown in svg.unknown.iter().chain(tooltip.iter().flat_map(|t| &t.unknown)) {
            log::warn!("unknown tag {{{unknown}}} (left as is); known: {}", TAGS.iter().map(|t| t.name).collect::<Vec<_>>().join(", "));
        }
        Ok(DayDisplay { svg, tooltip, tz, now: tz.now() })
    }

    fn ctx<'a>(&self, frame: &'a Frame) -> Ctx<'a> {
        let color = if frame.style.color.is_empty() { "#cdd6f4" } else { &frame.style.color };
        let font = if frame.style.font_family.is_empty() { "sans-serif" } else { &frame.style.font_family };
        Ctx { now: self.now, color, font }
    }
}

impl Plugin for DayDisplay {
    type Config = Config;
    type Msg = Msg;

    fn start(cfg: Config, frame: &Frame, tx: Tx<Msg>) -> Result<Self> {
        let d = DayDisplay::new(&cfg, frame)?;
        tick::every(interval(&d.svg, cfg.interval_ms), tx.clone(), || Msg::Tick);
        place::watch_zone(&frame.location, move |tz| {
            let _ = tx.send(Msg::Zone(tz));
        });
        Ok(d)
    }

    fn update(&mut self, msg: Msg, _: &Frame) -> bool {
        if let Msg::Zone(tz) = msg {
            log::info!("time zone {tz:?} (from the IP address)");
            self.tz = tz;
        }
        // The runtime only sends the frame when the picture actually changed.
        self.now = self.tz.now();
        true
    }

    fn mouse(&mut self, ev: &Mouse, frame: &Frame, out: &mut Out) -> bool {
        if let (Mouse::Enter(_), Some(t)) = (ev, &self.tooltip) {
            out.tooltip(t.render(&self.ctx(frame), false), None);
        }
        false
    }

    fn render(&self, frame: &Frame) -> String {
        self.svg.render(&self.ctx(frame), true)
    }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--default-template") {
        print!("{DEFAULT_TEMPLATE}");
        return;
    }
    dool_plugin_sdk::run::<DayDisplay>(
        dool_plugin_sdk::Describe { name: "day-display", description: "the current date from an SVG template", version: env!("CARGO_PKG_VERSION") },
        DEFAULT_CONFIG,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use dool_plugin_sdk::Style;

    fn frame(dir: &str) -> Frame {
        Frame {
            instance: "day".into(),
            bar: "main".into(),
            output: "".into(),
            edge: "top".into(),
            orientation: "horizontal".into(),
            width: 32.0,
            height: 32.0,
            scale: 1.0,
            style: Style { color: "#ffffff".into(), font_family: "Inter".into(), font_size: 10.0, font_weight: 400 },
            config_dir: dir.into(),
            location: Default::default(),
        }
    }

    fn cfg(json: serde_json::Value) -> Config {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn default_template_shows_the_month_and_day() {
        let mut d = DayDisplay::new(&Config::default(), &frame("/tmp")).unwrap();
        d.now = DateTime::parse_from_rfc3339("2026-03-06T09:00:00+02:00").unwrap();
        let svg = d.render(&frame("/tmp"));
        assert!(svg.contains(">MAR</text>") && svg.contains(">6</text>") && svg.contains(r#"font-family="Inter""#), "{svg}");
        assert!(d.svg.unknown.is_empty());
        assert_eq!(interval(&d.svg, 0), Duration::from_secs(60));

        let mut out = Out::default();
        d.mouse(&Mouse::Enter(Default::default()), &frame("/tmp"), &mut out);
        assert!(format!("{out:?}").contains("Friday 6 March 2026"), "{out:?}");
    }

    #[test]
    fn custom_template_relative_to_the_config_and_its_interval() {
        let dir = std::env::temp_dir().join(format!("dool-day-display-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("t.svg"), "<svg><text>{hour}:{minute}:{second}</text></svg>").unwrap();
        let c = cfg(serde_json::json!({"template": "t.svg", "tooltip": ""}));
        let d = DayDisplay::new(&c, &frame(dir.to_str().unwrap())).unwrap();
        assert_eq!(interval(&d.svg, 0), Duration::from_secs(1));
        assert_eq!(interval(&d.svg, 250), Duration::from_millis(250));
        assert!(d.tooltip.is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn config_errors_name_the_key() {
        let f = frame("/tmp");
        let err = |json| DayDisplay::new(&cfg(json), &f).err().unwrap().to_string();
        assert!(err(serde_json::json!({"template": "/nonexistent.svg"})).starts_with("template: /nonexistent.svg"));
        let mut mars = frame("/tmp");
        mars.location.timezone = "Mars/Base".into();
        assert!(DayDisplay::new(&cfg(serde_json::json!({})), &mars).err().unwrap().to_string().contains("timezone: unknown time zone"));
        assert!(serde_json::from_value::<Config>(serde_json::json!({"timezone": "UTC"})).is_err(), "timezone is in the location profile now");
        assert!(err(serde_json::json!({"interval_ms": 5})).contains("interval_ms"));
    }
}
