//! `{tag}` templates: text (an SVG, a tooltip) with tags like `{daynum}` or
//! `{month:upper}` that are filled in from the current time. Only known tags are
//! replaced; anything else in braces — CSS in a `<style>` element, say — is left alone.
//!
//! A tag may carry a format after a colon: `upper` / `lower` for words, a width for
//! numbers (`{daynum:02}` = zero-padded to 2 digits, `{daynum:2}` = padded with spaces).

use chrono::{DateTime, Datelike, FixedOffset, Timelike};
use dool_plugin_sdk::svg::esc;

/// How often a tag's value can change, so the plugin redraws no more often than needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Resolution {
    Minute,
    Second,
    Millisecond,
}

enum Kind {
    /// A number, zero-padded to this width by default.
    Num(usize),
    Word,
}

pub struct TagDef {
    pub name: &'static str,
    kind: Kind,
    changes: Resolution,
    /// Documents the tag; a test checks it against the real value.
    #[cfg_attr(not(test), allow(dead_code))]
    example: &'static str,
}

const fn tag(name: &'static str, kind: Kind, changes: Resolution, example: &'static str) -> TagDef {
    TagDef { name, kind, changes, example }
}

use Kind::{Num, Word};
use Resolution::{Millisecond, Minute, Second};

/// Every tag, with an example value for Sunday 29 November 2026, 14:05:09.042 (+02:00).
pub const TAGS: &[TagDef] = &[
    tag("year", Num(0), Minute, "2026"),
    tag("shortyear", Num(2), Minute, "26"),
    tag("month", Word, Minute, "November"),
    tag("shortmonth", Word, Minute, "Nov"),
    tag("monthnum", Num(0), Minute, "11"),
    tag("daynum", Num(0), Minute, "29"),
    tag("ordinal", Word, Minute, "th (as in 29th)"),
    tag("day", Word, Minute, "Sunday"),
    tag("shortday", Word, Minute, "Sun"),
    tag("weekday", Num(0), Minute, "7 (ISO: Monday = 1)"),
    tag("yearday", Num(0), Minute, "333"),
    tag("week", Num(0), Minute, "48 (ISO week)"),
    tag("date", Word, Minute, "2026-11-29"),
    tag("time", Word, Minute, "14:05"),
    tag("hour", Num(2), Minute, "14"),
    tag("hour12", Num(0), Minute, "2"),
    tag("ampm", Word, Minute, "PM"),
    tag("minute", Num(2), Minute, "05"),
    tag("second", Num(2), Second, "09"),
    tag("millisecond", Num(3), Millisecond, "042"),
    tag("utcoffset", Word, Minute, "+02:00"),
    tag("color", Word, Minute, "the bar's CSS text colour"),
    tag("font", Word, Minute, "the bar's CSS font family"),
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Spec {
    Default,
    Upper,
    Lower,
    Pad { width: usize, zero: bool },
}

fn parse_spec(spec: &str, kind: &Kind) -> Option<Spec> {
    match (spec, kind) {
        ("", _) => Some(Spec::Default),
        ("upper", Word) => Some(Spec::Upper),
        ("lower", Word) => Some(Spec::Lower),
        (s, Num(_)) if !s.is_empty() && s.len() <= 2 && s.bytes().all(|b| b.is_ascii_digit()) => {
            Some(Spec::Pad { width: s.parse().ok()?, zero: s.starts_with('0') })
        }
        _ => None,
    }
}

enum Piece {
    Text(String),
    Tag(&'static TagDef, Spec),
}

/// What tags are filled in from.
pub struct Ctx<'a> {
    pub now: DateTime<FixedOffset>,
    pub color: &'a str,
    pub font: &'a str,
}

pub struct Template {
    pieces: Vec<Piece>,
    /// `{word}`s that look like tags but aren't (typos), for a warning.
    pub unknown: Vec<String>,
}

fn is_word(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl Template {
    pub fn parse(src: &str) -> Template {
        let (mut pieces, mut text, mut unknown) = (Vec::new(), String::new(), Vec::new());
        let mut rest = src;
        while let Some(open) = rest.find('{') {
            text.push_str(&rest[..open]);
            let after = &rest[open + 1..];
            let inner = after.find('}').map(|close| &after[..close]).filter(|i| i.len() <= 32 && !i.contains('{'));
            let found = inner.and_then(|inner| {
                let (name, spec) = inner.split_once(':').unwrap_or((inner, ""));
                let def = TAGS.iter().find(|t| t.name == name)?;
                Some((def, parse_spec(spec, &def.kind)?, inner.len()))
            });
            match found {
                Some((def, spec, len)) => {
                    if !text.is_empty() {
                        pieces.push(Piece::Text(std::mem::take(&mut text)));
                    }
                    pieces.push(Piece::Tag(def, spec));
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

    /// How often the output can change; `None` without any time tags.
    pub fn resolution(&self) -> Option<Resolution> {
        self.pieces.iter().filter_map(|p| if let Piece::Tag(t, _) = p { Some(t.changes) } else { None }).max()
    }

    /// Fill in the tags; `xml` escapes the values for use in an SVG.
    pub fn render(&self, ctx: &Ctx, xml: bool) -> String {
        let mut out = String::new();
        for p in &self.pieces {
            match p {
                Piece::Text(t) => out.push_str(t),
                Piece::Tag(def, spec) => {
                    let v = value(def, spec, ctx);
                    out.push_str(&if xml { esc(&v) } else { v });
                }
            }
        }
        out
    }
}

pub fn ordinal(n: u32) -> &'static str {
    match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    }
}

fn value(def: &TagDef, spec: &Spec, ctx: &Ctx) -> String {
    let now = ctx.now;
    let (pm, hour12) = now.hour12();
    let num: Option<i64> = match def.name {
        "year" => Some(now.year() as i64),
        "shortyear" => Some(now.year().rem_euclid(100) as i64),
        "monthnum" => Some(now.month() as i64),
        "daynum" => Some(now.day() as i64),
        "weekday" => Some(now.weekday().number_from_monday() as i64),
        "yearday" => Some(now.ordinal() as i64),
        "week" => Some(now.iso_week().week() as i64),
        "hour" => Some(now.hour() as i64),
        "hour12" => Some(hour12 as i64),
        "minute" => Some(now.minute() as i64),
        "second" => Some(now.second() as i64),
        // A leap second shows as 999.
        "millisecond" => Some((now.nanosecond() / 1_000_000).min(999) as i64),
        _ => None,
    };
    if let (Some(n), Num(default)) = (num, &def.kind) {
        return match *spec {
            Spec::Pad { width, zero: true } => format!("{n:0width$}"),
            Spec::Pad { width, zero: false } => format!("{n:width$}"),
            _ => format!("{n:0default$}"),
        };
    }
    let word = match def.name {
        "month" => now.format("%B").to_string(),
        "shortmonth" => now.format("%b").to_string(),
        "ordinal" => ordinal(now.day()).to_owned(),
        "day" => now.format("%A").to_string(),
        "shortday" => now.format("%a").to_string(),
        "date" => now.format("%Y-%m-%d").to_string(),
        "time" => now.format("%H:%M").to_string(),
        "ampm" => (if pm { "PM" } else { "AM" }).to_owned(),
        "utcoffset" => now.format("%:z").to_string(),
        "color" => ctx.color.to_owned(),
        "font" => ctx.font.to_owned(),
        _ => String::new(),
    };
    match spec {
        Spec::Upper => word.to_uppercase(),
        Spec::Lower => word.to_lowercase(),
        _ => word,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Ctx<'static> {
        let now = DateTime::parse_from_rfc3339("2026-11-29T14:05:09.042+02:00").unwrap();
        Ctx { now, color: "#cdd6f4", font: "Inter & Co" }
    }

    #[test]
    fn every_tag_matches_its_example() {
        for t in TAGS.iter().filter(|t| !["color", "font"].contains(&t.name)) {
            let got = Template::parse(&format!("{{{}}}", t.name)).render(&ctx(), false);
            assert!(t.example.starts_with(&got), "{}: {got:?} vs {:?}", t.name, t.example);
        }
    }

    #[test]
    fn formats_pad_numbers_and_change_case() {
        let t = Template::parse("{shortday} {daynum}{ordinal} {month:upper}, {hour12}:{minute} {ampm:lower} [{monthnum:03}|{daynum:4}|{hour:1}]");
        assert_eq!(t.render(&ctx(), false), "Sun 29th NOVEMBER, 2:05 pm [011|  29|14]");
    }

    #[test]
    fn leaves_css_unknown_and_malformed_braces_alone() {
        let src = "<style>.a{fill:#fff} .b{color:red}</style>{month:02} {nope} {daynum {} }{";
        let t = Template::parse(src);
        assert_eq!(t.render(&ctx(), true), src);
        assert_eq!(t.unknown, vec!["nope"]);
        assert_eq!(t.resolution(), None);
    }

    #[test]
    fn values_are_escaped_for_svg_only() {
        let t = Template::parse(r#"<text font-family="{font}">{day}</text>"#);
        assert_eq!(t.render(&ctx(), true), r#"<text font-family="Inter &amp; Co">Sunday</text>"#);
        assert_eq!(Template::parse("{font}").render(&ctx(), false), "Inter & Co");
    }

    #[test]
    fn resolution_follows_the_finest_tag() {
        assert_eq!(Template::parse("{daynum} {time}").resolution(), Some(Minute));
        assert_eq!(Template::parse("{daynum} {second}").resolution(), Some(Second));
        assert_eq!(Template::parse("{millisecond} {second}").resolution(), Some(Millisecond));
    }

    #[test]
    fn ordinals() {
        let got: Vec<_> = [1, 2, 3, 4, 11, 12, 13, 21, 22, 23, 31].map(ordinal).into();
        assert_eq!(got, ["st", "nd", "rd", "th", "th", "th", "th", "st", "nd", "rd", "st"]);
    }
}
