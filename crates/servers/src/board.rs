//! What the window lists: a row per server with its state, and under
//! qBittorrent, Sonarr and Radarr what each is doing. The rules for on, off and
//! wrong are the bar's (`server.luau`), so the popup and the icons never
//! disagree: lit while it serves, brighter while in use, faint while off by
//! choice, red when a server that should run does not. A server this machine
//! does not run is listed faintly, as not wanted here.

use serde_json::Value;

use crate::{Queue, Servers, Torrent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Server {
    Tailscale,
    Jellyfin,
    Moonshine,
    Gluetun,
    Qbittorrent,
    Sonarr,
    Radarr,
    Prowlarr,
}

impl Server {
    pub fn name(self) -> &'static str {
        match self {
            Server::Tailscale => "Tailscale",
            Server::Jellyfin => "Jellyfin",
            Server::Moonshine => "Moonshine",
            Server::Gluetun => "Gluetun",
            Server::Qbittorrent => "qBittorrent",
            Server::Sonarr => "Sonarr",
            Server::Radarr => "Radarr",
            Server::Prowlarr => "Prowlarr",
        }
    }

    /// One of the download stack's, which media-stack starts and stops.
    pub fn in_stack(self) -> bool {
        matches!(self, Server::Gluetun | Server::Qbittorrent | Server::Sonarr | Server::Radarr | Server::Prowlarr)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Not answered yet.
    Asking,
    On,
    /// On and in use: clients watching, a stream, downloads.
    Busy,
    /// Off by choice, or waiting on another server.
    Off,
    /// Should run and does not, or runs and does not answer.
    Wrong,
    /// Not run on this machine.
    Unwanted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Server,
    /// A download or a queue entry under its server.
    Item,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub server: Server,
    pub kind: Kind,
    pub state: State,
    pub title: String,
    pub status: String,
    /// The second line: addresses, ports, speeds.
    pub facts: Vec<String>,
    pub progress: Option<f64>,
}

impl Row {
    fn server(server: Server, state: State, status: impl Into<String>, facts: Vec<String>) -> Self {
        Self {
            server,
            kind: Kind::Server,
            state,
            title: server.name().to_owned(),
            status: status.into(),
            facts,
            progress: None,
        }
    }

    fn matches(&self, query: &str) -> bool {
        [self.title.as_str(), self.status.as_str()].iter().any(|text| text.to_lowercase().contains(query))
    }
}

const ORDER: [Server; 8] = [
    Server::Tailscale,
    Server::Jellyfin,
    Server::Moonshine,
    Server::Gluetun,
    Server::Qbittorrent,
    Server::Sonarr,
    Server::Radarr,
    Server::Prowlarr,
];

const UNWANTED: &str = "Not run on this machine";
const STOPPED: &str = "Service stopped";
/// The hint is rServers' key; rRemote, which has none, leaves it out.
pub const STACK_STOPPED: &str = "Stack stopped (s starts it)";

/// Every row, in the window's order. Before the first answer each server
/// says it is being asked.
pub fn rows(servers: Option<&Servers>) -> Vec<Row> {
    let Some(servers) = servers else {
        return ORDER.iter().map(|server| Row::server(*server, State::Asking, "Asking…", Vec::new())).collect();
    };
    let mut rows = vec![tailscale(servers), jellyfin(servers), moonshine(servers)];
    stack(servers, &mut rows);
    rows
}

/// The rows that match `query`, ignoring case: a server's row stays when one
/// of its items matches, and all its items when the server's name does.
pub fn search(rows: &[Row], query: &str) -> Vec<Row> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return rows.to_vec();
    }
    let named = |server: Server| server.name().to_lowercase().contains(&query);
    let has_match =
        |server: Server| rows.iter().any(|row| row.server == server && row.kind == Kind::Item && row.matches(&query));
    rows.iter()
        .filter(|row| match row.kind {
            Kind::Server => row.matches(&query) || has_match(row.server),
            Kind::Item => named(row.server) || row.matches(&query),
        })
        .cloned()
        .collect()
}

fn tailscale(servers: &Servers) -> Row {
    let server = Server::Tailscale;
    let tailscale = &servers.tailscale;
    if !tailscale.unit.wanted {
        return Row::server(server, State::Unwanted, UNWANTED, Vec::new());
    }
    if !tailscale.unit.running {
        return Row::server(server, State::Wrong, STOPPED, Vec::new());
    }
    let Some(answer) = &tailscale.answer else { return Row::server(server, State::Off, "No answer", Vec::new()) };
    let status = match answer.backend.as_str() {
        Some("Running") => {
            let facts = vec![
                or_dash(&answer.name),
                or_dash(answer.address.as_str().unwrap_or("")),
                format!("{} of {} devices online", answer.online, answer.peers),
            ];
            return Row::server(server, State::On, "Connected", facts);
        }
        Some("Stopped") => "Off",
        Some("NeedsLogin") => "Signed out",
        Some("NeedsMachineAuth") => "Waiting for approval",
        Some("Starting") => "Starting",
        _ => "No answer",
    };
    Row::server(server, State::Off, status, Vec::new())
}

fn jellyfin(servers: &Servers) -> Row {
    let server = Server::Jellyfin;
    let jellyfin = &servers.jellyfin;
    if !jellyfin.unit.wanted {
        return Row::server(server, State::Unwanted, UNWANTED, Vec::new());
    }
    if !jellyfin.unit.running {
        return Row::server(server, State::Wrong, STOPPED, Vec::new());
    }
    let Some(info) = jellyfin.answer.as_ref().and_then(|answer| answer.info.as_ref()) else {
        return Row::server(server, State::Wrong, format!("Not answering on port {}", jellyfin.port), Vec::new());
    };
    let mut facts = vec![format!("localhost:{}", jellyfin.port)];
    facts.extend(value_text(&info.server));
    facts.extend(value_text(&info.version).map(|version| format!("version {version}")));
    match info.clients {
        0 => Row::server(server, State::On, "Serving", facts),
        1 => Row::server(server, State::Busy, "Serving 1 client", facts),
        clients => Row::server(server, State::Busy, format!("Serving {clients} clients"), facts),
    }
}

fn moonshine(servers: &Servers) -> Row {
    let server = Server::Moonshine;
    let moonshine = &servers.moonshine;
    if !moonshine.unit.wanted {
        return Row::server(server, State::Unwanted, UNWANTED, Vec::new());
    }
    if !moonshine.unit.running {
        return Row::server(server, State::Wrong, STOPPED, Vec::new());
    }
    let page = vec![format!("http://localhost:{}", moonshine.web_port)];
    match moonshine.answer {
        Some(answer) if answer.responding && answer.streaming => Row::server(server, State::Busy, "Streaming", page),
        Some(answer) if answer.responding => Row::server(server, State::On, "Ready", page),
        _ => Row::server(server, State::Wrong, "Not answering", page),
    }
}

/// Gluetun, then the apps in its network, each with what it is doing.
fn stack(servers: &Servers, rows: &mut Vec<Row>) {
    let stack = &servers.qbittorrent;
    let apps = [Server::Qbittorrent, Server::Sonarr, Server::Radarr, Server::Prowlarr];
    if !stack.wanted {
        rows.push(Row::server(Server::Gluetun, State::Unwanted, UNWANTED, Vec::new()));
        rows.extend(apps.iter().map(|app| Row::server(*app, State::Unwanted, UNWANTED, Vec::new())));
        return;
    }
    let Some(answer) = &stack.answer else {
        let status = if stack.running { "Not answering" } else { STACK_STOPPED };
        rows.push(Row::server(Server::Gluetun, State::Wrong, status, Vec::new()));
        rows.extend(apps.iter().map(|app| Row::server(*app, State::Off, "Behind Gluetun", Vec::new())));
        return;
    };
    let address = match (value_text(&answer.address), value_text(&answer.country)) {
        (Some(address), Some(country)) => format!("{address} ({country})"),
        (Some(address), None) => address,
        _ => "no address".to_owned(),
    };
    let port = match answer.port.as_u64() {
        Some(port) if port > 0 => format!("port {port} forwarded"),
        _ => "no forwarded port".to_owned(),
    };
    rows.push(if answer.vpn.as_str() == Some("running") {
        Row::server(Server::Gluetun, State::On, "Tunnel up", vec![address, port])
    } else {
        Row::server(Server::Gluetun, State::Wrong, "VPN down: the kill switch keeps the stack offline", vec![port])
    });

    if !answer.qbittorrent {
        rows.push(Row::server(Server::Qbittorrent, State::Wrong, "Not answering", Vec::new()));
    } else {
        let peers = match answer.connection.as_str() {
            Some("connected") => "open to peers".to_owned(),
            Some("firewalled") => "firewalled: no forwarded port, slower".to_owned(),
            Some("disconnected") => "disconnected".to_owned(),
            Some(other) => other.to_owned(),
            None => "–".to_owned(),
        };
        let (state, status) = match answer.downloading {
            0 => (State::On, "Nothing downloading".to_owned()),
            1 => (State::Busy, "Downloading 1".to_owned()),
            count => (State::Busy, format!("Downloading {count}")),
        };
        rows.push(Row::server(Server::Qbittorrent, state, status, vec![peers]));
        rows.extend(stack.detail.torrents.iter().map(torrent_row));
    }

    for (server, up, queue) in [
        (Server::Sonarr, answer.apps.sonarr, stack.detail.sonarr.as_ref()),
        (Server::Radarr, answer.apps.radarr, stack.detail.radarr.as_ref()),
        (Server::Prowlarr, answer.apps.prowlarr, None),
    ] {
        if !up {
            rows.push(Row::server(server, State::Wrong, "Not answering", Vec::new()));
            continue;
        }
        queue_rows(server, queue, rows);
    }
}

fn queue_rows(server: Server, queue: Option<&Queue>, rows: &mut Vec<Row>) {
    match queue {
        None => rows.push(Row::server(server, State::On, "Answering", Vec::new())),
        Some(Err(problem)) => rows.push(Row::server(server, State::On, "Answering", vec![format!("queue: {problem}")])),
        Some(Ok(items)) if items.is_empty() => rows.push(Row::server(server, State::On, "Queue empty", Vec::new())),
        Some(Ok(items)) => {
            rows.push(Row::server(server, State::Busy, format!("{} in the queue", items.len()), Vec::new()));
            rows.extend(items.iter().map(|item| {
                let mut facts: Vec<String> = item.left.as_deref().and_then(time_left).into_iter().collect();
                facts.extend(Some(words(&item.status)).filter(|status| !status.is_empty()));
                facts.extend(item.trouble.clone());
                let status = item.progress.map_or_else(String::new, percent);
                let state = if item.trouble.is_some() { State::Wrong } else { State::Busy };
                Row {
                    server,
                    kind: Kind::Item,
                    state,
                    title: item.title.clone(),
                    status,
                    facts,
                    progress: item.progress,
                }
            }));
        }
    }
}

fn torrent_row(torrent: &Torrent) -> Row {
    let mut facts = vec![speed(torrent.speed)];
    facts.extend(torrent.eta.map(|eta| format!("{} left", duration(eta))));
    let (state, says) = torrent_state(&torrent.state);
    facts.extend(says.map(str::to_owned));
    Row {
        server: Server::Qbittorrent,
        kind: Kind::Item,
        state,
        title: torrent.name.clone(),
        status: percent(torrent.progress),
        facts,
        progress: Some(torrent.progress),
    }
}

/// qBittorrent's state for a download, as words, and whether it is moving.
fn torrent_state(state: &str) -> (State, Option<&'static str>) {
    match state {
        "downloading" | "forcedDL" => (State::Busy, None),
        "stalledDL" => (State::Off, Some("stalled: no peers")),
        "metaDL" | "forcedMetaDL" => (State::Busy, Some("fetching its metadata")),
        "queuedDL" => (State::Off, Some("queued")),
        "pausedDL" | "stoppedDL" => (State::Off, Some("paused")),
        "checkingDL" | "checkingResumeData" => (State::Busy, Some("checking")),
        "allocating" => (State::Busy, Some("making room")),
        "moving" => (State::Busy, Some("moving")),
        "error" => (State::Wrong, Some("error")),
        "missingFiles" => (State::Wrong, Some("files missing")),
        _ => (State::Busy, None),
    }
}

/// Sonarr's and Radarr's camel-case states, such as `importPending`, as words.
fn words(state: &str) -> String {
    let mut words = String::with_capacity(state.len() + 4);
    for character in state.chars() {
        if character.is_uppercase() {
            words.push(' ');
        }
        words.extend(character.to_lowercase());
    }
    words
}

pub fn percent(fraction: f64) -> String {
    format!("{}%", (fraction * 100.0).floor() as u32)
}

/// Bytes a second, as the qBittorrent page shows them.
pub fn speed(bytes: u64) -> String {
    let bytes = bytes as f64;
    match bytes {
        b if b >= 1_000_000.0 => format!("{:.1} MB/s", b / 1_000_000.0),
        b if b >= 1_000.0 => format!("{:.0} kB/s", b / 1_000.0),
        b => format!("{b:.0} B/s"),
    }
}

/// A time left, to the minute once it is more than one.
pub fn duration(seconds: u64) -> String {
    let minutes = seconds.div_ceil(60);
    match seconds {
        s if s < 60 => format!("{s} s"),
        _ if minutes < 60 => format!("{minutes} min"),
        _ if minutes < 24 * 60 => match minutes % 60 {
            0 => format!("{} h", minutes / 60),
            rest => format!("{} h {rest} min", minutes / 60),
        },
        _ => match minutes / (24 * 60) {
            1 => "1 day".to_owned(),
            days => format!("{days} days"),
        },
    }
}

/// Sonarr's and Radarr's `timeleft`, `[d.]hh:mm:ss`, as a time left.
pub fn time_left(text: &str) -> Option<String> {
    let (days, clock) = match text.split_once('.') {
        Some((days, clock)) if clock.contains(':') => (days.parse::<u64>().ok()?, clock),
        _ => (0, text),
    };
    let parts: Vec<u64> = clock.split(':').map(|part| part.parse().ok()).collect::<Option<_>>()?;
    let [hours, minutes, seconds] = parts[..] else { return None };
    // Checked, as the text is the server's: a nonsense one is no time at all.
    let total = days
        .checked_mul(24)
        .and_then(|hours_in_days| hours_in_days.checked_add(hours))
        .and_then(|all_hours| all_hours.checked_mul(60)?.checked_add(minutes))
        .and_then(|all_minutes| all_minutes.checked_mul(60)?.checked_add(seconds))?;
    Some(format!("{} left", duration(total)))
}

fn value_text(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn or_dash(text: &str) -> String {
    if text.is_empty() { "–".to_owned() } else { text.to_owned() }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::*;

    fn nothing() -> Servers {
        Servers {
            tailscale: Tailscale { unit: Unit::default(), answer: None },
            jellyfin: Jellyfin { unit: Unit::default(), port: 8096, answer: None },
            moonshine: Moonshine { unit: Unit::default(), web_port: 47990, answer: None },
            qbittorrent: Downloads {
                wanted: false,
                running: false,
                responding: false,
                answer: None,
                detail: StackDetail::default(),
            },
        }
    }

    const RUNNING: Unit = Unit { wanted: true, running: true };

    fn stack_up() -> Servers {
        let mut servers = nothing();
        servers.qbittorrent = Downloads {
            wanted: true,
            running: true,
            responding: true,
            answer: Some(StackAnswer {
                vpn: json!("running"),
                address: json!("185.1.2.3"),
                country: json!("Netherlands"),
                port: json!(51413),
                qbittorrent: true,
                connection: json!("connected"),
                downloading: 1,
                apps: Apps { sonarr: true, radarr: true, prowlarr: true },
            }),
            detail: StackDetail {
                torrents: vec![Torrent {
                    name: "Frieren.S01E07.mkv".into(),
                    progress: 0.425,
                    speed: 2_100_000,
                    eta: Some(600),
                    state: "downloading".into(),
                }],
                sonarr: Some(Ok(vec![Queued {
                    title: "Frieren S01E07".into(),
                    progress: Some(0.425),
                    left: Some("00:10:00".into()),
                    status: "downloading".into(),
                    trouble: None,
                }])),
                radarr: Some(Ok(Vec::new())),
            },
        };
        servers
    }

    fn states(rows: &[Row]) -> Vec<(&str, State)> {
        rows.iter().map(|row| (row.title.as_str(), row.state)).collect()
    }

    #[test]
    fn every_server_is_asking_until_the_first_answer() {
        let rows = rows(None);
        assert_eq!(rows.len(), 8);
        assert!(rows.iter().all(|row| row.state == State::Asking));
    }

    #[test]
    fn a_server_this_machine_does_not_run_is_listed_as_not_wanted() {
        let rows = rows(Some(&nothing()));
        assert_eq!(rows.len(), 8);
        assert!(rows.iter().all(|row| row.state == State::Unwanted && row.status == UNWANTED));
    }

    #[test]
    fn a_wanted_server_that_stopped_is_wrong() {
        let mut servers = nothing();
        servers.jellyfin.unit = Unit { wanted: true, running: false };
        servers.moonshine.unit = RUNNING;
        servers.moonshine.answer = Some(MoonshineAnswer { responding: false, streaming: false });
        let rows = rows(Some(&servers));
        assert_eq!((rows[1].state, rows[1].status.as_str()), (State::Wrong, STOPPED));
        assert_eq!((rows[2].state, rows[2].status.as_str()), (State::Wrong, "Not answering"));
    }

    #[test]
    fn tailscale_signed_out_is_off_by_choice() {
        let mut servers = nothing();
        servers.tailscale = Tailscale {
            unit: RUNNING,
            answer: Some(TailscaleAnswer {
                backend: json!("NeedsLogin"),
                name: String::new(),
                address: Value::Null,
                peers: 0,
                online: 0,
            }),
        };
        assert_eq!(states(&rows(Some(&servers)))[0], ("Tailscale", State::Off));
        assert_eq!(rows(Some(&servers))[0].status, "Signed out");
    }

    #[test]
    fn jellyfin_with_clients_and_moonshine_streaming_are_busy() {
        let mut servers = nothing();
        servers.jellyfin.unit = RUNNING;
        servers.jellyfin.answer = Some(JellyfinAnswer {
            responding: true,
            info: Some(JellyfinInfo { version: json!("10.11.5"), server: json!("PC"), clients: 2 }),
        });
        servers.moonshine.unit = RUNNING;
        servers.moonshine.answer = Some(MoonshineAnswer { responding: true, streaming: true });
        let rows = rows(Some(&servers));
        assert_eq!((rows[1].state, rows[1].status.as_str()), (State::Busy, "Serving 2 clients"));
        assert_eq!(rows[1].facts, ["localhost:8096", "PC", "version 10.11.5"]);
        assert_eq!((rows[2].state, rows[2].status.as_str()), (State::Busy, "Streaming"));
    }

    #[test]
    fn the_stacks_downloads_and_queues_sit_under_their_servers() {
        let rows = rows(Some(&stack_up()));
        assert_eq!(
            states(&rows)[3..],
            [
                ("Gluetun", State::On),
                ("qBittorrent", State::Busy),
                ("Frieren.S01E07.mkv", State::Busy),
                ("Sonarr", State::Busy),
                ("Frieren S01E07", State::Busy),
                ("Radarr", State::On),
                ("Prowlarr", State::On),
            ]
        );
        assert_eq!(rows[3].facts, ["185.1.2.3 (Netherlands)", "port 51413 forwarded"]);
        assert_eq!(
            (rows[5].status.as_str(), rows[5].facts.clone()),
            ("42%", vec!["2.1 MB/s".into(), "10 min left".into()])
        );
        assert_eq!(rows[7].facts, ["10 min left", "downloading"]);
    }

    #[test]
    fn a_stack_without_gluetun_waits_behind_it() {
        let mut servers = nothing();
        servers.qbittorrent.wanted = true;
        let rows = rows(Some(&servers));
        assert_eq!(states(&rows)[3], ("Gluetun", State::Wrong));
        assert_eq!(rows[3].status, "Stack stopped (s starts it)");
        assert!(rows[4..].iter().all(|row| row.state == State::Off));
    }

    #[test]
    fn a_vpn_that_is_down_and_an_app_that_does_not_answer_are_wrong() {
        let mut servers = stack_up();
        let answer = servers.qbittorrent.answer.as_mut().unwrap();
        answer.vpn = json!("stopped");
        answer.apps.prowlarr = false;
        let rows = rows(Some(&servers));
        assert_eq!(states(&rows)[3], ("Gluetun", State::Wrong));
        assert_eq!(rows.last().map(|row| (row.state, row.status.as_str())), Some((State::Wrong, "Not answering")));
    }

    #[test]
    fn searching_keeps_a_server_with_a_matching_item_and_a_named_servers_items() {
        let rows = rows(Some(&stack_up()));
        let titles = |query| search(&rows, query).into_iter().map(|row| row.title).collect::<Vec<_>>();
        assert_eq!(titles("frieren"), ["qBittorrent", "Frieren.S01E07.mkv", "Sonarr", "Frieren S01E07"]);
        assert_eq!(titles("SONARR"), ["Sonarr", "Frieren S01E07"]);
        assert_eq!(titles("  ").len(), rows.len());
    }

    #[test]
    fn a_stalled_download_is_off_and_says_why() {
        let mut servers = stack_up();
        servers.qbittorrent.detail.torrents[0].state = "stalledDL".into();
        let row = rows(Some(&servers)).remove(5);
        assert_eq!(
            (row.state, row.facts),
            (State::Off, vec!["2.1 MB/s".into(), "10 min left".into(), "stalled: no peers".into()])
        );
    }

    #[test]
    fn queue_states_read_as_words() {
        assert_eq!([words("downloading"), words("importPending")], ["downloading", "import pending"]);
    }

    #[test]
    fn speeds_and_times_read_as_people_say_them() {
        assert_eq!(
            [speed(0), speed(512), speed(42_000), speed(2_150_000)],
            ["0 B/s", "512 B/s", "42 kB/s", "2.1 MB/s"]
        );
        assert_eq!(
            [duration(45), duration(61), duration(3600), duration(7500), duration(200_000)],
            ["45 s", "2 min", "1 h", "2 h 5 min", "2 days"]
        );
        assert_eq!(time_left("00:12:04").as_deref(), Some("13 min left"));
        assert_eq!(time_left("1.02:00:00").as_deref(), Some("1 day left"));
        assert_eq!(time_left("soon"), None);
        assert_eq!(time_left("18446744073709551615.00:00:00"), None);
    }
}
