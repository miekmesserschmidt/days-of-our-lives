//! Weather icons: Meteocons by Bas Milius (MIT, see `icons/LICENSE`), static versions,
//! compiled into the binary. Every icon is a whole `<svg viewBox="0 0 128 128">` with
//! no size, so placed inside another `<svg x y width height>` it fills that box.

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        /// (name, "fill" style, "monochrome" style)
        const ICONS: &[(&str, &str, &str)] = &[$((
            $name,
            include_str!(concat!("../icons/fill/", $name, ".svg")),
            include_str!(concat!("../icons/monochrome/", $name, ".svg")),
        )),*];
    };
}

icons![
    "clear-day",
    "clear-night",
    "mostly-clear-day",
    "mostly-clear-night",
    "partly-cloudy-day",
    "partly-cloudy-night",
    "overcast",
    "fog-day",
    "fog-night",
    "drizzle",
    "sleet",
    "extreme-sleet",
    "partly-cloudy-day-rain",
    "partly-cloudy-night-rain",
    "rain",
    "extreme-rain",
    "partly-cloudy-day-snow",
    "partly-cloudy-night-snow",
    "snow",
    "extreme-snow",
    "thunderstorms-day-rain",
    "thunderstorms-night-rain",
    "thunderstorms-hail",
    "thunderstorms-extreme-hail",
    "not-available",
];

pub const STYLES: &[&str] = &["fill", "monochrome"];

/// The icon `name` in `style` ("fill": in colour; "monochrome": drawn in `color`).
/// "not-available" is always monochrome: the coloured one is dark grey.
pub fn svg(name: &str, style: &str, color: &str) -> String {
    let (name, fill, mono) = ICONS.iter().find(|(n, ..)| *n == name).unwrap_or(ICONS.last().unwrap());
    let svg = if style == "monochrome" || *name == "not-available" { mono.replacen("<svg ", &format!(r#"<svg color="{}" "#, dool_plugin_sdk::svg::esc(color)), 1) } else { fill.to_string() };
    svg.trim_end().to_owned()
}

#[cfg(test)]
pub fn names() -> impl Iterator<Item = &'static str> {
    ICONS.iter().map(|(n, ..)| *n)
}
