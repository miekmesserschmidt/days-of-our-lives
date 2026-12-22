//! Where and when: a plugin instance's location profile (`locations.toml`), with the
//! gaps filled in. Each of the coordinates and the time zone is, in order: the
//! profile's (for coordinates: `latitude`/`longitude`, else `place` geocoded with
//! Open-Meteo), the public IP address's (ipwho.is, free, no API key), the system's
//! (its time zone, and that zone's coordinates in the tz database).

use crate::protocol::Location;
use chrono::{DateTime, FixedOffset, Local, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;
use serde::Deserialize;
use std::sync::OnceLock;
use std::time::Duration;

pub const IP_PLACE_URL: &str = "https://ipwho.is/?fields=success,message,city,latitude,longitude,timezone";
const GEOCODING_URL: &str = "https://geocoding-api.open-meteo.com/v1/search";
/// How long to wait before asking again after a failed lookup.
pub const RETRY: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, PartialEq)]
pub struct IpPlace {
    pub city: String,
    pub latitude: f64,
    pub longitude: f64,
    /// `None` if the answer's zone is not in the tz database.
    pub timezone: Option<Tz>,
}

static FOUND: OnceLock<IpPlace> = OnceLock::new();

/// The place of the public IP address. Blocks for the lookup (up to 10 s); the first
/// success is kept for the life of the process.
pub fn ip_place() -> Result<IpPlace, String> {
    if let Some(p) = FOUND.get() {
        return Ok(p.clone());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).build().into();
    let json = agent.get(IP_PLACE_URL).call().map_err(|e| e.to_string())?.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let place = parse(&json)?;
    Ok(FOUND.get_or_init(|| place).clone())
}

/// [`ip_place`] in a thread, retried every [`RETRY`] until it succeeds; `found` gets
/// the place once. Returns at once.
pub fn watch(found: impl FnOnce(IpPlace) + Send + 'static) {
    std::thread::spawn(move || loop {
        match ip_place() {
            Ok(p) => return found(p),
            Err(e) => log::warn!("no location from the IP address ({e}); using the system's"),
        }
        std::thread::sleep(RETRY);
    });
}

fn parse(json: &str) -> Result<IpPlace, String> {
    #[derive(Deserialize)]
    struct Zone {
        id: String,
    }
    #[derive(Deserialize)]
    struct Answer {
        success: bool,
        message: Option<String>,
        #[serde(default)]
        city: String,
        latitude: Option<f64>,
        longitude: Option<f64>,
        timezone: Option<Zone>,
    }
    let a: Answer = serde_json::from_str(json).map_err(|e| format!("unexpected answer: {e}"))?;
    match (a.success, a.latitude, a.longitude) {
        (true, Some(latitude), Some(longitude)) => Ok(IpPlace { city: a.city, latitude, longitude, timezone: a.timezone.and_then(|z| z.id.parse().ok()) }),
        _ => Err(a.message.unwrap_or_else(|| "no coordinates".into())),
    }
}

/// A time zone: a tz database zone, or the system's.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Zone {
    #[default]
    System,
    Tz(Tz),
}

impl Zone {
    /// "" = the system's zone; anything else must be in the tz database.
    pub fn parse(name: &str) -> Result<Option<Zone>, String> {
        match name {
            "" => Ok(None),
            name => name.parse().map(|tz| Some(Zone::Tz(tz))).map_err(|_| format!("unknown time zone {name:?}")),
        }
    }

    pub fn now(self) -> DateTime<FixedOffset> {
        self.at(Utc::now())
    }

    pub fn at<T: TimeZone>(self, t: DateTime<T>) -> DateTime<FixedOffset> {
        match self {
            Zone::System => t.with_timezone(&Local).fixed_offset(),
            Zone::Tz(tz) => t.with_timezone(&tz).fixed_offset(),
        }
    }

    /// The wall-clock time of `t` in this zone.
    pub fn local<T: TimeZone>(self, t: DateTime<T>) -> NaiveDateTime {
        self.at(t).naive_local()
    }
}

/// A place on the map.
#[derive(Debug, Clone, PartialEq, serde::Serialize, Deserialize)]
pub struct Coordinates {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
}

/// Validate a profile, with error messages that name the key.
pub fn check(loc: &Location) -> Result<(), String> {
    match (loc.latitude, loc.longitude) {
        (None, None) => {}
        (Some(lat), Some(lon)) => {
            if !(-90.0..=90.0).contains(&lat) {
                return Err(format!("latitude: must be between -90 and 90, got {lat}"));
            }
            if !(-180.0..=180.0).contains(&lon) {
                return Err(format!("longitude: must be between -180 and 180, got {lon}"));
            }
            if !loc.place.trim().is_empty() {
                return Err("place: set either place or latitude and longitude, not both".into());
            }
        }
        _ => return Err("latitude / longitude: set both, or neither".into()),
    }
    Zone::parse(&loc.timezone).map(|_| ()).map_err(|e| format!("timezone: {e}"))
}

/// The profile's time zone, if it sets one.
pub fn zone(loc: &Location) -> Option<Zone> {
    Zone::parse(&loc.timezone).ok().flatten()
}

/// The time zone to start with: the profile's, else the system's. Without one in the
/// profile, `found` later gets the IP address's (see [`watch`]).
pub fn watch_zone(loc: &Location, found: impl FnOnce(Zone) + Send + 'static) -> Zone {
    if let Some(z) = zone(loc) {
        return z;
    }
    watch(move |p| {
        if let Some(tz) = p.timezone {
            found(Zone::Tz(tz));
        }
    });
    Zone::System
}

/// The profile's coordinates: `latitude`/`longitude`, else `place` geocoded, else the
/// IP address's, else the system time zone's. Blocks for the lookups. Only a failed
/// geocoding of `place` is an error (it would be wrong to quietly show elsewhere).
pub fn coordinates(loc: &Location) -> Result<Coordinates, String> {
    let named = |name: String| if loc.name.is_empty() { name } else { loc.name.clone() };
    if let (Some(latitude), Some(longitude)) = (loc.latitude, loc.longitude) {
        return Ok(Coordinates { name: named(format!("{latitude:.2}, {longitude:.2}")), latitude, longitude });
    }
    if !loc.place.trim().is_empty() {
        return geocode(&loc.place).map(|c| Coordinates { name: named(c.name), ..c });
    }
    match ip_place() {
        Ok(p) => {
            let name = if p.city.is_empty() { format!("{:.2}, {:.2}", p.latitude, p.longitude) } else { p.city };
            Ok(Coordinates { name: named(name), latitude: p.latitude, longitude: p.longitude })
        }
        Err(e) => {
            log::warn!("no location from the IP address ({e}); using the system time zone's");
            let (latitude, longitude, zone) = system_location()?;
            let city = zone.rsplit('/').next().unwrap_or(&zone).replace('_', " ");
            Ok(Coordinates { name: named(city), latitude, longitude })
        }
    }
}

fn get(url: &str, query: &[(&str, String)]) -> Result<String, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).build().into();
    let req = query.iter().fold(agent.get(url), |r, (k, v)| r.query(k, v));
    let mut resp = req.call().map_err(|e| e.to_string())?;
    resp.body_mut().with_config().limit(4 * 1024 * 1024).read_to_string().map_err(|e| e.to_string())
}

#[derive(Deserialize)]
struct Found {
    #[serde(default)]
    results: Vec<Candidate>,
}

#[derive(Deserialize)]
struct Candidate {
    name: String,
    latitude: f64,
    longitude: f64,
    #[serde(default)]
    country: String,
    #[serde(default)]
    country_code: String,
    admin1: Option<String>,
    admin2: Option<String>,
    admin3: Option<String>,
    admin4: Option<String>,
}

impl Candidate {
    /// Region and country names, most specific first.
    fn areas(&self) -> Vec<&str> {
        [&self.admin4, &self.admin3, &self.admin2, &self.admin1].into_iter().flatten().map(String::as_str).chain([self.country.as_str(), self.country_code.as_str()]).filter(|s| !s.is_empty()).collect()
    }

    /// Does `qualifier` ("Gauteng", "England", "US") name one of its areas?
    fn is_in(&self, qualifier: &str) -> bool {
        let q = qualifier.to_lowercase();
        self.areas().iter().map(|a| a.to_lowercase()).any(|a| a == q || (q.chars().count() > 2 && a.contains(&q)))
    }
}

/// The place for `location` ("Pretoria", "Hatfield, England") among the geocoder's
/// results for its first part: the first one in every region named after the commas.
fn pick(location: &str, json: &str) -> Result<Coordinates, String> {
    let mut parts = location.split(',').map(str::trim).filter(|s| !s.is_empty());
    let name = parts.next().unwrap_or("");
    let qualifiers: Vec<&str> = parts.collect();
    let found: Found = serde_json::from_str(json).map_err(|e| format!("unexpected geocoding answer: {e}"))?;
    if found.results.is_empty() {
        return Err(format!("no place called {name:?} found; try a nearby town, or latitude and longitude"));
    }
    match found.results.iter().find(|c| qualifiers.iter().all(|q| c.is_in(q))) {
        Some(c) => Ok(Coordinates { name: c.name.clone(), latitude: c.latitude, longitude: c.longitude }),
        None => {
            let seen: Vec<String> = found.results.iter().take(5).map(|c| format!("{} ({})", c.name, c.areas().iter().rev().skip(1).take(2).rev().copied().collect::<Vec<_>>().join(", "))).collect();
            Err(format!("no {name:?} in {:?}; found: {}", qualifiers.join(", "), seen.join("; ")))
        }
    }
}

/// The coordinates of a place name ("Pretoria", "Hatfield, England"), from Open-Meteo's
/// geocoding.
pub fn geocode(location: &str) -> Result<Coordinates, String> {
    let name = location.split(',').next().unwrap_or("").trim().to_owned();
    let json = get(GEOCODING_URL, &[("name", name), ("count", "20".into()), ("language", "en".into()), ("format", "json".into())]).map_err(|e| format!("geocoding failed: {e}"))?;
    pick(location, &json)
}


/// The coordinates of the system's time zone (e.g. Africa/Johannesburg → -26.25,
/// 28), from the tz database.
pub fn system_location() -> Result<(f64, f64, String), String> {
    let zone = system_zone().ok_or("could not tell the system's time zone")?;
    let dirs = std::env::var("TZDIR").into_iter().chain(["/usr/share/zoneinfo", "/etc/zoneinfo", "/usr/lib/zoneinfo", "/usr/share/lib/zoneinfo"].map(String::from));
    for dir in dirs {
        for tab in ["zone1970.tab", "zone.tab"] {
            if let Some(c) = std::fs::read_to_string(format!("{dir}/{tab}")).ok().and_then(|text| zone_coordinates(&text, &zone)) {
                return Ok((c.0, c.1, zone));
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

    #[test]
    fn reads_ipwhois_answers() {
        let p = parse(r#"{"success":true,"latitude":-26.2,"longitude":28.04,"timezone":{"id":"Africa/Johannesburg","utc":"+02:00"}}"#).unwrap();
        assert_eq!(p, IpPlace { city: String::new(), latitude: -26.2, longitude: 28.04, timezone: Some(chrono_tz::Africa::Johannesburg) });
        assert_eq!(parse(r#"{"success":true,"latitude":1,"longitude":2,"timezone":{"id":"Mars/Base"}}"#).unwrap().timezone, None);
        assert_eq!(parse(r#"{"success":false,"message":"Reserved range"}"#), Err("Reserved range".into()));
    }

    #[test]
    fn zones() {
        assert_eq!(Zone::parse(""), Ok(None));
        assert!(Zone::parse("Mars/Base").is_err());
        let t = Utc.with_ymd_and_hms(2026, 1, 5, 12, 0, 0).unwrap();
        assert_eq!(Zone::parse("Asia/Tokyo").unwrap().unwrap().local(t).to_string(), "2026-01-05 21:00:00");
    }

    #[test]
    fn reads_iso_6709_coordinates_from_zone_tab() {
        let tab = "# comment\nZA,LS,SZ\t-2615+02800\tAfrica/Johannesburg\nUS\t+404251-0740023\tAmerica/New_York\tEastern (most areas)\n";
        assert_eq!(zone_coordinates(tab, "Africa/Johannesburg"), Some((-26.25, 28.0)));
        let (lat, lon) = zone_coordinates(tab, "America/New_York").unwrap();
        assert!((lat - 40.7142).abs() < 1e-3 && (lon + 74.0064).abs() < 1e-3, "{lat} {lon}");
        assert_eq!(zone_coordinates(tab, "Europe/Nowhere"), None);
    }

    #[test]
    fn geocoding_picks_the_place_in_the_named_region() {
        let json = r#"{"results":[
            {"name":"Hatfield","latitude":40.28,"longitude":-75.3,"country":"United States","country_code":"US","admin1":"Pennsylvania","admin2":"Montgomery County"},
            {"name":"Hatfield","latitude":51.76,"longitude":-0.22,"country":"United Kingdom","country_code":"GB","admin1":"England","admin2":"Hertfordshire","admin4":"Hatfield"}]}"#;
        assert_eq!(pick("Hatfield", json).unwrap().latitude, 40.28);
        assert_eq!(pick("Hatfield, England", json).unwrap().latitude, 51.76);
        assert_eq!(pick("hatfield, hertfordshire, gb", json).unwrap().latitude, 51.76);
        let e = pick("Hatfield, Pretoria", json).unwrap_err();
        assert!(e.contains(r#"no "Hatfield" in "Pretoria""#) && e.contains("Hatfield (England, United Kingdom)"), "{e}");
        assert!(pick("Nowhere", r#"{"generationtime_ms":0.1}"#).unwrap_err().contains("no place called"));
    }

    #[test]
    fn profiles_are_checked_and_their_own_values_win() {
        let loc = |j: serde_json::Value| serde_json::from_value::<Location>(j).unwrap();
        assert!(check(&loc(serde_json::json!({}))).is_ok());
        assert!(check(&loc(serde_json::json!({"latitude": 1.0}))).unwrap_err().starts_with("latitude / longitude"));
        assert!(check(&loc(serde_json::json!({"latitude": 91.0, "longitude": 0.0}))).unwrap_err().starts_with("latitude:"));
        assert!(check(&loc(serde_json::json!({"latitude": 1.0, "longitude": 0.0, "place": "Pretoria"}))).unwrap_err().starts_with("place:"));
        assert!(check(&loc(serde_json::json!({"timezone": "Mars/Base"}))).unwrap_err().starts_with("timezone:"));
        let home = loc(serde_json::json!({"latitude": -26.1365, "longitude": 27.9915, "timezone": "Africa/Johannesburg", "name": "Linden"}));
        assert_eq!(coordinates(&home), Ok(Coordinates { name: "Linden".into(), latitude: -26.1365, longitude: 27.9915 }));
        assert_eq!(zone(&home), Some(Zone::Tz(chrono_tz::Africa::Johannesburg)));
        assert_eq!(watch_zone(&home, |_| panic!("no lookup with a zone in the profile")), Zone::Tz(chrono_tz::Africa::Johannesburg));
        assert_eq!(coordinates(&loc(serde_json::json!({"latitude": 1.0, "longitude": 2.0}))).unwrap().name, "1.00, 2.00");
    }
}
