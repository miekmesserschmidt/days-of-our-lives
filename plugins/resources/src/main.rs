//! dool-plugin-resources: a graph of the last few minutes of CPU use (the average over
//! all cores), memory use, network traffic and the battery level, one coloured line
//! each. When the battery runs low while discharging, the slot flashes.

mod sample;

use anyhow::{bail, Result};
use dool_plugin_sdk::svg::{check_color, esc, num, Svg};
use dool_plugin_sdk::{tick, Frame, Mouse, Out, Plugin, Tx};
use sample::{Net, Sample, Sampler};
use serde::Deserialize;
use std::collections::VecDeque;
use std::fmt::Write;
use std::time::Duration;

/// How often the slot flashes on and off while the battery is low.
const BLINK: Duration = Duration::from_millis(500);
/// Upper bound on the points per line, to keep the SVG small.
const MAX_POINTS: f64 = 5000.0;
/// The smallest automatic network scale (bytes/s), so near-idle traffic stays low.
const MIN_NET_SCALE: f64 = 10_000.0;

const DEFAULT_CONFIG: &str = r##"plugin = "resources"
# The graph shows the last `minutes`, with a point every `sample_seconds`.
minutes = 5
sample_seconds = 2
# Which lines to draw, and their colours. CPU is the average over all cores; memory
# counts caches as free (MemAvailable); battery is the average of the system batteries.
show_cpu = true
cpu_color = "#89b4fa"
show_ram = true
ram_color = "#a6e3a1"
# Network: received + sent bytes per second, on the interfaces in `network_interfaces`
# ([] = those with a device behind them: no lo, bridges, VPNs or container links).
# The top of the graph is `network_scale_kb` kB/s; 0 = automatic: the busiest moment
# shown, rounded up to 1, 2 or 5 × 10ⁿ (at least 10 kB/s).
show_network = true
network_color = "#cba6f7"
network_interfaces = []
network_scale_kb = 0
show_battery = true
battery_color = "#f9e2af"
line_width = 1.5
# Flash the slot (in `panic_color`, with the battery percentage) while the battery is
# below `battery_low_threshold` % and discharging. Works with show_battery = false too.
panic_on_battery_low = true
battery_low_threshold = 15
panic_color = "#f38ba8"
# Hover tooltip with the current values.
tooltip = true

[position]
bar = "main"
section = "end"
"##;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Config {
    minutes: f64,
    sample_seconds: f64,
    show_cpu: bool,
    cpu_color: String,
    show_ram: bool,
    ram_color: String,
    show_network: bool,
    network_color: String,
    network_interfaces: Vec<String>,
    network_scale_kb: f64,
    show_battery: bool,
    battery_color: String,
    line_width: f64,
    panic_on_battery_low: bool,
    battery_low_threshold: f64,
    panic_color: String,
    tooltip: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            minutes: 5.0,
            sample_seconds: 2.0,
            show_cpu: true,
            cpu_color: "#89b4fa".into(),
            show_ram: true,
            ram_color: "#a6e3a1".into(),
            show_network: true,
            network_color: "#cba6f7".into(),
            network_interfaces: Vec::new(),
            network_scale_kb: 0.0,
            show_battery: true,
            battery_color: "#f9e2af".into(),
            line_width: 1.5,
            panic_on_battery_low: true,
            battery_low_threshold: 15.0,
            panic_color: "#f38ba8".into(),
            tooltip: true,
        }
    }
}

impl Config {
    fn check(&self) -> Result<()> {
        if self.minutes.is_nan() || self.minutes <= 0.0 {
            bail!("minutes: must be more than 0, got {}", self.minutes);
        }
        if self.sample_seconds.is_nan() || self.sample_seconds < 0.5 {
            bail!("sample_seconds: must be at least 0.5, got {}", self.sample_seconds);
        }
        if self.minutes * 60.0 / self.sample_seconds > MAX_POINTS {
            bail!("minutes / sample_seconds: at most {MAX_POINTS} points per line; use fewer minutes or more seconds");
        }
        if self.line_width.is_nan() || self.line_width <= 0.0 {
            bail!("line_width: must be more than 0, got {}", self.line_width);
        }
        if self.network_scale_kb.is_nan() || self.network_scale_kb < 0.0 {
            bail!("network_scale_kb: must be 0 (automatic) or more, got {}", self.network_scale_kb);
        }
        if !(0.0..=100.0).contains(&self.battery_low_threshold) {
            bail!("battery_low_threshold: must be a percentage (0–100), got {}", self.battery_low_threshold);
        }
        for (key, c) in [("cpu_color", &self.cpu_color), ("ram_color", &self.ram_color), ("network_color", &self.network_color), ("battery_color", &self.battery_color), ("panic_color", &self.panic_color)] {
            check_color(c).map_err(|e| anyhow::anyhow!("{key}: {e}"))?;
        }
        Ok(())
    }

    /// Points per line: one per sample over `minutes`, both ends included.
    fn points(&self) -> usize {
        (self.minutes * 60.0 / self.sample_seconds).round().max(1.0) as usize + 1
    }
}

/// The smallest of 1, 2 or 5 × 10ⁿ that is at least `v` (> 0).
fn nice_ceil(v: f64) -> f64 {
    let base = 10f64.powf(v.log10().floor());
    [1.0, 2.0, 5.0, 10.0].into_iter().map(|m| m * base).find(|&n| n >= v * (1.0 - 1e-9)).unwrap_or(10.0 * base)
}

/// Bytes per second, short: "850 B/s", "1.2 MB/s", "35 kB/s".
fn rate(b: f64) -> String {
    let units = ["B/s", "kB/s", "MB/s", "GB/s"];
    let (mut v, mut i) = (b.max(0.0), 0);
    while v >= 999.5 && i < units.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    let n = if v < 9.95 && i > 0 { format!("{v:.1}").trim_end_matches(".0").to_owned() } else { format!("{v:.0}") };
    format!("{n} {}", units[i])
}

enum Msg {
    Sample(Sample),
    Blink,
}

struct Resources {
    cfg: Config,
    /// Oldest first; at most `cfg.points()` samples.
    history: VecDeque<Sample>,
    blink_on: bool,
}

impl Resources {
    fn new(cfg: Config) -> Result<Self> {
        cfg.check()?;
        Ok(Resources { history: VecDeque::with_capacity(cfg.points()), cfg, blink_on: true })
    }

    fn push(&mut self, s: Sample) {
        if self.history.len() == self.cfg.points() {
            self.history.pop_front();
        }
        self.history.push_back(s);
    }

    fn latest(&self) -> Sample {
        self.history.back().copied().unwrap_or_default()
    }

    /// The battery is low and discharging, and the user wants to know.
    fn panicking(&self) -> bool {
        self.cfg.panic_on_battery_low
            && self.latest().battery.is_some_and(|b| b.discharging && b.level * 100.0 < self.cfg.battery_low_threshold)
    }

    /// Bytes per second at the top of the graph.
    fn net_scale(&self) -> f64 {
        if self.cfg.network_scale_kb > 0.0 {
            return self.cfg.network_scale_kb * 1000.0;
        }
        let peak = self.history.iter().filter_map(|s| s.net).map(|n| n.total()).fold(0.0, f64::max);
        nice_ceil(peak.max(MIN_NET_SCALE))
    }

    /// The lines to draw: (colour, each sample's value as a fraction of the graph height).
    fn series(&self) -> Vec<(&str, Vec<Option<f64>>)> {
        let c = &self.cfg;
        let line = |f: &dyn Fn(&Sample) -> Option<f64>| self.history.iter().map(f).collect::<Vec<_>>();
        let mut out = Vec::new();
        if c.show_cpu {
            out.push((c.cpu_color.as_str(), line(&|s| s.cpu)));
        }
        if c.show_ram {
            out.push((&c.ram_color, line(&|s| s.ram)));
        }
        if c.show_network {
            let scale = self.net_scale();
            out.push((&c.network_color, line(&|s| s.net.map(|n| (n.total() / scale).min(1.0)))));
        }
        if c.show_battery {
            out.push((&c.battery_color, line(&|s| s.battery.map(|b| b.level))));
        }
        out
    }

    fn tooltip(&self) -> String {
        let s = self.latest();
        let pct = |v: Option<f64>| v.map_or("–".to_owned(), |v| format!("{:.0}%", v * 100.0));
        let mut lines = Vec::new();
        if self.cfg.show_cpu {
            lines.push(format!("cpu {}", pct(s.cpu)));
        }
        if self.cfg.show_ram {
            lines.push(format!("memory {}", pct(s.ram)));
        }
        if self.cfg.show_network {
            let now = s.net.map_or("–".to_owned(), |Net { rx, tx }| format!("↓ {} ↑ {}", rate(rx), rate(tx)));
            lines.push(format!("network {now} (top: {})", rate(self.net_scale())));
        }
        if self.cfg.show_battery || self.panicking() {
            let state = match s.battery {
                None => " (none found)",
                Some(b) if b.discharging => ", discharging",
                Some(_) => "",
            };
            lines.push(format!("battery {}{state}", pct(s.battery.map(|b| b.level))));
        }
        lines.push(format!("last {} min", num(self.cfg.minutes)));
        lines.join("\n")
    }
}

impl Plugin for Resources {
    type Config = Config;
    type Msg = Msg;

    fn start(cfg: Config, _: &Frame, tx: Tx<Msg>) -> Result<Self> {
        let r = Resources::new(cfg)?;
        let mut sampler = Sampler::system(r.cfg.network_interfaces.clone());
        if (r.cfg.show_battery || r.cfg.panic_on_battery_low) && sample::read_battery(&sampler.power_dir()).is_none() {
            log::info!("no battery found in {}", sampler.power_dir().display());
        }
        if r.cfg.show_network {
            log::info!("network: counting {:?}", sampler.net_interfaces());
        }
        let period = Duration::from_secs_f64(r.cfg.sample_seconds);
        let sample_tx = tx.clone();
        std::thread::spawn(move || loop {
            if !sample_tx.send(Msg::Sample(sampler.sample())) {
                return;
            }
            std::thread::sleep(period);
        });
        if r.cfg.panic_on_battery_low {
            tick::every(BLINK, tx, || Msg::Blink);
        }
        Ok(r)
    }

    fn update(&mut self, msg: Msg, _: &Frame) -> bool {
        match msg {
            Msg::Sample(s) => {
                self.push(s);
                true
            }
            Msg::Blink => {
                self.blink_on = !self.blink_on;
                self.panicking()
            }
        }
    }

    fn mouse(&mut self, ev: &Mouse, _: &Frame, out: &mut Out) -> bool {
        if self.cfg.tooltip && matches!(ev, Mouse::Enter(_) | Mouse::Move(_)) {
            out.tooltip(self.tooltip(), None);
        }
        false
    }

    fn render(&self, frame: &Frame) -> String {
        let (w, h) = (frame.width, frame.height);
        let mut svg = Svg::new(w, h);
        let panic = self.panicking();
        if panic && self.blink_on {
            svg.rect(0.0, 0.0, w, h, &format!(r#"fill="{}""#, esc(&self.cfg.panic_color)));
        }

        // Time runs left → right with the newest sample at the right edge; 0–100 % bottom → top.
        let lw = self.cfg.line_width;
        let points = self.cfg.points();
        let offset = points - self.history.len();
        let x = |i: usize| (offset + i) as f64 * w / (points - 1) as f64;
        let y = |v: f64| lw / 2.0 + (1.0 - v) * (h - lw).max(0.0);
        for (color, values) in self.series() {
            // A missing value breaks the line.
            let mut segments: Vec<String> = vec![String::new()];
            for (i, v) in values.into_iter().enumerate() {
                match v {
                    Some(v) => {
                        let seg = segments.last_mut().unwrap();
                        let _ = write!(seg, "{}{},{}", if seg.is_empty() { "" } else { " " }, num(x(i)), num(y(v)));
                    }
                    None if !segments.last().unwrap().is_empty() => segments.push(String::new()),
                    None => {}
                }
            }
            for seg in segments.iter().filter(|s| s.contains(' ')) {
                svg.raw(&format!(
                    r#"<polyline points="{seg}" fill="none" stroke="{}" stroke-width="{}" stroke-linejoin="round" stroke-linecap="round"/>"#,
                    esc(color),
                    num(lw)
                ));
            }
        }

        if let (true, Some(b)) = (panic, self.latest().battery) {
            let size = (h * 0.6).min(w / 3.0);
            let color = if frame.style.color.is_empty() { "#cdd6f4" } else { &frame.style.color };
            let font = if frame.style.font_family.is_empty() { "sans-serif" } else { &frame.style.font_family };
            let attrs = format!(r#"font-family="{}" font-size="{}" font-weight="700" fill="{}" text-anchor="middle""#, esc(font), num(size), esc(color));
            svg.text(w / 2.0, h / 2.0 + size * 0.35, &format!("{:.0}%", b.level * 100.0), &attrs);
        }
        svg.finish()
    }
}

fn main() {
    dool_plugin_sdk::run::<Resources>(
        dool_plugin_sdk::Describe {
            name: "resources",
            description: "a graph of CPU, memory, network and battery over the last minutes",
            version: env!("CARGO_PKG_VERSION"),
        },
        DEFAULT_CONFIG,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use dool_plugin_sdk::Style;
    use sample::Battery;

    fn frame() -> Frame {
        Frame {
            instance: "resources".into(),
            bar: "main".into(),
            output: "".into(),
            edge: "top".into(),
            orientation: "horizontal".into(),
            width: 100.0,
            height: 21.0,
            scale: 1.0,
            style: Style { color: "#ffffff".into(), font_family: "Inter".into(), font_size: 10.0, font_weight: 400 },
            config_dir: "/tmp".into(),
            location: Default::default(),
        }
    }

    fn cfg(json: serde_json::Value) -> Config {
        serde_json::from_value(json).unwrap()
    }

    fn bat(level: f64, discharging: bool) -> Option<Battery> {
        Some(Battery { level, discharging })
    }

    #[test]
    fn the_default_config_is_the_documented_one() {
        let mut t: toml::Table = toml::from_str(DEFAULT_CONFIG).unwrap();
        t.remove("plugin");
        t.remove("position");
        let documented: Config = t.try_into().unwrap();
        assert_eq!(format!("{documented:?}"), format!("{:?}", Config::default()));
        assert_eq!(Config::default().points(), 151);
    }

    #[test]
    fn lines_scroll_in_from_the_right_and_break_on_missing_values() {
        // 4 points over 3 samples' time: x = 0, 33.33, 66.67, 100.
        let mut r = Resources::new(cfg(serde_json::json!({"minutes": 0.1, "sample_seconds": 2, "line_width": 1, "show_ram": false}))).unwrap();
        r.push(Sample { cpu: None, ram: Some(0.5), net: None, battery: None });
        r.push(Sample { cpu: Some(0.0), ram: Some(0.5), net: None, battery: bat(1.0, false) });
        r.push(Sample { cpu: Some(1.0), ram: Some(0.5), net: None, battery: None });
        let svg = r.render(&frame());
        // Oldest of 3 samples sits at the second point; y: 0 % → 20.5, 100 % → 0.5.
        assert!(svg.contains(r##"points="66.67,20.5 100,0.5" fill="none" stroke="#89b4fa""##), "{svg}");
        // The battery has a single point between gaps: nothing to draw; no ram line.
        assert!(!svg.contains("#f9e2af") && !svg.contains("#a6e3a1"), "{svg}");

        for _ in 0..3 {
            r.push(Sample { cpu: Some(0.5), ram: None, net: None, battery: bat(0.5, false) });
        }
        assert_eq!(r.history.len(), 4);
        let svg = r.render(&frame());
        assert!(svg.contains(r##"points="0,0.5 33.33,10.5 66.67,10.5 100,10.5" fill="none" stroke="#89b4fa""##), "{svg}");
        assert!(svg.contains(r##"points="33.33,10.5 66.67,10.5 100,10.5" fill="none" stroke="#f9e2af""##), "{svg}");
    }

    #[test]
    fn network_scales_to_the_busiest_moment_shown() {
        assert_eq!([0.9, 1.0, 1.5, 3.0, 7.0, 4200.0].map(nice_ceil), [1.0, 1.0, 2.0, 5.0, 10.0, 5000.0]);
        assert_eq!([0.0, 999.0, 1000.0, 1260.0, 35_400.0, 2_000_000.0].map(rate), ["0 B/s", "999 B/s", "1 kB/s", "1.3 kB/s", "35 kB/s", "2 MB/s"]);

        let c = |json| cfg(serde_json::json!({"minutes": 0.1, "line_width": 1, "show_cpu": false, "show_ram": false, "show_battery": false, "network_scale_kb": json}));
        let net = |b: f64| Sample { net: Some(Net { rx: b, tx: 0.0 }), ..Default::default() };
        let mut r = Resources::new(c(0)).unwrap();
        // Near idle: the 10 kB/s floor.
        r.push(net(500.0));
        r.push(net(2500.0));
        assert_eq!(r.net_scale(), 10_000.0);
        // A 30 kB/s burst: the top is 50 kB/s; it falls back once the burst scrolls out.
        r.push(net(30_000.0));
        assert_eq!(r.net_scale(), 50_000.0);
        let svg = r.render(&frame());
        assert!(svg.contains(r##"points="33.33,20.3 66.67,19.5 100,8.5" fill="none" stroke="#cba6f7""##), "{svg}");
        for _ in 0..4 {
            r.push(net(1000.0));
        }
        assert_eq!(r.net_scale(), 10_000.0);

        // A fixed scale; faster traffic is drawn at the top.
        let mut r = Resources::new(c(20)).unwrap();
        r.push(net(10_000.0));
        r.push(net(90_000.0));
        assert_eq!(r.net_scale(), 20_000.0);
        assert!(r.render(&frame()).contains(r##"points="66.67,10.5 100,0.5""##));
    }

    #[test]
    fn flashes_while_the_battery_is_low_and_discharging() {
        let mut r = Resources::new(Config::default()).unwrap();
        r.push(Sample { cpu: Some(0.1), ram: Some(0.2), net: None, battery: bat(0.14, true) });
        assert!(r.panicking());
        let on = r.render(&frame());
        assert!(on.contains(r##"fill="#f38ba8""##) && on.contains(">14%</text>"), "{on}");
        assert!(r.update(Msg::Blink, &frame()));
        let off = r.render(&frame());
        assert!(!off.contains(r##"fill="#f38ba8""##) && off.contains(">14%</text>"), "{off}");
        assert!(r.tooltip().contains("battery 14%, discharging"));

        // At the threshold, charging, or switched off: no panic, and blinking redraws nothing.
        for (level, discharging, panic) in [(0.15, true, true), (0.05, false, true), (0.05, true, false)] {
            let mut r = Resources::new(cfg(serde_json::json!({"panic_on_battery_low": panic}))).unwrap();
            r.push(Sample { battery: bat(level, discharging), ..Default::default() });
            assert!(!r.panicking() && !r.update(Msg::Blink, &frame()));
            assert!(!r.render(&frame()).contains("#f38ba8"));
        }
    }

    #[test]
    fn tooltip_lists_the_shown_resources() {
        let mut r = Resources::new(cfg(serde_json::json!({"show_battery": false}))).unwrap();
        r.push(Sample { cpu: Some(0.234), ram: Some(0.5), net: Some(Net { rx: 1_234_000.0, tx: 30_000.0 }), battery: bat(0.8, false) });
        assert_eq!(r.tooltip(), "cpu 23%\nmemory 50%\nnetwork ↓ 1.2 MB/s ↑ 30 kB/s (top: 2 MB/s)\nlast 5 min");
        let mut out = Out::default();
        r.mouse(&Mouse::Enter(Default::default()), &frame(), &mut out);
        assert!(format!("{out:?}").contains("cpu 23%"), "{out:?}");
    }

    #[test]
    fn config_errors_name_the_key() {
        let err = |json| Resources::new(cfg(json)).err().unwrap().to_string();
        assert!(err(serde_json::json!({"minutes": 0})).starts_with("minutes:"));
        assert!(err(serde_json::json!({"sample_seconds": 0.1})).starts_with("sample_seconds:"));
        assert!(err(serde_json::json!({"minutes": 600, "sample_seconds": 1})).starts_with("minutes / sample_seconds:"));
        assert!(err(serde_json::json!({"line_width": 0})).starts_with("line_width:"));
        assert!(err(serde_json::json!({"network_scale_kb": -1})).starts_with("network_scale_kb:"));
        assert!(err(serde_json::json!({"battery_low_threshold": 120})).starts_with("battery_low_threshold:"));
        assert!(err(serde_json::json!({"ram_color": "#12"})).starts_with("ram_color:"));
        assert!(serde_json::from_value::<Config>(serde_json::json!({"cpu": true})).is_err());
    }
}
