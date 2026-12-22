//! Reads the sheet on its own thread: Hyprland's socket, the bind files, the
//! tmux configs and the tmux server, none of which the window waits on. The
//! window asks with a `Load` each time it opens or comes back into view, and
//! takes the sheet whenever the thread wakes it.

use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use hyprland::Hyprland;

use crate::hypr::{self, Categories};
use crate::sheet::{Part, Place, Sheet};
use crate::tmux;

/// Where each place's keys come from.
#[derive(Debug, Clone)]
pub struct Sources {
    pub places: Vec<Place>,
    /// The running Hyprland, or `None` outside one.
    pub hyprland: Option<Hyprland>,
    pub hypr_files: Vec<PathBuf>,
    pub tmux_files: Vec<PathBuf>,
    pub tmux: String,
}

pub enum Request {
    Load,
}

/// Starts the thread. `wake` is called after each sheet it sends.
pub fn spawn(sources: Sources, wake: impl Fn() + Send + 'static) -> (Sender<Request>, Receiver<Sheet>) {
    let (requests, waiting) = mpsc::channel::<Request>();
    let (send, replies) = mpsc::channel();
    thread::spawn(move || {
        while let Ok(Request::Load) = waiting.recv() {
            // Loads asked for while one ran are all answered by the next.
            while waiting.try_recv().is_ok() {}
            if send.send(read(&sources)).is_err() {
                break;
            }
            wake();
        }
    });
    (requests, replies)
}

/// The whole sheet, each place in the order the config lists them.
pub fn read(sources: &Sources) -> Sheet {
    let needs_binds = sources.places.iter().any(|place| matches!(place, Place::Hyprland | Place::Leader));
    let binds = if needs_binds { Some(hyprland_binds(sources)) } else { None };
    let parts = sources
        .places
        .iter()
        .map(|&place| match (place, &binds) {
            (Place::Tmux, _) => tmux_part(sources),
            (_, Some(Ok(binds))) => {
                let part = match place {
                    Place::Leader => hypr::leader_part(binds),
                    _ => hypr::hyprland_part(binds, &categories(&sources.hypr_files)),
                };
                if part.sections.is_empty() { troubled(place, "No binds with a description") } else { part }
            }
            (_, Some(Err(trouble))) => troubled(place, trouble),
            (_, None) => troubled(place, "Not read"),
        })
        .collect();
    Sheet { parts }
}

fn troubled(place: Place, trouble: &str) -> Part {
    Part { place, sections: Vec::new(), trouble: Some(trouble.to_owned()) }
}

fn hyprland_binds(sources: &Sources) -> Result<Vec<hypr::HyprBind>, String> {
    let hyprland = sources.hyprland.as_ref().ok_or("Hyprland is not running, so its binds cannot be read")?;
    let json = hyprland.json("binds").map_err(|problem| format!("Hyprland did not list its binds: {problem:#}"))?;
    hypr::binds_of(json)
}

fn categories(files: &[PathBuf]) -> Categories {
    let mut categories = Categories::default();
    for text in files.iter().filter_map(|file| fs::read_to_string(file).ok()) {
        categories.read(&text);
    }
    categories
}

fn tmux_part(sources: &Sources) -> Part {
    let configs: Vec<String> = sources.tmux_files.iter().filter_map(|file| fs::read_to_string(file).ok()).collect();
    if configs.is_empty() {
        let tried: Vec<String> = sources.tmux_files.iter().map(|file| file.display().to_string()).collect();
        return troubled(Place::Tmux, &format!("No tmux config at {}", tried.join(" or ")));
    }
    let notes: Vec<tmux::Note> = configs.iter().flat_map(|config| tmux::notes_in(config)).collect();
    let config_prefix = configs.iter().filter_map(|config| tmux::prefix_in(config)).next_back();
    // Only a server that is already running: list-keys would start one,
    // which loads the whole config, plugins too.
    let running = run(&sources.tmux, &["list-sessions"]).is_some();
    let server = running.then(|| server_notes(&sources.tmux, &notes)).flatten();
    let server_prefix = running.then(|| run(&sources.tmux, &["show", "-gv", "prefix"])).flatten();
    let prefix =
        server_prefix.map(|prefix| prefix.trim().to_owned()).filter(|prefix| !prefix.is_empty()).or(config_prefix);
    let part = tmux::tmux_part(&notes, server.as_deref(), prefix.as_deref());
    if part.sections.is_empty() {
        troubled(Place::Tmux, "No binds with a note (bind -N) in the tmux config")
    } else {
        part
    }
}

/// The running server's noted keys: every table at once through `list-keys
/// -F`, or, where tmux has no `-F`, `list-keys -N` for each table the config
/// notes keys in. A table the server does not have holds none of them;
/// `None` when tmux answers neither way, so the config alone decides.
fn server_notes(program: &str, config: &[tmux::Note]) -> Option<Vec<tmux::Note>> {
    if let Some(listed) = run(program, &["list-keys", "-F", "#{key_table}\t#{key_string}\t#{key_note}"]) {
        return Some(tmux::server_notes(&listed));
    }
    let mut tables: Vec<&str> = Vec::new();
    for note in config {
        if !tables.contains(&note.table.as_str()) {
            tables.push(&note.table);
        }
    }
    let mut answered = false;
    let mut notes = Vec::new();
    for table in tables {
        if let Some(listed) = run(program, &["list-keys", "-N", "-P", "", "-T", table]) {
            answered = true;
            notes.extend(tmux::table_notes(table, &listed));
        }
    }
    answered.then_some(notes)
}

/// How long tmux has to answer. A server that hangs (a pane holding its
/// lock) would otherwise keep the whole sheet, Hyprland's places too, from
/// ever arriving, and `r` would never be heard again.
const TMUX_TIMEOUT: Duration = Duration::from_secs(2);

/// What `program` prints, if it runs and succeeds within `TMUX_TIMEOUT`; one
/// that takes longer is killed and counts as having failed.
fn run(program: &str, arguments: &[&str]) -> Option<String> {
    let mut child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (send, read) = mpsc::channel();
    // Read on a thread, so a full pipe cannot stall the child while we wait.
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        let _ = send.send(bytes);
    });
    let Ok(bytes) = read.recv_timeout(TMUX_TIMEOUT) else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let status = child.wait().ok()?;
    status.success().then(|| String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use hyprland::fake::FakeHyprland;

    use super::*;

    const BINDS_JSON: &str = include_str!("../fixtures/binds.json");
    const BINDS_LUA: &str = include_str!("../fixtures/binds.lua");
    const TMUX_CONF: &str = include_str!("../fixtures/tmux.conf");

    /// A stand-in for tmux: a running server whose keys are `listed`, or no
    /// server at all.
    fn fake_tmux(folder: &Path, listed: Option<&str>) -> String {
        let path = folder.join("tmux");
        let script = match listed {
            Some(listed) => format!(
                "#!/bin/sh\ncase \"$1\" in\n  list-sessions) echo 'main: 1 windows' ;;\n  list-keys) printf '%s' '{listed}' ;;\n  show) echo C-a ;;\nesac\n"
            ),
            None => "#!/bin/sh\necho 'no server running' >&2\nexit 1\n".to_owned(),
        };
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path.display().to_string()
    }

    fn sources(folder: &Path, hyprland: Option<Hyprland>, listed: Option<&str>) -> Sources {
        fs::write(folder.join("binds.lua"), BINDS_LUA).unwrap();
        fs::write(folder.join("tmux.conf"), TMUX_CONF).unwrap();
        Sources {
            places: vec![Place::Hyprland, Place::Leader, Place::Tmux],
            hyprland,
            hypr_files: vec![folder.join("binds.lua"), folder.join("host.lua")],
            tmux_files: vec![folder.join("tmux.conf"), folder.join("host.conf")],
            tmux: fake_tmux(folder, listed),
        }
    }

    fn fake_hyprland() -> FakeHyprland {
        FakeHyprland::start(|request| if request == "j/binds" { BINDS_JSON.to_owned() } else { "unknown".to_owned() })
    }

    #[test]
    fn every_place_is_read_in_the_configs_order() {
        let folder = tempfile::tempdir().unwrap();
        let fake = fake_hyprland();
        let sheet = read(&sources(folder.path(), Some(fake.hyprland.clone()), None));
        let places: Vec<Place> = sheet.parts.iter().map(|part| part.place).collect();
        assert_eq!(places, [Place::Hyprland, Place::Leader, Place::Tmux]);
        assert!(sheet.parts.iter().all(|part| part.trouble.is_none() && part.count() > 0), "{sheet:#?}");
        assert_eq!(sheet.parts[0].sections[0].title, "Apps");
        assert_eq!(fake.requests(), ["j/binds"], "one request serves Hyprland and the leader");
    }

    #[test]
    fn outside_hyprland_its_places_say_why_and_tmux_still_shows() {
        let folder = tempfile::tempdir().unwrap();
        let sheet = read(&sources(folder.path(), None, None));
        assert!(sheet.parts[0].trouble.as_deref().unwrap().contains("not running"));
        assert!(sheet.parts[1].trouble.is_some());
        assert!(sheet.parts[2].count() > 10);
    }

    #[test]
    fn a_running_tmux_server_decides_what_is_bound_and_its_prefix() {
        let folder = tempfile::tempdir().unwrap();
        let mut sources = sources(folder.path(), None, Some("prefix\t|\tSplit side by side\n"));
        sources.places = vec![Place::Tmux];
        let sheet = read(&sources);
        let binds: Vec<&str> =
            sheet.parts[0].sections.iter().flat_map(|section| &section.binds).map(|bind| bind.desc.as_str()).collect();
        assert_eq!(binds, ["The prefix: tap it, then the key", "Split side by side"]);
        assert_eq!(sheet.parts[0].sections[0].binds[0].keys[0][0].mods, ["Ctrl"]);
        assert_eq!(sheet.parts[0].sections[0].binds[0].keys[0][0].keys, ["A"], "the server's prefix, C-a");
    }

    #[test]
    fn a_tmux_without_list_keys_f_is_asked_table_by_table() {
        let folder = tempfile::tempdir().unwrap();
        let mut sources = sources(folder.path(), None, None);
        sources.places = vec![Place::Tmux];
        // As tmux 3.4 answers: no -F, and -N with the keys of one table.
        let script = "#!/bin/sh\ncase \"$1 $2\" in\n  list-sessions*) echo 'main: 1 windows' ;;\n  'list-keys -F') echo 'command list-keys: unknown flag -F' >&2; exit 1 ;;\n  'list-keys -N') case \"$6\" in\n      prefix) printf '|   Split side by side\\nq   Display pane numbers\\n' ;;\n      root) printf 'M-1 Go to window 1\\n' ;;\n      *) echo \"table $6 doesn't exist\" >&2; exit 1 ;;\n    esac ;;\n  'show -gv') echo C-Space ;;\nesac\n";
        fs::write(folder.path().join("tmux"), script).unwrap();
        let sheet = read(&sources);
        let binds: Vec<&str> =
            sheet.parts[0].sections.iter().flat_map(|section| &section.binds).map(|bind| bind.desc.as_str()).collect();
        assert_eq!(binds, ["The prefix: tap it, then the key", "Split side by side", "Go to window 1"]);
    }

    #[test]
    fn a_tmux_that_never_answers_is_given_up_on_and_the_config_decides() {
        let folder = tempfile::tempdir().unwrap();
        let mut sources = sources(folder.path(), None, None);
        sources.places = vec![Place::Tmux];
        fs::write(folder.path().join("tmux"), "#!/bin/sh\nexec sleep 30\n").unwrap();
        let started = std::time::Instant::now();
        let sheet = read(&sources);
        assert!(started.elapsed() < Duration::from_secs(10), "took {:?}", started.elapsed());
        assert!(sheet.parts[0].trouble.is_none() && sheet.parts[0].count() > 10, "{sheet:#?}");
    }

    #[test]
    fn no_tmux_config_says_where_it_looked() {
        let folder = tempfile::tempdir().unwrap();
        let mut sources = sources(folder.path(), None, None);
        sources.places = vec![Place::Tmux];
        sources.tmux_files = vec![folder.path().join("missing.conf")];
        let trouble = read(&sources).parts[0].trouble.clone().unwrap();
        assert!(trouble.contains("missing.conf"), "{trouble}");
    }

    #[test]
    fn the_thread_answers_a_load_and_wakes_the_window() {
        let folder = tempfile::tempdir().unwrap();
        let (woke, woken) = mpsc::channel();
        let (requests, replies) = spawn(sources(folder.path(), None, None), move || _ = woke.send(()));
        requests.send(Request::Load).unwrap();
        let sheet = replies.recv().unwrap();
        woken.recv().unwrap();
        assert_eq!(sheet.parts.len(), 3);
    }
}
