//! Where things go. Everything is computed in abstract coordinates — `t` along the time
//! axis (0..len) and `c` across it (0..breadth) — and only `Geo::rect` knows whether
//! time runs left→right (horizontal) or top→bottom (vertical). Several days share the
//! cross axis: rows on a horizontal bar, columns on a vertical one.

use crate::ics::Event;
use chrono::{NaiveDate, NaiveDateTime};
use dool_plugin_sdk::Rect;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geo {
    pub vertical: bool,
    /// Where the timeline begins along the time axis (after the date header).
    pub start: f64,
    pub len: f64,
    /// Where this day's band begins across the time axis.
    pub cross: f64,
    pub breadth: f64,
}

impl Geo {
    pub fn new(vertical: bool, width: f64, height: f64) -> Geo {
        let (len, breadth) = if vertical { (height, width) } else { (width, height) };
        Geo { vertical, start: 0.0, len, cross: 0.0, breadth }
    }

    /// Position along the time axis of a time of day given in minutes (0..1440).
    pub fn t(&self, minutes: f64) -> f64 {
        self.start + minutes.clamp(0.0, 1440.0) / 1440.0 * self.len
    }

    /// Like `t`, but not clamped to the day (graphs run on past midnight, clipped).
    pub fn t_unclamped(&self, minutes: f64) -> f64 {
        self.start + minutes / 1440.0 * self.len
    }

    /// The point at `t` along the time axis and `c` across it (relative to the day's band).
    pub fn point(&self, t: f64, c: f64) -> (f64, f64) {
        let r = self.rect(t, t, c, c);
        (r.x, r.y)
    }

    /// `c0`, `c1` are relative to the day's band.
    pub fn rect(&self, t0: f64, t1: f64, c0: f64, c1: f64) -> Rect {
        let (c0, c1) = (self.cross + c0, self.cross + c1);
        if self.vertical { Rect { x: c0, y: t0, w: c1 - c0, h: t1 - t0 } } else { Rect { x: t0, y: c0, w: t1 - t0, h: c1 - c0 } }
    }
}

/// Minutes since the start of `day`, clamped to the day.
pub fn minutes(dt: NaiveDateTime, day: NaiveDate) -> f64 {
    let start = day.and_hms_opt(0, 0, 0).unwrap();
    ((dt - start).num_seconds() as f64 / 60.0).clamp(0.0, 1440.0)
}

/// Minutes since the start of `day`, negative before it and past 1440 after it.
pub fn minutes_unclamped(dt: NaiveDateTime, day: NaiveDate) -> f64 {
    (dt - day.and_hms_opt(0, 0, 0).unwrap()).num_seconds() as f64 / 60.0
}

/// Greedy lanes for spans sorted by start: each goes into the first lane that is free.
pub fn assign_lanes(spans: &[(f64, f64)]) -> (Vec<usize>, usize) {
    let mut lane_end: Vec<f64> = Vec::new();
    let lanes = spans
        .iter()
        .map(|&(s, e)| match lane_end.iter().position(|&end| end <= s) {
            Some(i) => {
                lane_end[i] = e;
                i
            }
            None => {
                lane_end.push(e);
                lane_end.len() - 1
            }
        })
        .collect();
    (lanes, lane_end.len().max(1))
}

/// The date header at the start of the time axis: the short day name and the day of the
/// month on one line ("sun 29").
pub struct DateBox {
    pub rect: Rect,
    /// Text baseline: the start of the line on a horizontal bar, its centre on a vertical one.
    pub text: (f64, f64),
    /// The text shrinks to fit narrow day bands.
    pub font_size: f64,
}

fn date_box(geo: &Geo, font_size: f64) -> Option<DateBox> {
    let b = geo.breadth;
    let (rect, text, font_size) = if geo.vertical {
        let f = font_size.min((b - 2.0) / (6.0 * 0.62)).max(4.0); // "sun 29"
        let len = f + 8.0;
        (Rect { x: 0.0, y: 0.0, w: b, h: len }, (b / 2.0, (len + f * 0.7) / 2.0), f)
    } else {
        let f = font_size.min(b - 2.0).max(4.0);
        let len = 4.0 + 6.0 * 0.62 * f + 4.0; // "sun 29"
        (Rect { x: 0.0, y: 0.0, w: len, h: b }, (4.0, (b + f * 0.7) / 2.0), f)
    };
    // Never let the header take more than a third of the day.
    if (if geo.vertical { rect.h } else { rect.w }) > geo.len / 3.0 {
        return None;
    }
    let (dx, dy) = if geo.vertical { (geo.cross, geo.start) } else { (geo.start, geo.cross) };
    Some(DateBox { rect: Rect { x: rect.x + dx, y: rect.y + dy, ..rect }, text: (text.0 + dx, text.1 + dy), font_size })
}

/// Split the cross axis into `n` equal bands (one per day) with `gap` between them, so
/// the days' timelines line up.
pub fn split(geo: Geo, n: usize, gap: f64) -> Vec<Geo> {
    let n = n.max(1);
    let breadth = ((geo.breadth - gap * (n - 1) as f64) / n as f64).max(0.0);
    (0..n).map(|i| Geo { cross: geo.cross + i as f64 * (breadth + gap), breadth, ..geo }).collect()
}

pub struct Layout {
    pub geo: Geo,
    pub date: Option<DateBox>,
    /// Cross-axis band of the hour labels, if there is room for them.
    pub labels: Option<(f64, f64)>,
    /// Cross-axis band of the events (timed and all-day).
    pub events: (f64, f64),
    /// Rectangle per event, same order as the input.
    pub rects: Vec<Rect>,
    /// Hours between labels.
    pub hour_step: u32,
}

pub fn layout(events: &[Event], day: NaiveDate, geo: Geo, show_all_day: bool, hour_labels: bool, show_date: bool, font_size: f64) -> Layout {
    let date = if show_date { date_box(&geo, font_size) } else { None };
    let mut geo = geo;
    if let Some(d) = &date {
        let len = if geo.vertical { d.rect.h } else { d.rect.w };
        (geo.start, geo.len) = (geo.start + len, geo.len - len);
    }
    let label_size = font_size.max(6.0) + 2.0;
    let labels = (hour_labels && geo.breadth >= 3.0 * label_size).then_some((geo.breadth - label_size, geo.breadth));
    let events_band = (0.0, labels.map_or(geo.breadth, |l| l.0));
    let has_all_day = show_all_day && events.iter().any(|e| e.all_day);
    let strip = if has_all_day { (events_band.1 * 0.18).clamp(3.0, 8.0) } else { 0.0 };

    let timed: Vec<usize> = (0..events.len()).filter(|&i| !events[i].all_day).collect();
    let spans: Vec<(f64, f64)> = timed.iter().map(|&i| (minutes(events[i].start, day), minutes(events[i].end, day))).collect();
    let (lanes, n_lanes) = assign_lanes(&spans);
    let (c0, c1) = (events_band.0 + strip, events_band.1);
    let lane_w = (c1 - c0) / n_lanes as f64;

    let hidden = geo.rect(0.0, 0.0, 0.0, 0.0);
    let mut rects = vec![hidden; events.len()];
    for (k, &i) in timed.iter().enumerate() {
        let (s, e) = spans[k];
        let (t0, t1) = (geo.t(s), geo.t(e).max(geo.t(s) + 2.0)); // zero-length events stay visible
        let lane = lanes[k] as f64;
        rects[i] = geo.rect(t0, t1, c0 + lane * lane_w, c0 + (lane + 1.0) * lane_w - 0.5);
    }
    if has_all_day {
        for (i, e) in events.iter().enumerate().filter(|(_, e)| e.all_day) {
            rects[i] = geo.rect(geo.t(minutes(e.start, day)), geo.t(minutes(e.end, day)), events_band.0, events_band.0 + strip - 0.5);
        }
    }
    let per_hour = geo.len / 24.0;
    let needed = if geo.vertical { label_size * 1.2 } else { font_size * 1.6 };
    let hour_step = [1, 2, 3, 4, 6, 12].into_iter().find(|s| *s as f64 * per_hour >= needed).unwrap_or(24);
    Layout { geo, date, labels, events: events_band, rects, hour_step }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lanes_are_reused_when_free() {
        let (lanes, n) = assign_lanes(&[(0.0, 60.0), (30.0, 90.0), (60.0, 120.0), (100.0, 110.0)]);
        assert_eq!((lanes, n), (vec![0, 1, 0, 1], 2));
    }

    #[test]
    fn date_header_shifts_the_timeline_or_is_dropped_without_room() {
        let day = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
        let l = layout(&[], day, Geo::new(false, 480.0, 30.0), true, true, true, 10.0);
        let d = l.date.expect("room for the header");
        assert_eq!((l.geo.start, l.geo.start + l.geo.len), (d.rect.w, 480.0));
        assert_eq!(l.geo.t(0.0), d.rect.w);
        assert!(layout(&[], day, Geo::new(false, 60.0, 30.0), true, true, true, 10.0).date.is_none());
    }

    #[test]
    fn days_split_the_cross_axis_and_keep_their_timelines_aligned() {
        let day = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
        // A vertical bar: one column per day.
        let parts = split(Geo::new(true, 52.0, 600.0), 3, 2.0);
        assert_eq!(parts.iter().map(|g| (g.cross, g.breadth)).collect::<Vec<_>>(), vec![(0.0, 16.0), (18.0, 16.0), (36.0, 16.0)]);
        let (a, b) = (layout(&[], day, parts[0], true, true, true, 10.0), layout(&[], day, parts[1], true, true, true, 10.0));
        let d = b.date.unwrap();
        assert_eq!((d.rect.x, d.rect.y, d.rect.w), (18.0, 0.0, 16.0));
        assert_eq!(a.geo.t(600.0), b.geo.t(600.0), "10:00 is at the same height in every column");
        // A horizontal bar: one row per day.
        let rows = split(Geo::new(false, 600.0, 32.0), 2, 2.0);
        assert_eq!(rows[1].rect(0.0, 10.0, 0.0, rows[1].breadth), Rect { x: 0.0, y: 17.0, w: 10.0, h: 15.0 });
    }

    #[test]
    fn orientation_only_swaps_axes() {
        let h = Geo::new(false, 1440.0, 30.0);
        let v = Geo::new(true, 30.0, 1440.0);
        assert_eq!(h.rect(h.t(60.0), h.t(120.0), 0.0, 10.0), Rect { x: 60.0, y: 0.0, w: 60.0, h: 10.0 });
        assert_eq!(v.rect(v.t(60.0), v.t(120.0), 0.0, 10.0), Rect { x: 0.0, y: 60.0, w: 10.0, h: 60.0 });
    }
}
