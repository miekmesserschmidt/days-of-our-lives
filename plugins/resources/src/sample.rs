//! Reading the system: CPU time from `/proc/stat`, memory from `/proc/meminfo`, network
//! traffic from `/proc/net/dev` and batteries from `/sys/class/power_supply`. The parsers
//! take text (and the readers a directory), so they are tested without the real files.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// One reading of all resources. Levels are fractions, 0–1; `None` = not available.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sample {
    pub cpu: Option<f64>,
    pub ram: Option<f64>,
    pub net: Option<Net>,
    pub battery: Option<Battery>,
}

/// Network traffic in bytes per second.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Net {
    pub rx: f64,
    pub tx: f64,
}

impl Net {
    pub fn total(&self) -> f64 {
        self.rx + self.tx
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Battery {
    pub level: f64,
    pub discharging: bool,
}

/// Cumulative CPU time of all cores (the `cpu` line of `/proc/stat`), in ticks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CpuTimes {
    pub busy: u64,
    pub total: u64,
}

pub fn parse_cpu(stat: &str) -> Option<CpuTimes> {
    let line = stat.lines().find(|l| l.starts_with("cpu "))?;
    let v: Vec<u64> = line.split_whitespace().skip(1).map(|f| f.parse().ok()).collect::<Option<_>>()?;
    if v.len() < 4 {
        return None;
    }
    // user nice system idle iowait irq softirq steal; guest time is already in user/nice.
    let total: u64 = v.iter().take(8).sum();
    let idle = v[3] + v.get(4).copied().unwrap_or(0);
    Some(CpuTimes { busy: total - idle, total })
}

/// Average use of all cores between two readings.
pub fn cpu_usage(prev: CpuTimes, now: CpuTimes) -> Option<f64> {
    let total = now.total.saturating_sub(prev.total);
    // iowait may go backwards, so busy can jump a little: clamp.
    let busy = now.busy.saturating_sub(prev.busy);
    (total > 0).then(|| (busy as f64 / total as f64).clamp(0.0, 1.0))
}

/// Used memory: everything that is not `MemAvailable` (so caches count as free).
pub fn parse_ram(meminfo: &str) -> Option<f64> {
    let field = |name: &str| -> Option<f64> {
        let line = meminfo.lines().find(|l| l.split(':').next() == Some(name))?;
        line.split_whitespace().nth(1)?.parse().ok()
    };
    let (total, available) = (field("MemTotal")?, field("MemAvailable")?);
    (total > 0.0).then(|| (1.0 - available / total).clamp(0.0, 1.0))
}

/// Received and sent bytes per interface.
pub type Counters = HashMap<String, (u64, u64)>;

/// The counters in `/proc/net/dev`.
pub fn parse_net(dev: &str) -> Counters {
    dev.lines()
        .filter_map(|l| {
            let (name, rest) = l.split_once(':')?;
            let f: Vec<u64> = rest.split_whitespace().map(|f| f.parse().ok()).collect::<Option<_>>()?;
            Some((name.trim().to_owned(), (*f.first()?, *f.get(8)?)))
        })
        .collect()
}

/// Traffic of the interfaces `names` between two readings `secs` apart. Interfaces that
/// are in only one reading are left out, and counters that went back (a reset) count 0.
pub fn net_rate(prev: &Counters, now: &Counters, names: &[String], secs: f64) -> Option<Net> {
    if secs <= 0.0 {
        return None;
    }
    let (mut rx, mut tx) = (0, 0);
    for name in names {
        if let (Some(a), Some(b)) = (prev.get(name), now.get(name)) {
            rx += b.0.saturating_sub(a.0);
            tx += b.1.saturating_sub(a.1);
        }
    }
    Some(Net { rx: rx as f64 / secs, tx: tx as f64 / secs })
}

/// The system batteries in `dir` (`/sys/class/power_supply`): the average capacity,
/// discharging if any of them is. Device batteries (mice, headsets) are skipped.
pub fn read_battery(dir: &Path) -> Option<Battery> {
    let read = |p: &Path, name: &str| std::fs::read_to_string(p.join(name)).map(|s| s.trim().to_owned()).unwrap_or_default();
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).collect();
    entries.sort();
    let (mut sum, mut n, mut discharging) = (0.0, 0, false);
    for p in entries {
        if read(&p, "type") != "Battery" || read(&p, "scope") == "Device" {
            continue;
        }
        let Ok(capacity) = read(&p, "capacity").parse::<f64>() else { continue };
        sum += capacity.clamp(0.0, 100.0) / 100.0;
        n += 1;
        discharging |= read(&p, "status") == "Discharging";
    }
    (n > 0).then(|| Battery { level: sum / n as f64, discharging })
}

/// Takes samples; remembers the last CPU and network readings, as their values are
/// differences.
pub struct Sampler {
    proc_dir: PathBuf,
    /// `/sys/class`
    class_dir: PathBuf,
    /// Network interfaces to count; empty = the physical ones.
    interfaces: Vec<String>,
    prev_cpu: Option<CpuTimes>,
    prev_net: Option<(Counters, Instant)>,
}

impl Sampler {
    pub fn new(proc_dir: impl Into<PathBuf>, class_dir: impl Into<PathBuf>, interfaces: Vec<String>) -> Self {
        Sampler { proc_dir: proc_dir.into(), class_dir: class_dir.into(), interfaces, prev_cpu: None, prev_net: None }
    }

    pub fn system(interfaces: Vec<String>) -> Self {
        Sampler::new("/proc", "/sys/class", interfaces)
    }

    pub fn power_dir(&self) -> PathBuf {
        self.class_dir.join("power_supply")
    }

    /// The configured interfaces, or else those with a device behind them (not `lo`,
    /// bridges, VPN tunnels or container veths, whose traffic is counted already).
    pub fn net_interfaces(&self) -> Vec<String> {
        if !self.interfaces.is_empty() {
            return self.interfaces.clone();
        }
        let dir = self.class_dir.join("net");
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().join("device").exists())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    pub fn sample(&mut self) -> Sample {
        self.sample_at(Instant::now())
    }

    /// The first sample has no CPU or network value (there is nothing to compare with yet).
    pub fn sample_at(&mut self, at: Instant) -> Sample {
        let read = |name: &str| std::fs::read_to_string(self.proc_dir.join(name)).ok();
        let now = read("stat").as_deref().and_then(parse_cpu);
        let cpu = self.prev_cpu.zip(now).and_then(|(prev, now)| cpu_usage(prev, now));
        self.prev_cpu = now;
        let net_now = read("net/dev").as_deref().map(parse_net);
        let net = match (&self.prev_net, &net_now) {
            (Some((prev, then)), Some(now)) => net_rate(prev, now, &self.net_interfaces(), at.duration_since(*then).as_secs_f64()),
            _ => None,
        };
        self.prev_net = net_now.map(|n| (n, at));
        Sample { cpu, ram: read("meminfo").as_deref().and_then(parse_ram), net, battery: read_battery(&self.power_dir()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dool-resources-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn supply(dir: &Path, name: &str, files: &[(&str, &str)]) {
        let p = dir.join(name);
        std::fs::create_dir_all(&p).unwrap();
        for (f, v) in files {
            std::fs::write(p.join(f), format!("{v}\n")).unwrap();
        }
    }

    #[test]
    fn cpu_usage_between_two_readings() {
        let a = parse_cpu("cpu  100 0 100 700 100 0 0 0 0 0\ncpu0 1 2 3 4\n").unwrap();
        assert_eq!(a, CpuTimes { busy: 200, total: 1000 });
        let b = parse_cpu("cpu  250 0 150 1300 100 0 0 0 0 0\n").unwrap();
        assert_eq!(cpu_usage(a, b), Some(0.25));
        assert_eq!(cpu_usage(a, a), None);
        assert_eq!(parse_cpu("intr 1 2 3"), None);
    }

    #[test]
    fn ram_counts_available_memory_as_free() {
        let m = "MemTotal:       32000000 kB\nMemFree:  1000 kB\nMemAvailable:   24000000 kB\n";
        assert_eq!(parse_ram(m), Some(0.25));
        assert_eq!(parse_ram("MemTotal: 100 kB\n"), None);
    }

    #[test]
    fn network_rate_of_the_chosen_interfaces() {
        let dev = |wlan: (u64, u64), eth: (u64, u64)| {
            format!(
                "Inter-|   Receive                                                |  Transmit\n \
                 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n    \
                 lo: 999 1 0 0 0 0 0 0 999 1 0 0 0 0 0 0\n  \
                 wlan0: {} 10 0 0 0 0 0 0 {} 10 0 0 0 0 0 0\n  \
                 eth0: {} 1 0 0 0 0 0 0 {} 1 0 0 0 0 0 0\n",
                wlan.0, wlan.1, eth.0, eth.1
            )
        };
        let a = parse_net(&dev((1000, 500), (50, 50)));
        assert_eq!(a.get("lo"), Some(&(999, 999)));
        assert_eq!(a.get("wlan0"), Some(&(1000, 500)));
        let b = parse_net(&dev((5000, 700), (10, 10)));
        let names = vec!["wlan0".to_owned(), "eth0".to_owned(), "gone0".to_owned()];
        // eth0's counters went back (a reset): 0.
        assert_eq!(net_rate(&a, &b, &names, 2.0), Some(Net { rx: 2000.0, tx: 100.0 }));
        assert_eq!(net_rate(&a, &b, &names, 0.0), None);
    }

    #[test]
    fn batteries_are_averaged_and_device_batteries_skipped() {
        let dir = tmp("power");
        supply(&dir, "AC", &[("type", "Mains"), ("online", "0")]);
        supply(&dir, "BAT0", &[("type", "Battery"), ("capacity", "80"), ("status", "Full")]);
        supply(&dir, "BAT1", &[("type", "Battery"), ("capacity", "20"), ("status", "Discharging")]);
        supply(&dir, "hidpp_battery_0", &[("type", "Battery"), ("scope", "Device"), ("capacity", "5"), ("status", "Discharging")]);
        assert_eq!(read_battery(&dir), Some(Battery { level: 0.5, discharging: true }));
        std::fs::remove_dir_all(dir.join("BAT0")).unwrap();
        std::fs::remove_dir_all(dir.join("BAT1")).unwrap();
        assert_eq!(read_battery(&dir), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sampler_reads_the_files() {
        let dir = tmp("sampler");
        std::fs::create_dir_all(dir.join("net")).unwrap();
        // Only wlan0 has a device behind it.
        std::fs::create_dir_all(dir.join("class/net/wlan0/device")).unwrap();
        std::fs::create_dir_all(dir.join("class/net/br0")).unwrap();
        std::fs::write(dir.join("stat"), "cpu  100 0 100 800 0 0 0 0 0 0\n").unwrap();
        std::fs::write(dir.join("meminfo"), "MemTotal: 100 kB\nMemAvailable: 60 kB\n").unwrap();
        std::fs::write(dir.join("net/dev"), "wlan0: 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0\nbr0: 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0\n").unwrap();
        let mut s = Sampler::new(&dir, dir.join("class"), vec![]);
        assert_eq!(s.net_interfaces(), ["wlan0"]);
        let t = Instant::now();
        assert_eq!(s.sample_at(t), Sample { cpu: None, ram: Some(0.4), net: None, battery: None });
        std::fs::write(dir.join("stat"), "cpu  200 0 200 1400 0 0 0 0 0 0\n").unwrap();
        std::fs::write(dir.join("net/dev"), "wlan0: 4000 0 0 0 0 0 0 0 1000 0 0 0 0 0 0 0\nbr0: 9000 0 0 0 0 0 0 0 9000 0 0 0 0 0 0 0\n").unwrap();
        let second = s.sample_at(t + std::time::Duration::from_secs(2));
        assert_eq!((second.cpu, second.net), (Some(0.25), Some(Net { rx: 2000.0, tx: 500.0 })));
        assert_eq!(Sampler::new(&dir, dir.join("class"), vec!["br0".into()]).net_interfaces(), ["br0"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
