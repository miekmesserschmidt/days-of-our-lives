//! `{tag}` templates, as in day-display: text (an SVG, a tooltip) with tags like `{temp}`
//! or `{summary:upper}` that are filled in from the forecast. Only known tags are
//! replaced; anything else in braces — CSS in a `<style>` element, say — is left alone.
//! Words take the formats `upper` and `lower`. `{icon}` is SVG markup, inserted as is.

use dool_plugin_sdk::svg::esc;

/// Every tag, with an example value.
pub const TAGS: &[(&str, &str)] = &[
    ("icon", "the weather icon: an <svg> that fills the element it is in"),
    ("temp", "28 (current temperature)"),
    ("min", "17 (today's lowest)"),
    ("max", "31 (today's highest)"),
    ("feels", "26 (apparent temperature)"),
    ("unit", "°C"),
    ("summary", "partly cloudy"),
    ("report", "high uv, cloudy with 60% chance of thundershowers late afternoon"),
    ("chance", "60 (highest chance of precipitation in the next 12 h, %)"),
    ("uv", "9 (highest UV index in the next 12 h)"),
    ("humidity", "18 (%)"),
    ("wind", "15"),
    ("windunit", "km/h"),
    ("place", "Pretoria"),
    ("updated", "17:15 (time of the forecast, local to the place)"),
    ("color", "the bar's CSS text colour"),
    ("font", "the bar's CSS font family"),
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Case {
    AsIs,
    Upper,
    Lower,
}

enum Piece {
    Text(String),
    Tag(&'static str, Case),
}

pub struct Template {
    pieces: Vec<Piece>,
    /// `{word}`s that look like tags but aren't (typos), for a warning.
    pub unknown: Vec<String>,
}

fn is_word(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn tag(inner: &str) -> Option<(&'static str, Case)> {
    let (name, spec) = inner.split_once(':').unwrap_or((inner, ""));
    let (name, _) = TAGS.iter().find(|(n, _)| *n == name)?;
    match (spec, *name) {
        ("", _) => Some((name, Case::AsIs)),
        (_, "icon") => None,
        ("upper", _) => Some((name, Case::Upper)),
        ("lower", _) => Some((name, Case::Lower)),
        _ => None,
    }
}

impl Template {
    pub fn parse(src: &str) -> Template {
        let (mut pieces, mut text, mut unknown) = (Vec::new(), String::new(), Vec::new());
        let mut rest = src;
        while let Some(open) = rest.find('{') {
            text.push_str(&rest[..open]);
            let after = &rest[open + 1..];
            let inner = after.find('}').map(|close| &after[..close]).filter(|i| i.len() <= 32 && !i.contains('{'));
            match inner.and_then(|i| Some((tag(i)?, i.len()))) {
                Some(((name, case), len)) => {
                    if !text.is_empty() {
                        pieces.push(Piece::Text(std::mem::take(&mut text)));
                    }
                    pieces.push(Piece::Tag(name, case));
                    rest = &after[len + 1..];
                }
                None => {
                    if let Some(i) = inner.filter(|i| is_word(i)) {
                        unknown.push(i.to_owned());
                    }
                    text.push('{');
                    rest = after;
                }
            }
        }
        text.push_str(rest);
        if !text.is_empty() {
            pieces.push(Piece::Text(text));
        }
        Template { pieces, unknown }
    }

    /// Fill in the tags with `value(name)`; `xml` escapes the values (all but `{icon}`)
    /// for use in an SVG.
    pub fn render(&self, value: impl Fn(&str) -> String, xml: bool) -> String {
        let mut out = String::new();
        for p in &self.pieces {
            match p {
                Piece::Text(t) => out.push_str(t),
                Piece::Tag(name, case) => {
                    let v = value(name);
                    let v = match case {
                        Case::Upper => v.to_uppercase(),
                        Case::Lower => v.to_lowercase(),
                        Case::AsIs => v,
                    };
                    out.push_str(&if xml && *name != "icon" { esc(&v) } else { v });
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(name: &str) -> String {
        match name {
            "icon" => "<svg/>".into(),
            "summary" => "Partly <cloudy>".into(),
            other => format!("[{other}]"),
        }
    }

    #[test]
    fn fills_known_tags_and_leaves_the_rest() {
        let t = Template::parse("<style>.a{fill:#fff}</style>{icon}{temp}{unit} {min}–{max} {summary:upper} {summary:lower} {temp:02} {nope} {");
        assert_eq!(t.render(value, true), "<style>.a{fill:#fff}</style><svg/>[temp][unit] [min]–[max] PARTLY &lt;CLOUDY&gt; partly &lt;cloudy&gt; {temp:02} {nope} {");
        assert_eq!(t.unknown, vec!["nope"]);
        assert_eq!(Template::parse("{summary}").render(value, false), "Partly <cloudy>");
        assert!(Template::parse("{icon:upper}").render(value, true).starts_with("{icon"));
    }
}
