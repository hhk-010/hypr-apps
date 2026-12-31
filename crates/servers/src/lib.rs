//! Asking every server what is true of it, as the dotfiles' `servers.py` does,
//! rule for rule, so `rServers --status` can print the very line it printed.
//! What each answer means (on, off, wrong) is `board`'s, as it was
//! `server.luau`'s.
//!
//! A server is "wanted" on a machine that runs it: its unit is enabled or
//! active here, so the laptop shows only what it runs.
//! - Tailscale answers through its CLI.
//! - Jellyfin is asked for its public info on its port; its clients are the
//!   other machines holding a connection to that port.
//! - Moonshine's game-stream port tells anyone, paired or not, whether a stream
//!   is running.
//! - `qbittorrent` stands for the download stack (media-stack), wanted where
//!   its user unit is enabled or Gluetun answers. Gluetun's control server says
//!   whether the tunnel is up, with what address and forwarded port;
//!   qBittorrent's web API how many torrents download and whether peers can
//!   reach it; the others answer /ping.
//!
//! The window also wants what the bar never showed: each download, and the
//! Sonarr and Radarr queues, which need their API keys. Those are asked only
//! for the window (`Detail::Full`), and never appear in the status line.
//!
//! rServers and rRemote share this, `board`'s rows and rServers' own config, so
//! the popup, the bar and the phone never disagree.

pub mod ask;
pub mod board;
pub mod config;

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;

use serde::Serialize;
use serde_json::Value;

use crate::ask::{Http, PROGRAM_TIMEOUT};
use crate::config::Config;

/// The programs asked, by name on `PATH`; tests give stand-in scripts.
#[derive(Debug, Clone)]
pub struct Tools {
    pub systemctl: PathBuf,
    pub tailscale: PathBuf,
    pub ss: PathBuf,
}

impl Default for Tools {
    fn default() -> Self {
        Self { systemctl: "systemctl".into(), tailscale: "tailscale".into(), ss: "ss".into() }
    }
}

/// Where each server is.
#[derive(Debug, Clone)]
pub struct Places {
    pub tools: Tools,
    pub tailscale_unit: String,
    pub jellyfin_unit: String,
    pub jellyfin_port: u16,
    pub moonshine_unit: String,
    pub moonshine_port: u16,
    pub stack_unit: String,
    /// Addresses, such as `http://127.0.0.1:8000`.
    pub gluetun: String,
    pub qbittorrent: String,
    pub sonarr: String,
    pub radarr: String,
    pub prowlarr: String,
    /// media-stack's settings folder, which holds Sonarr's and Radarr's keys.
    pub settings: PathBuf,
}

impl Places {
    pub fn of(config: &Config, home: &Path) -> Self {
        let local = |port: u16| format!("http://127.0.0.1:{port}");
        let stack = &config.stack;
        Self {
            tools: Tools::default(),
            tailscale_unit: config.tailscale.unit.clone(),
            jellyfin_unit: config.jellyfin.unit.clone(),
            jellyfin_port: config.jellyfin.port,
            moonshine_unit: config.moonshine.unit_name(),
            moonshine_port: config.moonshine.port,
            stack_unit: stack.unit.clone(),
            gluetun: local(stack.gluetun_port),
            qbittorrent: local(stack.qbittorrent_port),
            sonarr: local(stack.sonarr_port),
            radarr: local(stack.radarr_port),
            prowlarr: local(stack.prowlarr_port),
            settings: settings::expand_in(&stack.settings, home),
        }
    }
}

/// How much to ask: only what the bar's line holds, or that and the detail
/// the window lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detail {
    Line,
    Full,
}

/// Every server, in servers.py's order and with its keys: serialized, this
/// is the line `rServers --status` prints.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Servers {
    pub tailscale: Tailscale,
    pub jellyfin: Jellyfin,
    pub moonshine: Moonshine,
    pub qbittorrent: Downloads,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Unit {
    pub wanted: bool,
    pub running: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tailscale {
    #[serde(flatten)]
    pub unit: Unit,
    /// Only once the unit runs and the CLI answers.
    #[serde(flatten)]
    pub answer: Option<TailscaleAnswer>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TailscaleAnswer {
    pub backend: Value,
    pub name: String,
    pub address: Value,
    pub peers: usize,
    pub online: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Jellyfin {
    #[serde(flatten)]
    pub unit: Unit,
    pub port: u16,
    /// Only while the unit runs: whether it answered.
    #[serde(flatten)]
    pub answer: Option<JellyfinAnswer>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JellyfinAnswer {
    pub responding: bool,
    #[serde(flatten)]
    pub info: Option<JellyfinInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JellyfinInfo {
    pub version: Value,
    pub server: Value,
    pub clients: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Moonshine {
    #[serde(flatten)]
    pub unit: Unit,
    #[serde(rename = "webPort")]
    pub web_port: u32,
    #[serde(flatten)]
    pub answer: Option<MoonshineAnswer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct MoonshineAnswer {
    pub responding: bool,
    pub streaming: bool,
}

/// The download stack, under qBittorrent's name as the bar knew it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Downloads {
    pub wanted: bool,
    pub running: bool,
    /// Whether Gluetun's control server answered.
    pub responding: bool,
    #[serde(flatten)]
    pub answer: Option<StackAnswer>,
    /// The window's own: each download, and the queues.
    #[serde(skip)]
    pub detail: StackDetail,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StackAnswer {
    pub vpn: Value,
    pub address: Value,
    pub country: Value,
    pub port: Value,
    pub qbittorrent: bool,
    pub connection: Value,
    pub downloading: usize,
    pub apps: Apps,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Apps {
    pub sonarr: bool,
    pub radarr: bool,
    pub prowlarr: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StackDetail {
    pub torrents: Vec<Torrent>,
    pub sonarr: Option<Queue>,
    pub radarr: Option<Queue>,
}

/// A queue, or why it could not be read.
pub type Queue = Result<Vec<Queued>, String>;

#[derive(Debug, Clone, PartialEq)]
pub struct Torrent {
    pub name: String,
    /// From 0 to 1.
    pub progress: f64,
    /// Bytes a second.
    pub speed: u64,
    /// Seconds left, unless qBittorrent cannot tell.
    pub eta: Option<u64>,
    pub state: String,
}

/// A download that is complete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    pub name: String,
    /// Unix seconds.
    pub at: u64,
}

/// One entry in Sonarr's or Radarr's queue.
#[derive(Debug, Clone, PartialEq)]
pub struct Queued {
    pub title: String,
    pub progress: Option<f64>,
    /// Sonarr's and Radarr's own `timeleft`, such as `00:12:04`.
    pub left: Option<String>,
    pub status: String,
    /// A warning or an error, with what it says.
    pub trouble: Option<String>,
}

/// What a thread's panic leaves for the one joining it. Only the tests and
/// debug builds ever see it: the release profile aborts on a panic, so a
/// thread that panics ends rServers there, with the panic hook's message.
const PANICKED: &str = "a server's thread panicked";

/// Asks every server, each on a thread of its own so one slow server costs
/// one timeout, not four.
pub fn ask(places: &Places, detail: Detail) -> Servers {
    let http = Http::default();
    let (system, user) = thread::scope(|scope| {
        let system = scope.spawn(|| {
            let names = [places.tailscale_unit.as_str(), &places.jellyfin_unit, &places.moonshine_unit];
            units(&places.tools.systemctl, &names, false)
        });
        let user = units(&places.tools.systemctl, &[&places.stack_unit], true);
        (system.join().expect(PANICKED), user)
    });
    let unit = |units: &[Unit], at: usize| units.get(at).copied().unwrap_or_default();
    thread::scope(|scope| {
        let tailscale = scope.spawn(|| tailscale(places, unit(&system, 0)));
        let jellyfin = scope.spawn(|| jellyfin(places, &http, unit(&system, 1)));
        let moonshine = scope.spawn(|| moonshine(places, &http, unit(&system, 2)));
        let qbittorrent = downloads(places, &http, unit(&user, 0), detail);
        Servers {
            tailscale: tailscale.join().expect(PANICKED),
            jellyfin: jellyfin.join().expect(PANICKED),
            moonshine: moonshine.join().expect(PANICKED),
            qbittorrent,
        }
    })
}

/// The units' state, from one `systemctl show`.
fn units(systemctl: &Path, names: &[&str], user: bool) -> Vec<Unit> {
    let mut arguments = Vec::new();
    if user {
        arguments.push("--user");
    }
    arguments.extend(["show", "--property=LoadState,UnitFileState,ActiveState"]);
    arguments.extend(names);
    parse_units(&ask::output(systemctl, &arguments, PROGRAM_TIMEOUT), names.len())
}

/// `systemctl show` prints a block of `key=value` lines per unit, in the
/// order asked, with a blank line between.
pub fn parse_units(output: &str, count: usize) -> Vec<Unit> {
    let mut blocks = output.trim().split("\n\n");
    (0..count)
        .map(|_| {
            let block = blocks.next().unwrap_or_default();
            let property = |name: &str| {
                block.lines().find_map(|line| line.split_once('=').filter(|(key, _)| *key == name).map(|(_, v)| v))
            };
            let running = property("ActiveState") == Some("active");
            let enabled = property("LoadState") == Some("loaded")
                && property("UnitFileState").unwrap_or("").starts_with("enabled");
            Unit { wanted: enabled || running, running }
        })
        .collect()
}

fn tailscale(places: &Places, unit: Unit) -> Tailscale {
    let answer = if unit.running {
        let output = ask::output(&places.tools.tailscale, &["status", "--json"], PROGRAM_TIMEOUT);
        serde_json::from_str(&output).ok().and_then(|report| tailscale_answer(&report))
    } else {
        None
    };
    Tailscale { unit, answer }
}

pub fn tailscale_answer(report: &Value) -> Option<TailscaleAnswer> {
    let report = report.as_object()?;
    let peers: Vec<&Value> =
        report.get("Peer").and_then(Value::as_object).map(|peers| peers.values().collect()).unwrap_or_default();
    let name = report.get("Self").and_then(|me| me.get("DNSName")).and_then(Value::as_str).unwrap_or("");
    let address = report.get("TailscaleIPs").and_then(Value::as_array).and_then(|ips| ips.first()).cloned();
    Some(TailscaleAnswer {
        backend: report.get("BackendState").cloned().unwrap_or(Value::Null),
        name: name.trim_end_matches('.').to_owned(),
        address: address.unwrap_or(Value::Null),
        peers: peers.len(),
        online: peers.iter().filter(|peer| truthy(peer.get("Online"))).count(),
    })
}

fn jellyfin(places: &Places, http: &Http, unit: Unit) -> Jellyfin {
    let port = places.jellyfin_port;
    let answer = unit.running.then(|| {
        let info = http.json(&format!("http://127.0.0.1:{port}/System/Info/Public")).filter(Value::is_object);
        JellyfinAnswer {
            responding: info.is_some(),
            info: info.map(|info| JellyfinInfo {
                version: info.get("Version").cloned().unwrap_or(Value::Null),
                server: info.get("ServerName").cloned().unwrap_or(Value::Null),
                clients: clients(&places.tools.ss, port),
            }),
        }
    });
    Jellyfin { unit, port, answer }
}

/// Other machines with a connection open to `port` (loopback is this one):
/// browsers and the TV app keep one open while they are in use.
fn clients(ss: &Path, port: u16) -> usize {
    let filter = format!("( sport = :{port} )");
    count_clients(&ask::output(ss, &["-Htn", "state", "established", &filter], PROGRAM_TIMEOUT))
}

/// With a state given, `ss` leaves the state column out, so the peer is the
/// fourth field.
pub fn count_clients(output: &str) -> usize {
    let mut hosts: Vec<&str> = output
        .lines()
        .filter_map(|line| line.split_whitespace().nth(3))
        .map(|peer| {
            let host = peer.rsplit_once(':').map_or(peer, |(host, _)| host);
            let host = host.trim_matches(|character| character == '[' || character == ']');
            host.strip_prefix("::ffff:").unwrap_or(host)
        })
        .filter(|host| !(host.starts_with("127.") || *host == "::1"))
        .collect();
    hosts.sort_unstable();
    hosts.dedup();
    hosts.len()
}

fn moonshine(places: &Places, http: &Http, unit: Unit) -> Moonshine {
    let port = places.moonshine_port;
    let answer = unit.running.then(|| {
        let raw = http.text(&format!("http://127.0.0.1:{port}/serverinfo"), None);
        let state = raw.as_deref().and_then(server_state);
        MoonshineAnswer {
            responding: state.is_some(),
            streaming: state.flatten().as_deref() == Some("MOONSHINE_SERVER_BUSY"),
        }
    });
    Moonshine { unit, web_port: u32::from(port) + 1, answer }
}

/// Moonshine's `/serverinfo` is XML: `None` if it is not well formed, as
/// servers.py's `ElementTree` refuses it, else the text of the root's own
/// `<state>` child (`findtext("state")` looks no deeper), if it has one.
pub fn server_state(xml: &str) -> Option<Option<String>> {
    let document = roxmltree::Document::parse(xml).ok()?;
    let state = document.root_element().children().find(|node| node.has_tag_name("state"));
    Some(state.map(|state| state.text().unwrap_or_default().to_owned()))
}

/// The text of the root's `<name>` child in `xml`, as in Sonarr's and
/// Radarr's `config.xml`.
fn element_text(xml: &str, name: &str) -> Option<String> {
    let document = roxmltree::Document::parse(xml).ok()?;
    let element = document.root_element().children().find(|node| node.has_tag_name(name))?;
    Some(element.text().unwrap_or_default().trim().to_owned())
}

fn downloads(places: &Places, http: &Http, unit: Unit, detail: Detail) -> Downloads {
    let vpn = http.json(&format!("{}/v1/vpn/status", places.gluetun)).filter(Value::is_object);
    let responding = vpn.is_some();
    let mut downloads = Downloads {
        // Started by hand, it is wanted all the same.
        wanted: unit.wanted || responding,
        running: unit.running,
        responding,
        answer: None,
        detail: StackDetail::default(),
    };
    let Some(vpn) = vpn else { return downloads };
    let object = |address: String| http.json(&address).filter(Value::is_object).unwrap_or(Value::Null);
    let address = object(format!("{}/v1/publicip/ip", places.gluetun));
    let forwarded = object(format!("{}/v1/portforward", places.gluetun));
    let transfer = http.json(&format!("{}/api/v2/transfer/info", places.qbittorrent)).filter(Value::is_object);
    let torrents = http.json(&format!("{}/api/v2/torrents/info?filter=downloading", places.qbittorrent));
    let torrents = torrents.as_ref().and_then(Value::as_array);
    let ping = |address: &str| {
        http.json(&format!("{address}/ping")).and_then(|answer| answer.get("status").cloned()) == Some("OK".into())
    };
    let field = |value: &Value, name: &str| value.get(name).cloned().unwrap_or(Value::Null);
    let port = field(&forwarded, "port");
    downloads.answer = Some(StackAnswer {
        vpn: field(&vpn, "status"),
        address: field(&address, "public_ip"),
        country: field(&address, "country"),
        port: if truthy(Some(&port)) { port } else { Value::from(0) },
        qbittorrent: transfer.is_some(),
        connection: transfer.as_ref().map_or(Value::Null, |transfer| field(transfer, "connection_status")),
        downloading: torrents.map_or(0, Vec::len),
        apps: Apps { sonarr: ping(&places.sonarr), radarr: ping(&places.radarr), prowlarr: ping(&places.prowlarr) },
    });
    if detail == Detail::Full {
        downloads.detail = StackDetail {
            torrents: torrents.map(|torrents| torrents.iter().map(torrent).collect()).unwrap_or_default(),
            sonarr: Some(queue(
                http,
                &places.sonarr,
                &places.settings.join("sonarr"),
                "includeSeries=true&includeEpisode=true",
            )),
            radarr: Some(queue(http, &places.radarr, &places.settings.join("radarr"), "includeMovie=true")),
        };
    }
    downloads
}

/// The downloads qBittorrent completed last, newest first, or `None` if it
/// does not answer. Only rRemote asks, to tell the phone. qBittorrent's own
/// time of completion is what counts: a download that only left the list of
/// moving ones may have been deleted.
pub fn finished(places: &Places) -> Option<Vec<Finished>> {
    let query = "filter=completed&sort=completion_on&reverse=true&limit=50";
    let torrents = Http::default().json(&format!("{}/api/v2/torrents/info?{query}", places.qbittorrent))?;
    let finished = torrents.as_array()?.iter().filter_map(|torrent| {
        // Not positive while qBittorrent does not know.
        let at = torrent.get("completion_on")?.as_u64().filter(|at| *at > 0)?;
        Some(Finished { name: text(torrent.get("name")), at })
    });
    Some(finished.collect())
}

/// qBittorrent's "no idea" for the time left: 100 days.
const ETA_UNKNOWN: u64 = 8_640_000;

fn torrent(value: &Value) -> Torrent {
    let eta = value.get("eta").and_then(Value::as_u64).filter(|eta| *eta < ETA_UNKNOWN);
    Torrent {
        name: text(value.get("name")),
        progress: value.get("progress").and_then(Value::as_f64).unwrap_or(0.0).clamp(0.0, 1.0),
        speed: value.get("dlspeed").and_then(Value::as_u64).unwrap_or(0),
        eta,
        state: text(value.get("state")),
    }
}

/// Sonarr's or Radarr's queue, with the API key it wrote into its settings
/// on its first start: the key lives only on this machine, never in a file
/// of the dotfiles.
fn queue(http: &Http, address: &str, settings: &Path, include: &str) -> Queue {
    let file = settings.join("config.xml");
    let key = fs::read_to_string(&file).ok().and_then(|xml| element_text(&xml, "ApiKey")).filter(|key| !key.is_empty());
    let Some(key) = key else { return Err(format!("no API key in {}", file.display())) };
    let page = http
        .json_with_key(&format!("{address}/api/v3/queue?page=1&pageSize=50&{include}"), Some(&key))
        .ok_or_else(|| "its queue did not answer".to_owned())?;
    Ok(page
        .get("records")
        .and_then(Value::as_array)
        .map(|records| records.iter().map(queued).collect())
        .unwrap_or_default())
}

pub fn queued(record: &Value) -> Queued {
    let series = record.get("series").and_then(|series| series.get("title")).and_then(Value::as_str);
    let movie = record.get("movie");
    let title = match (series, record.get("episode"), movie) {
        (Some(series), Some(episode), _) => {
            let number = |name: &str| episode.get(name).and_then(Value::as_u64).unwrap_or(0);
            let name = episode.get("title").and_then(Value::as_str).filter(|name| !name.is_empty());
            let code = format!("S{:02}E{:02}", number("seasonNumber"), number("episodeNumber"));
            match name {
                Some(name) => format!("{series} {code} · {name}"),
                None => format!("{series} {code}"),
            }
        }
        (Some(series), None, _) => series.to_owned(),
        (None, _, Some(movie)) => {
            match (movie.get("title").and_then(Value::as_str), movie.get("year").and_then(Value::as_u64)) {
                (Some(title), Some(year)) if year > 0 => format!("{title} ({year})"),
                (Some(title), _) => title.to_owned(),
                _ => text(record.get("title")),
            }
        }
        _ => text(record.get("title")),
    };
    let size = record.get("size").and_then(Value::as_f64).unwrap_or(0.0);
    let left = record.get("sizeleft").and_then(Value::as_f64).unwrap_or(0.0);
    let status = record.get("trackedDownloadState").or(record.get("status")).and_then(Value::as_str).unwrap_or("");
    let trouble = match record.get("trackedDownloadStatus").and_then(Value::as_str) {
        Some("warning" | "error") => Some(
            record
                .get("errorMessage")
                .and_then(Value::as_str)
                .filter(|message| !message.is_empty())
                .or_else(|| first_status_message(record))
                .unwrap_or("needs a look")
                .to_owned(),
        ),
        _ => None,
    };
    Queued {
        title,
        progress: (size > 0.0).then(|| (1.0 - left / size).clamp(0.0, 1.0)),
        left: record.get("timeleft").and_then(Value::as_str).map(str::to_owned),
        status: status.to_owned(),
        trouble,
    }
}

fn first_status_message(record: &Value) -> Option<&str> {
    record
        .get("statusMessages")?
        .as_array()?
        .iter()
        .find_map(|message| message.get("messages")?.as_array()?.first()?.as_str())
}

/// Python's truth: what `or` and `if` see as false.
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(value)) => *value,
        Some(Value::Number(number)) => number.as_f64() != Some(0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(fields)) => !fields.is_empty(),
    }
}

fn text(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests {
    use fake_server::{FakeServer, Reply, script};
    use serde_json::json;

    use super::*;

    #[test]
    fn units_are_wanted_when_enabled_or_running() {
        let output = "LoadState=loaded\nUnitFileState=enabled\nActiveState=inactive\n\n\
                      LoadState=loaded\nUnitFileState=disabled\nActiveState=active\n\n\
                      LoadState=not-found\nUnitFileState=\nActiveState=inactive\n";
        assert_eq!(
            parse_units(output, 4),
            [
                Unit { wanted: true, running: false },
                Unit { wanted: true, running: true },
                Unit { wanted: false, running: false },
                Unit { wanted: false, running: false },
            ]
        );
        assert_eq!(parse_units("", 2), [Unit::default(), Unit::default()]);
    }

    #[test]
    fn enabled_runtime_counts_as_enabled() {
        let output = "LoadState=loaded\nUnitFileState=enabled-runtime\nActiveState=inactive\n";
        assert_eq!(parse_units(output, 1), [Unit { wanted: true, running: false }]);
    }

    #[test]
    fn jellyfins_clients_are_other_machines_counted_once() {
        let output = "0 0 192.168.1.5:8096 192.168.1.20:51234\n\
                      0 0 192.168.1.5:8096 192.168.1.20:51240\n\
                      0 0 [::ffff:192.168.1.5]:8096 [::ffff:192.168.1.30]:40000\n\
                      0 0 127.0.0.1:8096 127.0.0.1:40001\n\
                      0 0 [::1]:8096 [::1]:40002\n";
        assert_eq!(count_clients(output), 2);
        assert_eq!(count_clients(""), 0);
    }

    #[test]
    fn tailscale_reports_its_name_address_and_peers_online() {
        let report = json!({
            "BackendState": "Running",
            "Self": {"DNSName": "desktop.tail1234.ts.net."},
            "TailscaleIPs": ["100.64.0.1", "fd7a::1"],
            "Peer": {"a": {"Online": true}, "b": {"Online": false}, "c": {}},
        });
        let answer = tailscale_answer(&report).unwrap();
        assert_eq!(
            (answer.name.as_str(), answer.address.as_str(), answer.peers, answer.online),
            ("desktop.tail1234.ts.net", Some("100.64.0.1"), 3, 1)
        );
        let signed_out = tailscale_answer(&json!({"BackendState": "NeedsLogin", "Peer": null})).unwrap();
        assert_eq!((signed_out.backend, signed_out.address, signed_out.peers), (json!("NeedsLogin"), Value::Null, 0));
        assert_eq!(tailscale_answer(&json!(null)), None);
    }

    #[test]
    fn moonshine_streams_while_its_state_is_busy() {
        let busy = r#"<?xml version="1.0" encoding="utf-8"?><root status_code="200"><state>MOONSHINE_SERVER_BUSY</state></root>"#;
        assert_eq!(server_state(busy), Some(Some("MOONSHINE_SERVER_BUSY".into())));
        assert_eq!(server_state("<root></root>"), Some(None));
        assert_eq!(server_state("not xml"), None);
    }

    /// servers.py's ElementTree refuses XML that is not well formed, and its
    /// `findtext` reads only the root's own children.
    #[test]
    fn moonshine_is_read_as_servers_py_reads_it() {
        assert_eq!(server_state("<html><body>oops</html>"), None);
        assert_eq!(server_state("<root><x><state>MOONSHINE_SERVER_BUSY</state></x></root>"), Some(None));
        assert_eq!(server_state("<root><state/></root>"), Some(Some(String::new())));
        assert_eq!(server_state(""), None);
    }

    #[test]
    fn a_queued_episode_and_film_are_named_as_people_know_them() {
        let episode = queued(&json!({
            "series": {"title": "Frieren"}, "episode": {"seasonNumber": 1, "episodeNumber": 7, "title": "Like a Fairy Tale"},
            "size": 1000.0, "sizeleft": 250.0, "timeleft": "00:04:10", "status": "downloading",
            "trackedDownloadState": "downloading", "trackedDownloadStatus": "ok",
        }));
        assert_eq!(episode.title, "Frieren S01E07 · Like a Fairy Tale");
        assert_eq!((episode.progress, episode.left.as_deref(), episode.trouble), (Some(0.75), Some("00:04:10"), None));
        let film = queued(&json!({
            "movie": {"title": "Perfect Days", "year": 2023}, "size": 0, "status": "queued",
            "trackedDownloadStatus": "warning",
            "statusMessages": [{"title": "x", "messages": ["No files found are eligible for import"]}],
        }));
        assert_eq!((film.title.as_str(), film.progress, film.status.as_str()), ("Perfect Days (2023)", None, "queued"));
        assert_eq!(film.trouble.as_deref(), Some("No files found are eligible for import"));
    }

    /// Places where nothing answers, and systemctl, tailscale and ss are
    /// stand-ins in `folder`.
    fn places(folder: &Path, systemctl: &str) -> Places {
        let closed = FakeServer::closed_address();
        Places {
            tools: Tools {
                systemctl: script(folder, "systemctl", systemctl),
                tailscale: script(folder, "tailscale", "exit 1"),
                ss: script(folder, "ss", "exit 1"),
            },
            tailscale_unit: "tailscaled.service".into(),
            jellyfin_unit: "jellyfin.service".into(),
            jellyfin_port: FakeServer::closed_port(),
            moonshine_unit: "moonshine@me.service".into(),
            moonshine_port: FakeServer::closed_port(),
            stack_unit: "media-stack.service".into(),
            gluetun: closed.clone(),
            qbittorrent: closed.clone(),
            sonarr: closed.clone(),
            radarr: closed.clone(),
            prowlarr: closed,
            settings: folder.join("media-stack"),
        }
    }

    /// systemctl's answer for each unit asked, by whether it is `--user`.
    const RUNNING_EVERYWHERE: &str = r#"for unit in "$@"; do case $unit in *.service)
        printf 'LoadState=loaded\nUnitFileState=enabled\nActiveState=active\n\n';; esac; done"#;

    #[test]
    fn nothing_wanted_asks_no_server() {
        let folder = tempfile::tempdir().unwrap();
        let servers = ask(&places(folder.path(), "exit 0"), Detail::Full);
        assert_eq!(servers.tailscale, Tailscale { unit: Unit::default(), answer: None });
        assert_eq!(servers.jellyfin.answer, None);
        assert_eq!(servers.moonshine.answer, None);
        assert!(!servers.qbittorrent.wanted && !servers.qbittorrent.responding);
    }

    #[test]
    fn systemctl_is_asked_once_for_system_units_and_once_for_user_units() {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("log");
        let body = format!("echo \"$@\" >> '{}'", log.display());
        ask(&places(folder.path(), &body), Detail::Line);
        let mut calls: Vec<String> = fs::read_to_string(&log).unwrap().lines().map(str::to_owned).collect();
        calls.sort();
        assert_eq!(
            calls,
            [
                "--user show --property=LoadState,UnitFileState,ActiveState media-stack.service",
                "show --property=LoadState,UnitFileState,ActiveState tailscaled.service jellyfin.service moonshine@me.service",
            ]
        );
    }

    #[test]
    fn every_server_is_asked_when_it_runs() {
        let folder = tempfile::tempdir().unwrap();
        let mut places = places(folder.path(), RUNNING_EVERYWHERE);
        places.tools.tailscale = script(
            folder.path(),
            "tailscale",
            r#"echo '{"BackendState": "Running", "Self": {"DNSName": "pc.ts.net."}, "TailscaleIPs": ["100.1.2.3"], "Peer": {"x": {"Online": true}}}'"#,
        );
        places.tools.ss = script(folder.path(), "ss", "echo '0 0 10.0.0.1:8096 10.0.0.9:5000'");
        let jellyfin = FakeServer::start(vec![Reply::json(200, json!({"Version": "10.11.0", "ServerName": "PC"}))]);
        places.jellyfin_port = jellyfin.port();
        let gluetun = FakeServer::start(vec![
            Reply::json(200, json!({"status": "running"})),
            Reply::json(200, json!({"public_ip": "185.1.2.3", "country": "Netherlands"})),
            Reply::json(200, json!({"port": 51413})),
        ]);
        let qbittorrent = FakeServer::start(vec![
            Reply::json(200, json!({"connection_status": "connected"})),
            Reply::json(
                200,
                json!([{"name": "Linux.iso", "progress": 0.5, "dlspeed": 2048, "eta": 60, "state": "downloading"}]),
            ),
        ]);
        let sonarr = FakeServer::start(vec![
            Reply::json(200, json!({"status": "OK"})),
            Reply::json(200, json!({"records": [{"series": {"title": "Frieren"}, "status": "queued"}]})),
        ]);
        let radarr = FakeServer::start(vec![Reply::json(200, json!({"status": "OK"}))]);
        let prowlarr = FakeServer::start(vec![Reply::json(500, json!({}))]);
        (places.gluetun, places.qbittorrent) = (gluetun.address(), qbittorrent.address());
        (places.sonarr, places.radarr, places.prowlarr) = (sonarr.address(), radarr.address(), prowlarr.address());
        fs::create_dir_all(places.settings.join("sonarr")).unwrap();
        fs::write(places.settings.join("sonarr/config.xml"), "<Config>\n  <ApiKey>0123abcd</ApiKey>\n</Config>\n")
            .unwrap();

        let servers = ask(&places, Detail::Full);
        let tailscale = servers.tailscale.answer.unwrap();
        assert_eq!((tailscale.name.as_str(), tailscale.online, tailscale.peers), ("pc.ts.net", 1, 1));
        let jellyfin_info = servers.jellyfin.answer.unwrap().info.unwrap();
        assert_eq!((jellyfin_info.version, jellyfin_info.clients), (json!("10.11.0"), 1));
        assert_eq!(servers.moonshine.answer, Some(MoonshineAnswer { responding: false, streaming: false }));
        let stack = servers.qbittorrent;
        let answer = stack.answer.unwrap();
        assert_eq!((answer.vpn, answer.port, answer.downloading), (json!("running"), json!(51413), 1));
        assert_eq!(answer.apps, Apps { sonarr: true, radarr: true, prowlarr: false });
        assert_eq!(stack.detail.torrents[0].eta, Some(60));
        assert_eq!(stack.detail.sonarr.unwrap().unwrap()[0].title, "Frieren");
        assert!(stack.detail.radarr.unwrap().unwrap_err().contains("radarr/config.xml"));
        let queue_request = &sonarr.requests()[1];
        assert!(queue_request.target.starts_with("/api/v3/queue?"));
        assert_eq!(queue_request.header("x-api-key"), Some("0123abcd"));
    }

    #[test]
    fn finished_downloads_come_with_the_time_they_completed() {
        let folder = tempfile::tempdir().unwrap();
        let mut places = places(folder.path(), "exit 0");
        assert_eq!(finished(&places), None, "qBittorrent does not answer");
        let qbittorrent = FakeServer::start(vec![Reply::json(
            200,
            json!([
                {"name": "Linux.iso", "completion_on": 1_797_000_000},
                {"name": "unknown", "completion_on": -1},
                {"name": "older", "completion_on": 0},
            ]),
        )]);
        places.qbittorrent = qbittorrent.address();
        assert_eq!(finished(&places), Some(vec![Finished { name: "Linux.iso".into(), at: 1_797_000_000 }]));
        assert!(qbittorrent.requests()[0].target.starts_with("/api/v2/torrents/info?filter=completed&"));
    }

    #[test]
    fn the_line_alone_never_reads_the_queues() {
        let folder = tempfile::tempdir().unwrap();
        let mut places = places(folder.path(), "exit 0");
        let gluetun = FakeServer::start(vec![
            Reply::json(200, json!({"status": "stopped"})),
            Reply::json(200, json!({})),
            Reply::json(200, json!({"port": 0})),
        ]);
        let sonarr = FakeServer::start(vec![Reply::json(200, json!({"status": "OK"}))]);
        (places.gluetun, places.sonarr) = (gluetun.address(), sonarr.address());
        let stack = ask(&places, Detail::Line).qbittorrent;
        assert!(stack.wanted, "a stack started by hand is wanted");
        let answer = stack.answer.unwrap();
        assert_eq!((answer.vpn, answer.port, answer.qbittorrent), (json!("stopped"), json!(0), false));
        assert_eq!(stack.detail, StackDetail::default());
        assert_eq!(sonarr.requests().len(), 1);
    }
}
