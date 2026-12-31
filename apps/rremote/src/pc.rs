//! What this PC is doing: processor, memory, graphics card, disks,
//! temperatures, network and uptime, from `/proc`, `/sys` and `nvidia-smi`.
//! What a PC does not have (another make of graphics card, a sensor) is left
//! out. How busy the processor is and how fast the network goes are the
//! difference between two looks, so the last look is kept.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use servers::ask;

/// How long one look serves everyone who asks.
const KEEP: Duration = Duration::from_secs(2);
/// A look older than this says nothing of now, so two are taken.
const STALE: Duration = Duration::from_secs(15);
const BETWEEN: Duration = Duration::from_millis(250);
const TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pc {
    processor: Processor,
    memory: Memory,
    graphics: Option<Graphics>,
    disks: Vec<Disk>,
    temperatures: Vec<Temperature>,
    /// Bytes a second over the real network cards, not the virtual ones.
    down: f64,
    up: f64,
    /// Seconds.
    uptime: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct Processor {
    name: String,
    /// From 0 to 1.
    used: f64,
}

/// In bytes; what programs could still get counts as free.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
struct Memory {
    used: u64,
    total: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct Graphics {
    name: String,
    used: f64,
    memory: Memory,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct Disk {
    path: String,
    size: u64,
    free: u64,
    used: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
struct Temperature {
    name: String,
    /// Celsius.
    degrees: f64,
}

/// The counters that only grow.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Counters {
    busy: u64,
    all: u64,
    down: u64,
    up: u64,
}

pub struct Watcher {
    /// `/`, or a folder of the tests'.
    root: PathBuf,
    nvidia: PathBuf,
    last: Mutex<Option<Look>>,
}

#[derive(Clone)]
struct Look {
    at: Instant,
    counters: Counters,
    pc: Pc,
}

impl Watcher {
    pub fn new(root: PathBuf, nvidia: PathBuf) -> Self {
        Self { root, nvidia, last: Mutex::default() }
    }

    pub fn look(&self) -> Pc {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(look) = last.as_ref().filter(|look| look.at.elapsed() < KEEP) {
            return look.pc.clone();
        }
        let before = match last.as_ref().filter(|look| look.at.elapsed() < STALE) {
            Some(look) => (look.at, look.counters),
            None => {
                let first = (Instant::now(), self.counters());
                thread::sleep(BETWEEN);
                first
            }
        };
        let (at, counters) = (Instant::now(), self.counters());
        let pc = self.pc(before.1, counters, at.duration_since(before.0));
        *last = Some(Look { at, counters, pc: pc.clone() });
        pc
    }

    fn pc(&self, before: Counters, now: Counters, between: Duration) -> Pc {
        let grown = |before: u64, now: u64| now.saturating_sub(before) as f64;
        let speed = |before, now| grown(before, now) / between.as_secs_f64().max(0.001);
        let mut temperatures = self.temperatures();
        let arguments = [
            "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu",
            "--format=csv,noheader,nounits",
        ];
        let graphics = graphics(&ask::output(&self.nvidia, &arguments, TIMEOUT)).map(|(graphics, degrees)| {
            temperatures.extend(degrees.map(|degrees| Temperature { name: "Graphics card".into(), degrees }));
            graphics
        });
        Pc {
            processor: Processor {
                name: processor_name(&self.text("proc/cpuinfo")),
                used: (grown(before.busy, now.busy) / grown(before.all, now.all).max(1.0)).min(1.0),
            },
            memory: memory(&self.text("proc/meminfo")),
            graphics,
            disks: disks::read(&[])
                .into_iter()
                .map(|disks::Disk { path, size, free, used }| Disk { path, size, free, used })
                .collect(),
            temperatures,
            down: speed(before.down, now.down),
            up: speed(before.up, now.up),
            uptime: self.text("proc/uptime").split('.').next().and_then(|text| text.parse().ok()).unwrap_or(0),
        }
    }

    fn text(&self, path: &str) -> String {
        fs::read_to_string(self.root.join(path)).unwrap_or_default()
    }

    fn counters(&self) -> Counters {
        let (busy, all) = processor(&self.text("proc/stat"));
        let cards = self.root.join("sys/class/net");
        // Bridges and Docker's pairs have no device behind them, and would count the same bytes twice.
        let (down, up) = network(&self.text("proc/net/dev"), |name| cards.join(name).join("device").exists());
        Counters { busy, all, down, up }
    }

    /// The processor's own sensor and each drive's.
    fn temperatures(&self) -> Vec<Temperature> {
        let mut folders: Vec<PathBuf> = fs::read_dir(self.root.join("sys/class/hwmon"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect();
        folders.sort();
        let read = |path: PathBuf| fs::read_to_string(path).map(|text| text.trim().to_owned()).unwrap_or_default();
        let mut found = Vec::new();
        for folder in folders {
            let (name, first) = match read(folder.join("name")).as_str() {
                // The first is the whole package's: Intel's, then AMD's.
                "coretemp" | "k10temp" => ("Processor".to_owned(), true),
                "nvme" => (read(folder.join("device/model")), false),
                _ => continue,
            };
            let Ok(thousandths) = read(folder.join("temp1_input")).parse::<f64>() else { continue };
            let name = if name.is_empty() { "Drive".to_owned() } else { name };
            let at = if first { 0 } else { found.len() };
            found.insert(at, Temperature { name, degrees: thousandths / 1000.0 });
        }
        found
    }
}

/// Busy and all time since the start, from the first line of `/proc/stat`.
fn processor(stat: &str) -> (u64, u64) {
    let line = stat.lines().next().and_then(|line| line.strip_prefix("cpu ")).unwrap_or_default();
    // Those after the eighth (guests) are counted in the first two already.
    let times: Vec<u64> = line.split_whitespace().take(8).filter_map(|time| time.parse().ok()).collect();
    let all: u64 = times.iter().sum();
    // Idle, and idle with a disk to wait for.
    let idle: u64 = times.iter().skip(3).take(2).sum();
    (all - idle, all)
}

fn processor_name(cpuinfo: &str) -> String {
    let name = cpuinfo.lines().find_map(|line| line.strip_prefix("model name")?.split_once(':'));
    name.map(|(_, name)| name.replace("(R)", "").replace("(TM)", "").trim().to_owned()).unwrap_or_default()
}

fn memory(meminfo: &str) -> Memory {
    let kilobytes = |name: &str| -> u64 {
        let line = meminfo.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(':'));
        line.and_then(|line| line.split_whitespace().next()?.parse().ok()).unwrap_or(0)
    };
    let total = kilobytes("MemTotal");
    Memory { used: total.saturating_sub(kilobytes("MemAvailable")) * 1024, total: total * 1024 }
}

/// Bytes received and sent over the cards that are `real`.
fn network(dev: &str, real: impl Fn(&str) -> bool) -> (u64, u64) {
    let cards = dev.lines().filter_map(|line| line.split_once(':')).filter(|(name, _)| real(name.trim()));
    cards.fold((0, 0), |(down, up), (_, counts)| {
        let counts: Vec<u64> = counts.split_whitespace().map(|count| count.parse().unwrap_or(0)).collect();
        (down + counts.first().unwrap_or(&0), up + counts.get(8).unwrap_or(&0))
    })
}

/// The first card `nvidia-smi` lists, with its temperature.
fn graphics(csv: &str) -> Option<(Graphics, Option<f64>)> {
    let fields: Vec<&str> = csv.lines().next()?.split(',').map(str::trim).collect();
    let [name, used, memory, total, degrees] = fields.as_slice() else { return None };
    // A field a card does not have is "[N/A]".
    let megabytes = |text: &str| text.parse::<u64>().unwrap_or(0) * 1024 * 1024;
    let graphics = Graphics {
        name: (*name).to_owned(),
        used: used.parse::<f64>().unwrap_or(0.0) / 100.0,
        memory: Memory { used: megabytes(memory), total: megabytes(total) },
    };
    Some((graphics, degrees.parse().ok()))
}

/// This PC, for `main`.
pub fn here() -> Watcher {
    Watcher::new(Path::new("/").to_owned(), "nvidia-smi".into())
}

#[cfg(test)]
mod tests {
    use fake_server::script;

    use super::*;

    /// A PC in a folder.
    fn pc(folder: &Path) {
        for (path, text) in [
            ("proc/stat", "cpu  100 0 100 700 100 0 0 0 0 0\ncpu0 1 1 1 1\n"),
            ("proc/cpuinfo", "processor\t: 0\nmodel name\t: 13th Gen Intel(R) Core(TM) i7-13700KF\n"),
            ("proc/meminfo", "MemTotal:       1000 kB\nMemFree: 1 kB\nMemAvailable:    400 kB\n"),
            ("proc/uptime", "360560.47 5892275.37\n"),
            (
                "proc/net/dev",
                "Inter-| Receive\n face |bytes\n  eno2: 1000 1 0 0 0 0 0 0 500 1 0 0 0 0 0 0\nbr-1: 9000 1 0 0 0 0 0 0 9000 1\n",
            ),
            ("sys/class/net/eno2/device/x", ""),
            ("sys/class/net/br-1/x", ""),
            ("sys/class/hwmon/hwmon0/name", "acpitz\n"),
            ("sys/class/hwmon/hwmon0/temp1_input", "27800\n"),
            ("sys/class/hwmon/hwmon1/name", "nvme\n"),
            ("sys/class/hwmon/hwmon1/temp1_input", "31850\n"),
            ("sys/class/hwmon/hwmon1/device/model", "Samsung SSD 990   \n"),
            ("sys/class/hwmon/hwmon2/name", "coretemp\n"),
            ("sys/class/hwmon/hwmon2/temp1_input", "29000\n"),
        ] {
            let path = folder.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
    }

    #[test]
    fn the_processor_and_network_are_measured_between_two_looks() {
        let folder = tempfile::tempdir().unwrap();
        pc(folder.path());
        let watcher = Watcher::new(folder.path().to_owned(), "false".into());
        let before = watcher.counters();
        assert_eq!(before, Counters { busy: 200, all: 1000, down: 1000, up: 500 });
        let now = Counters { busy: 250, all: 1200, down: 5000, up: 500 };
        let pc = watcher.pc(before, now, Duration::from_secs(2));
        assert_eq!((pc.processor.used, pc.down, pc.up), (0.25, 2000.0, 0.0));
    }

    #[test]
    fn a_pc_without_an_nvidia_card_shows_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        pc(folder.path());
        let pc = Watcher::new(folder.path().to_owned(), folder.path().join("missing")).look();
        assert_eq!(pc.graphics, None);
        assert_eq!(pc.processor.name, "13th Gen Intel Core i7-13700KF");
        assert_eq!(pc.memory, Memory { used: 600 * 1024, total: 1000 * 1024 });
        assert_eq!(pc.uptime, 360_560);
        let temperatures: Vec<(&str, f64)> =
            pc.temperatures.iter().map(|sensor| (sensor.name.as_str(), sensor.degrees)).collect();
        assert_eq!(temperatures, [("Processor", 29.0), ("Samsung SSD 990", 31.85)]);
    }

    #[test]
    fn the_graphics_card_brings_its_temperature() {
        let folder = tempfile::tempdir().unwrap();
        pc(folder.path());
        let nvidia = script(folder.path(), "nvidia-smi", "echo 'NVIDIA GeForce RTX 4080, 37, 2048, 16376, 34'");
        let pc = Watcher::new(folder.path().to_owned(), nvidia).look();
        let card = pc.graphics.unwrap();
        assert_eq!((card.name.as_str(), card.used, card.memory.used), ("NVIDIA GeForce RTX 4080", 0.37, 2 << 30));
        assert_eq!(pc.temperatures.last().unwrap().degrees, 34.0);
        let (card, degrees) = graphics("Old, [N/A], 1, 2, [N/A]").unwrap();
        assert_eq!((card.used, degrees), (0.0, None));
        assert_eq!(graphics("NVIDIA-SMI has failed\n"), None);
    }

    #[test]
    fn a_pc_that_says_nothing_is_no_crash() {
        let folder = tempfile::tempdir().unwrap();
        let pc = Watcher::new(folder.path().to_owned(), "false".into()).look();
        assert_eq!((pc.processor.used, pc.uptime, pc.temperatures.len()), (0.0, 0, 0));
    }
}
