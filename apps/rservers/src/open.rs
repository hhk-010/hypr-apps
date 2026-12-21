//! Opening a server's page, as the dotfiles' `open-server` and leader keys do:
//! Jellyfin's, Sunshine's and the download stack's pages are Chrome app
//! windows on the Media workspace, each with a window class of its own (Chrome
//! names it after the address's host and path, never its port, so the stack's
//! pages are under names of their own in `.localhost`). The window is focused
//! if it is open, else started there. Tailscale has no page here: its admin
//! console opens in the browser.
//!
//! The popup's own special workspace is hidden first, as the dotfiles' keys
//! hide a popup before going to an app, so the page is not opened behind it.

use hyprland::{Hyprland, lua_string, window_selector};
use serde_json::Value;

use crate::board::Server;
use crate::config::Config;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub address: String,
    /// The start of its app window's class; `None` opens it in the browser.
    pub window: Option<String>,
}

/// `server`'s page, if it has one.
pub fn page_of(server: Server, config: &Config) -> Option<Page> {
    let stack = &config.stack;
    let stack_page = |name: &str, port: u16| Page {
        address: format!("http://{name}.localhost:{port}/"),
        window: Some(format!("chrome-{name}.localhost__")),
    };
    Some(match server {
        Server::Tailscale => Page { address: config.tailscale.page.clone(), window: None },
        Server::Jellyfin => Page {
            address: format!("http://localhost:{}/web/", config.jellyfin.port),
            window: Some("chrome-localhost__web_-".to_owned()),
        },
        Server::Sunshine => Page {
            address: format!("https://localhost:{}/", u32::from(config.sunshine.port) + 1),
            window: Some("chrome-localhost__-".to_owned()),
        },
        Server::Gluetun => return None,
        Server::Qbittorrent => stack_page("qbittorrent", stack.qbittorrent_port),
        Server::Sonarr => stack_page("sonarr", stack.sonarr_port),
        Server::Radarr => stack_page("radarr", stack.radarr_port),
        Server::Prowlarr => stack_page("prowlarr", stack.prowlarr_port),
    })
}

/// Opens `page` through Hyprland; `pid` is this process, whose popup is
/// hidden first.
pub fn open(hyprland: &Hyprland, page: &Page, config: &Config, pid: u32) -> Result<(), String> {
    let clients = hyprland.json("clients").map_err(|problem| problem.to_string())?;
    let clients = clients.as_array().cloned().unwrap_or_default();
    let mut dispatchers = Vec::new();
    if let Some(special) = shown_special_of(hyprland, &clients, pid) {
        dispatchers.push(format!("hl.dsp.workspace.toggle_special({})", lua_string(&special)));
    }
    match &page.window {
        None => dispatchers.push(exec(&format!("{} {}", config.pages.browser, page.address))),
        Some(class) => match last_used(&clients, class) {
            Some(address) => dispatchers.push(format!("hl.dsp.focus({{ window = {} }})", window_selector(&address))),
            None => {
                dispatchers.push(format!("hl.dsp.focus({{ workspace = {} }})", config.pages.workspace));
                dispatchers.push(exec(&format!("{}{}", config.pages.app, page.address)));
            }
        },
    }
    hyprland.dispatch_all(&dispatchers).map_err(|problem| problem.to_string())
}

fn exec(command: &str) -> String {
    format!("hl.dsp.exec_cmd({})", lua_string(command))
}

/// The special workspace this process's window is on, if a monitor shows it.
fn shown_special_of(hyprland: &Hyprland, clients: &[Value], pid: u32) -> Option<String> {
    let own = clients.iter().find(|client| client["pid"].as_u64() == Some(u64::from(pid)))?;
    let workspace = own["workspace"]["name"].as_str()?;
    let special = workspace.strip_prefix("special:")?;
    let monitors = hyprland.json("monitors").ok()?;
    let shown =
        monitors.as_array()?.iter().any(|monitor| monitor["specialWorkspace"]["name"].as_str() == Some(workspace));
    shown.then(|| special.to_owned())
}

/// The window of `class` last focused, as the dotfiles' `on()` picks one:
/// a window never focused counts as the oldest.
fn last_used(clients: &[Value], class: &str) -> Option<String> {
    let age = |client: &&Value| client["focusHistoryID"].as_i64().filter(|age| *age >= 0).unwrap_or(i64::MAX);
    clients
        .iter()
        .filter(|client| client["class"].as_str().is_some_and(|name| name.starts_with(class)))
        .min_by_key(age)
        .and_then(|client| client["address"].as_str().map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use hyprland::fake::FakeHyprland;
    use serde_json::json;

    use super::*;

    fn fake(clients: Value, monitors: Value) -> FakeHyprland {
        FakeHyprland::start(move |request| match request {
            "j/clients" => clients.to_string(),
            "j/monitors" => monitors.to_string(),
            _ => "ok".to_owned(),
        })
    }

    fn dispatched(fake: &FakeHyprland) -> Vec<String> {
        fake.requests().into_iter().filter(|request| request.starts_with("[[BATCH]]")).collect()
    }

    #[test]
    fn every_server_but_gluetun_has_the_page_the_bar_opens() {
        let config = Config::default();
        assert_eq!(page_of(Server::Sunshine, &config).unwrap().address, "https://localhost:47990/");
        assert_eq!(page_of(Server::Jellyfin, &config).unwrap().address, "http://localhost:8096/web/");
        assert_eq!(
            page_of(Server::Sonarr, &config),
            Some(Page {
                address: "http://sonarr.localhost:8989/".into(),
                window: Some("chrome-sonarr.localhost__".into())
            })
        );
        assert_eq!(page_of(Server::Tailscale, &config).unwrap().window, None);
        assert_eq!(page_of(Server::Gluetun, &config), None);
    }

    #[test]
    fn an_open_page_is_focused_the_one_used_last() {
        let clients = json!([
            {"pid": 9, "class": "chrome-sonarr.localhost__-Default", "address": "0xold", "focusHistoryID": 4, "workspace": {"name": "5"}},
            {"pid": 9, "class": "chrome-sonarr.localhost__-Default", "address": "0xnew", "focusHistoryID": 1, "workspace": {"name": "5"}},
            {"pid": 9, "class": "chrome-radarr.localhost__-Default", "address": "0xr", "focusHistoryID": 0, "workspace": {"name": "5"}},
        ]);
        let fake = fake(clients, json!([]));
        let page = page_of(Server::Sonarr, &Config::default()).unwrap();
        open(&fake.hyprland, &page, &Config::default(), 1).unwrap();
        assert_eq!(dispatched(&fake), ["[[BATCH]]dispatch hl.dsp.focus({ window = 'address:0xnew' })"]);
    }

    #[test]
    fn a_closed_page_starts_on_media_after_hiding_the_popup() {
        let clients =
            json!([{"pid": 42, "class": "rServers", "address": "0xme", "workspace": {"name": "special:servers"}}]);
        let monitors = json!([{"specialWorkspace": {"name": "special:servers"}}]);
        let fake = fake(clients, monitors);
        let page = page_of(Server::Jellyfin, &Config::default()).unwrap();
        open(&fake.hyprland, &page, &Config::default(), 42).unwrap();
        assert_eq!(
            dispatched(&fake),
            [concat!(
                "[[BATCH]]dispatch hl.dsp.workspace.toggle_special('servers');",
                "dispatch hl.dsp.focus({ workspace = 5 });",
                "dispatch hl.dsp.exec_cmd('uwsm app -- google-chrome-stable --profile-directory=Default --app=http://localhost:8096/web/')"
            )]
        );
    }

    #[test]
    fn tailscales_console_opens_in_the_browser() {
        let fake = fake(json!([]), json!([]));
        let page = page_of(Server::Tailscale, &Config::default()).unwrap();
        open(&fake.hyprland, &page, &Config::default(), 1).unwrap();
        assert_eq!(
            dispatched(&fake),
            ["[[BATCH]]dispatch hl.dsp.exec_cmd('xdg-open https://login.tailscale.com/admin/machines')"]
        );
    }
}
