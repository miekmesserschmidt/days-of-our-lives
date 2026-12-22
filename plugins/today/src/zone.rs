//! The plugin's time zone: `timezone`, else the IP address's (once known), else the
//! system's. Every wall-clock time (events, weather hours, now) is in it.

use chrono::{DateTime, NaiveDateTime, TimeZone};
use dool_plugin_sdk::place::Zone;
use std::sync::RwLock;

static ZONE: RwLock<Zone> = RwLock::new(Zone::System);

pub fn set(zone: Zone) {
    *ZONE.write().unwrap() = zone;
}

pub fn get() -> Zone {
    *ZONE.read().unwrap()
}

pub fn now() -> NaiveDateTime {
    get().now().naive_local()
}

/// The wall-clock time of `t`.
pub fn local<T: TimeZone>(t: DateTime<T>) -> NaiveDateTime {
    get().local(t)
}
