//! dool-plugin-weather: the weather at a place, from Open-Meteo (free, no API key),
//! drawn from an SVG template with `{tag}`s — by default the weather icon with the
//! current temperature and today's min and max. Hovering shows a short report, e.g.
//! "high uv, cloudy with 60% chance of thundershowers late afternoon".

mod forecast;
mod icons;
mod template;

use anyhow::{bail, Context, Result};
use dool_plugin_sdk::place::{self, Coordinates as Place};
use dool_plugin_sdk::{Frame, Location, Mouse, Out, Plugin, Tx};
use forecast::Forecast;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;
use template::{Template, TAGS};

const DEFAULT_TEMPLATE: &str = include_str!("../templates/default.svg");
const FORECAST_URL: &str = "https://api.open-meteo.com/v1/forecast";
/// Shown for numbers while there is no forecast yet.
const NO_VALUE: &str = "–";

const DEFAULT_CONFIG: &str = r##"plugin = "weather"
# Where comes from the location profile (locations.toml), chosen with e.g.
#   location_profile = "home"
# A profile gives `place` (a city or suburb, geocoded) or `latitude` / `longitude`, and
# `name` for {place}. Without them: the IP address's location, else that of the
# system's time zone.
# celsius | fahrenheit
temperature_unit = "celsius"
# kmh | ms | mph | kn
wind_speed_unit = "kmh"
# How often to fetch the forecast, in minutes (at least 1).
refresh_minutes = 15
# "" = the built-in template (the icon, the current temperature and today's min–max);
# or the path of your own SVG (relative paths are relative to this file).
# `dool-plugin-weather --default-template` prints the built-in one as a starting point.
#
# Tags in the template (and in `tooltip`), with example values:
#   {icon}  the weather icon: an <svg> that fills the element it is in, e.g.
#           <svg x="0" y="0" width="100" height="100">{icon}</svg>
#   {temp} 28 (now)   {min} 17   {max} 31 (today)   {feels} 26   {unit} °C
#   {summary} partly cloudy   {report} high uv, cloudy with 60% chance of rain …
#   {chance} 60 (%)   {uv} 9 (the highest in the next 12 hours)   {humidity} 18 (%)
#   {wind} 15   {windunit} km/h   {place} Pretoria   {updated} 17:15
#   {color} / {font}: the bar's CSS text colour / font family
# Words take formats: {summary:upper}, {place:lower}.
template = ""
# fill (in colour) | monochrome (in the CSS text colour)
icon_style = "fill"
# Hover tooltip; "" = none.
tooltip = "{report}\n{temp}{unit} now, {min}–{max}{unit} today · {place}"

[position]
bar = "main"
section = "end"
"##;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Config {
    temperature_unit: String,
    wind_speed_unit: String,
    refresh_minutes: u64,
    template: String,
    icon_style: String,
    tooltip: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            temperature_unit: "celsius".into(),
            wind_speed_unit: "kmh".into(),
            refresh_minutes: 15,
            template: String::new(),
            icon_style: "fill".into(),
            tooltip: "{report}\n{temp}{unit} now, {min}–{max}{unit} today · {place}".into(),
        }
    }
}

const WIND_UNITS: &[(&str, &str)] = &[("kmh", "km/h"), ("ms", "m/s"), ("mph", "mph"), ("kn", "kn")];

impl Config {
    /// Validate, with error messages that name the key.
    fn check(&self) -> Result<()> {
        if !["celsius", "fahrenheit"].contains(&self.temperature_unit.as_str()) {
            bail!("temperature_unit: expected celsius | fahrenheit, got {:?}", self.temperature_unit);
        }
        if !WIND_UNITS.iter().any(|(u, _)| *u == self.wind_speed_unit) {
            bail!("wind_speed_unit: expected kmh | ms | mph | kn, got {:?}", self.wind_speed_unit);
        }
        if self.refresh_minutes < 1 {
            bail!("refresh_minutes: must be at least 1, got {}", self.refresh_minutes);
        }
        if !icons::STYLES.contains(&self.icon_style.as_str()) {
            bail!("icon_style: expected fill | monochrome, got {:?}", self.icon_style);
        }
        Ok(())
    }

    /// Everything a cached forecast depends on.
    fn cache_key(&self, loc: &Location) -> String {
        format!("{}|{:?}|{:?}|{}|{}|{}", loc.place.trim(), loc.latitude, loc.longitude, loc.name, self.temperature_unit, self.wind_speed_unit)
    }

    fn forecast_query(&self, p: &Place) -> Vec<(&'static str, String)> {
        let mut q: Vec<_> = forecast::QUERY.iter().map(|(k, v)| (*k, v.to_string())).collect();
        q.extend([
            ("latitude", format!("{:.4}", p.latitude)),
            ("longitude", format!("{:.4}", p.longitude)),
            ("temperature_unit", self.temperature_unit.clone()),
            ("wind_speed_unit", self.wind_speed_unit.clone()),
        ]);
        q
    }
}

/// The last forecast, so the weather shows at once on start (and offline).
#[derive(Serialize, Deserialize)]
struct Cached {
    key: String,
    place: Place,
    forecast: String,
}

fn cache_path(instance: &str) -> PathBuf {
    dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("days-of-our-lives").join("weather").join(format!("{instance}.json"))
}

fn get(url: &str, query: &[(&str, String)]) -> Result<String, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).build().into();
    let req = query.iter().fold(agent.get(url), |r, (k, v)| r.query(k, v));
    let mut resp = req.call().map_err(|e| e.to_string())?;
    resp.body_mut().with_config().limit(4 * 1024 * 1024).read_to_string().map_err(|e| e.to_string())
}

enum Msg {
    Fetched(Result<(Place, String), String>),
}

struct Weather {
    cfg: Config,
    location: Location,
    svg: Template,
    tooltip: Option<Template>,
    place: Option<Place>,
    forecast: Option<Forecast>,
    last_error: Option<String>,
    /// Where new forecasts are cached; None in tests.
    cache: Option<PathBuf>,
}

fn number(v: Option<f64>) -> String {
    v.map_or(NO_VALUE.into(), |v| format!("{}", v.round() as i64))
}

impl Weather {
    fn new(cfg: Config, frame: &Frame) -> Result<Self> {
        cfg.check()?;
        place::check(&frame.location).map_err(|e| anyhow::anyhow!("location profile {:?}: {e}", frame.location.profile))?;
        let text = if cfg.template.is_empty() {
            DEFAULT_TEMPLATE.to_owned()
        } else {
            let path = frame.resolve_path(&cfg.template);
            std::fs::read_to_string(&path).with_context(|| format!("template: {}", path.display()))?
        };
        let svg = Template::parse(&text);
        let tooltip = (!cfg.tooltip.is_empty()).then(|| Template::parse(&cfg.tooltip));
        for unknown in svg.unknown.iter().chain(tooltip.iter().flat_map(|t| &t.unknown)) {
            log::warn!("unknown tag {{{unknown}}} (left as is); known: {}", TAGS.iter().map(|(t, _)| *t).collect::<Vec<_>>().join(", "));
        }
        let location = frame.location.clone();
        let place = location.latitude.is_some().then(|| place::coordinates(&location).ok()).flatten();
        Ok(Weather { cfg, location, svg, tooltip, place, forecast: None, last_error: None, cache: None })
    }

    /// The value of tag `name`.
    fn value(&self, name: &str, frame: &Frame) -> String {
        let color = if frame.style.color.is_empty() { "#cdd6f4" } else { &frame.style.color };
        let f = self.forecast.as_ref();
        let c = f.map(|f| &f.current);
        match name {
            "icon" => icons::svg(f.map_or("not-available", |f| f.icon()), &self.cfg.icon_style, color),
            "temp" => number(c.and_then(|c| c.temperature_2m)),
            "min" => number(f.and_then(Forecast::min)),
            "max" => number(f.and_then(Forecast::max)),
            "feels" => number(c.and_then(|c| c.apparent_temperature)),
            "unit" => (if self.cfg.temperature_unit == "fahrenheit" { "°F" } else { "°C" }).into(),
            "summary" => f.map(Forecast::summary).unwrap_or_default(),
            "report" => match (f, &self.last_error) {
                (Some(f), _) => f.report(),
                (None, Some(e)) => format!("no weather: {e}"),
                (None, None) => "no weather yet".into(),
            },
            "chance" => number(f.and_then(Forecast::chance)),
            "uv" => number(f.and_then(Forecast::uv)),
            "humidity" => number(c.and_then(|c| c.relative_humidity_2m)),
            "wind" => number(c.and_then(|c| c.wind_speed_10m)),
            "windunit" => WIND_UNITS.iter().find(|(u, _)| *u == self.cfg.wind_speed_unit).map_or("", |(_, l)| l).into(),
            "place" => match (&self.location.name, &self.place) {
                (n, _) if !n.is_empty() => n.clone(),
                (_, Some(p)) => p.name.clone(),
                _ => self.location.place.split(',').next().unwrap_or("").trim().to_owned(),
            },
            "updated" => f.and_then(Forecast::now).map(|t| t.format("%H:%M").to_string()).unwrap_or_default(),
            "color" => color.into(),
            "font" => (if frame.style.font_family.is_empty() { "sans-serif" } else { &frame.style.font_family }).into(),
            _ => String::new(),
        }
    }

    /// Take a cached forecast if it was fetched with the same settings.
    fn load_cache(&mut self, text: &str) {
        let Ok(c) = serde_json::from_str::<Cached>(text) else { return };
        if c.key == self.cfg.cache_key(&self.location) {
            self.forecast = Forecast::parse(&c.forecast).ok();
            self.place = Some(c.place);
        }
    }
}

impl Plugin for Weather {
    type Config = Config;
    type Msg = Msg;

    fn start(cfg: Config, frame: &Frame, tx: Tx<Msg>) -> Result<Self> {
        let mut w = Weather::new(cfg, frame)?;
        let path = cache_path(&frame.instance);
        if let Ok(text) = std::fs::read_to_string(&path) {
            w.load_cache(&text);
        }
        w.cache = Some(path);
        // One thread: look the place up (once), then fetch the forecast every refresh.
        let (cfg, location, mut place, refresh) = (w.cfg.clone(), w.location.clone(), w.place.clone(), Duration::from_secs(w.cfg.refresh_minutes * 60));
        std::thread::spawn(move || loop {
            let result = match place.clone().map_or_else(|| place::coordinates(&location), Ok) {
                Ok(p) => get(FORECAST_URL, &cfg.forecast_query(&p)).map_err(|e| format!("forecast failed: {e}")).and_then(|json| Forecast::parse(&json).map(|_| (p, json))),
                Err(e) => Err(e),
            };
            if let Ok((p, _)) = &result {
                place = Some(p.clone());
            }
            // After a failure (offline, say), try again within a minute.
            let wait = if result.is_ok() { refresh } else { refresh.min(Duration::from_secs(60)) };
            if !tx.send(Msg::Fetched(result)) {
                return;
            }
            std::thread::sleep(wait);
        });
        Ok(w)
    }

    fn update(&mut self, Msg::Fetched(result): Msg, _: &Frame) -> bool {
        match result {
            Ok((place, json)) => {
                self.last_error = None;
                self.forecast = Forecast::parse(&json).ok();
                if let Some(path) = &self.cache {
                    let text = serde_json::to_string(&Cached { key: self.cfg.cache_key(&self.location), place: place.clone(), forecast: json }).unwrap_or_default();
                    let _ = std::fs::create_dir_all(path.parent().unwrap()).and_then(|_| std::fs::write(path, text));
                }
                self.place = Some(place);
                true
            }
            Err(e) => {
                // Keep the last good forecast; log each distinct error once.
                if self.last_error.as_ref() != Some(&e) {
                    log::warn!("{e}");
                    self.last_error = Some(e);
                }
                self.forecast.is_none()
            }
        }
    }

    fn mouse(&mut self, ev: &Mouse, frame: &Frame, out: &mut Out) -> bool {
        if let (Mouse::Enter(_), Some(t)) = (ev, &self.tooltip) {
            out.tooltip(t.render(|name| self.value(name, frame), false), None);
        }
        false
    }

    fn render(&self, frame: &Frame) -> String {
        self.svg.render(|name| self.value(name, frame), true)
    }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--default-template") {
        print!("{DEFAULT_TEMPLATE}");
        return;
    }
    dool_plugin_sdk::run::<Weather>(
        dool_plugin_sdk::Describe { name: "weather", description: "the weather from Open-Meteo, drawn from an SVG template", version: env!("CARGO_PKG_VERSION") },
        DEFAULT_CONFIG,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use dool_plugin_sdk::Style;

    const PRETORIA: &str = include_str!("../testdata/pretoria.json");

    fn frame() -> Frame {
        Frame {
            instance: "weather".into(),
            bar: "main".into(),
            output: "".into(),
            edge: "top".into(),
            orientation: "horizontal".into(),
            width: 64.0,
            height: 32.0,
            scale: 1.0,
            style: Style { color: "#ffffff".into(), font_family: "Inter".into(), font_size: 10.0, font_weight: 400 },
            config_dir: "/tmp".into(),
            location: Location { place: "Pretoria".into(), ..Default::default() },
        }
    }

    fn cfg(json: serde_json::Value) -> Config {
        serde_json::from_value(json).unwrap()
    }

    fn at(location: Location) -> Frame {
        Frame { location, ..frame() }
    }

    fn weather(json: serde_json::Value) -> Weather {
        weather_in(json, frame())
    }

    fn weather_in(json: serde_json::Value, f: Frame) -> Weather {
        let mut w = Weather::new(cfg(json), &f).unwrap();
        let place = w.place.clone().unwrap_or(Place { name: "Pretoria".into(), latitude: -25.7, longitude: 28.2 });
        w.update(Msg::Fetched(Ok((place, PRETORIA.into()))), &frame());
        w
    }

    /// Draw `svg` with resvg (as the bar does) and count the opaque pixels in the
    /// left and right halves.
    fn paint(svg: &str) -> (usize, usize) {
        use resvg::{tiny_skia, usvg};
        let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).unwrap();
        let (w, h) = (tree.size().width() as u32, tree.size().height() as u32);
        let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
        resvg::render(&tree, tiny_skia::Transform::identity(), &mut pm.as_mut());
        let opaque = |x0: u32, x1: u32| (0..h).flat_map(|y| (x0..x1).map(move |x| (x, y))).filter(|&(x, y)| pm.pixel(x, y).unwrap().alpha() > 0).count();
        (opaque(0, w / 2), opaque(w / 2, w))
    }

    #[test]
    fn default_template_shows_icon_temperature_and_range() {
        let mut w = weather(serde_json::json!({}));
        let svg = w.render(&frame());
        assert!(svg.contains(r#"<g id="clear-day""#) && svg.contains(">29°<") && svg.contains(">17°–31°<"), "{svg}");
        let (icon, _) = paint(&svg);
        assert!(icon > 1000, "the icon is drawn: {icon} pixels");

        let mut out = Out::default();
        w.mouse(&Mouse::Enter(Default::default()), &frame(), &mut out);
        assert!(format!("{out:?}").contains(r#"moderate uv, sunny\n29°C now, 17–31°C today · Pretoria"#), "{out:?}");
    }

    #[test]
    fn without_a_forecast_it_shows_not_available() {
        let mut w = Weather::new(cfg(serde_json::json!({"icon_style": "monochrome"})), &at(Location { place: "Hatfield, England".into(), ..Default::default() })).unwrap();
        let svg = w.render(&frame());
        assert!(svg.contains(r#"<g id="not-available""#) && svg.contains(r##"color="#ffffff""##) && svg.contains(">–°<"), "{svg}");
        assert_eq!(w.value("place", &frame()), "Hatfield");
        w.update(Msg::Fetched(Err("forecast failed: timeout".into())), &frame());
        assert_eq!(w.value("report", &frame()), "no weather: forecast failed: timeout");
    }

    #[test]
    fn tags_units_and_coordinates() {
        let w = weather_in(serde_json::json!({"temperature_unit": "fahrenheit", "wind_speed_unit": "mph", "template": "", "tooltip": ""}), at(Location { latitude: Some(-25.7449), longitude: Some(28.1878), ..Default::default() }));
        let v = |n| w.value(n, &frame());
        assert_eq!([v("unit"), v("windunit"), v("place"), v("updated"), v("summary"), v("humidity"), v("chance"), v("uv")], ["°F", "mph", "-25.74, 28.19", "17:15", "sunny", "18", "7", "3"]);
        let q = w.cfg.forecast_query(w.place.as_ref().unwrap());
        assert!(q.contains(&("temperature_unit", "fahrenheit".into())) && q.contains(&("latitude", "-25.7449".into())), "{q:?}");
        assert!(w.tooltip.is_none());
    }

    #[test]
    fn cache_is_used_only_with_the_same_settings() {
        let w = weather(serde_json::json!({}));
        let cached = serde_json::to_string(&Cached { key: w.cfg.cache_key(&w.location), place: w.place.clone().unwrap(), forecast: PRETORIA.into() }).unwrap();
        let mut same = Weather::new(cfg(serde_json::json!({})), &frame()).unwrap();
        same.load_cache(&cached);
        assert!(same.forecast.is_some());
        let mut other = Weather::new(cfg(serde_json::json!({"temperature_unit": "fahrenheit"})), &frame()).unwrap();
        other.load_cache(&cached);
        assert!(other.forecast.is_none());
    }


    #[test]
    fn config_errors_name_the_key() {
        let err = |json| Weather::new(cfg(json), &frame()).err().unwrap().to_string();
        let e = Weather::new(cfg(serde_json::json!({})), &at(Location { profile: "home".into(), latitude: Some(91.0), longitude: Some(2.0), ..Default::default() })).err().unwrap().to_string();
        assert!(e.starts_with(r#"location profile "home": latitude:"#), "{e}");
        assert!(serde_json::from_value::<Config>(serde_json::json!({"location": "Pretoria"})).is_err(), "the place is in the location profile now");
        assert!(err(serde_json::json!({"temperature_unit": "kelvin"})).starts_with("temperature_unit:"));
        assert!(err(serde_json::json!({"wind_speed_unit": "knots"})).starts_with("wind_speed_unit:"));
        assert!(err(serde_json::json!({"refresh_minutes": 0})).starts_with("refresh_minutes:"));
        assert!(err(serde_json::json!({"icon_style": "line"})).starts_with("icon_style:"));
        assert!(err(serde_json::json!({"template": "/nonexistent.svg"})).starts_with("template: /nonexistent.svg"));
    }

    #[test]
    fn default_config_is_valid() {
        let mut table: toml::Table = DEFAULT_CONFIG.parse().unwrap();
        table.remove("plugin");
        table.remove("position");
        let c: Config = table.try_into().unwrap();
        assert!(c.check().is_ok() && c.refresh_minutes == 15 && c.temperature_unit == "celsius");
    }
}
