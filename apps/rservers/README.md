# rServers

The servers this PC runs and the download stack, in one popup with Vim keys.
Each server is a row with its state, and under qBittorrent, Sonarr and Radarr
what each is doing: the downloads with their progress, speed and time left, and
the queues. Keys start, stop, restart and check the stack and Sunshine, and
Enter opens a server's page. It replaces `media-stack status` and `check` read
in a terminal, the bar's server icons as the only view of the servers, and
opening each page by its own key.

`rServers --status` prints the one line of JSON the dotfiles' `servers.py`
printed for the bar's server icons, byte for byte: the same keys in the same
order, with the same meaning. The bar's `status.luau` can run it instead of
`servers.py`, and `server.luau` draws the same icons from it.

One copy runs per home. Starting `rServers` again (a click on a bar icon, the
app menu) hands the start to the running copy through
`$XDG_RUNTIME_DIR/rServers.sock` and exits; the running copy shows its window
through Hyprland, showing the special workspace the popup key left it on, and
asks every server again if its last answer is more than a few seconds old.
`--status` never touches the running copy.

It is made for Hyprland with the Noctalia shell.

## Install

rServers is a Rust program, so it needs [Rust](https://rustup.rs), 1.100 or
newer: its window is drawn with GPUI, as rTasks' is, which draws through
Vulkan (any Mesa or NVIDIA driver provides it). From this folder:

```sh
./install.sh              # build it here
./install.sh --download   # or install the newest build from GitHub
```

The script builds the optimised program, copies it to `~/.local/lib/rServers`,
links it into `~/.local/bin`, and writes a desktop entry, so it is in the app
menu and the launcher. Run it again after a change to update the installed
copy: it stops the installed copy if it runs, so the next start is the new
build, unless that copy is running a command, which it is left to finish.
`./install.sh --uninstall` stops it too and removes the program, the link and
the entry.

Its window class is `rServers`, so the dotfiles' `popup()` shows and hides it
on a special workspace of its own, as it does rTasks.

### Trying a build without installing it

```sh
RSERVERS_HOME=/tmp/rservers cargo run -p rservers
RSERVERS_HOME=/tmp/rservers cargo run -p rservers -- --status
```

`RSERVERS_HOME` moves the config and the socket into that folder, so a
development copy leaves the real config alone and never hands its start to the
real running copy. Point `[stack] command` there at a stand-in script
to try the keys without touching the real stack.

## The servers

The rules are `servers.py`'s and `server.luau`'s, so the popup and the bar's
icons never disagree. A server is wanted on a machine that runs it: its unit
is enabled or active, so the laptop lists only what it runs, and the rest
faintly, as not run here.

| Row | Asked through | Shows |
|-----|---------------|-------|
| Tailscale | `tailscale status --json`, while `tailscaled.service` runs | connected, signed out or off; its name, address and how many devices are online |
| Jellyfin | `/System/Info/Public` on its port; `ss` for the other machines holding a connection to it | serving, and how many clients watch; its name and version |
| Sunshine | its user unit; `/serverinfo` on the game-stream port, which tells anyone whether a stream runs | ready or streaming; its page, one port up |
| Gluetun | its control server: `/v1/vpn/status`, `/v1/publicip/ip`, `/v1/portforward` | the tunnel, the public address and its country, the forwarded port |
| qBittorrent | `/api/v2/transfer/info` and the downloading torrents | whether peers can reach it, and each download with its progress, speed and time left |
| Sonarr, Radarr | `/ping`, then `/api/v3/queue` | the queue, each entry with its progress, time left and any warning |
| Prowlarr | `/ping` | answering or not |

A dot shows the state: green while a server serves, blue and slowly pulsing
while it is in use (clients, a stream, downloads), a ring while it is off by
choice or waits behind Gluetun, red when a server that should run does not, or
runs and does not answer, and a faint ring where this machine does not run it.

The download stack is wanted where `media-stack.service` is enabled, or where
Gluetun answers (started by hand). Everything in it lives in Gluetun's network,
so while Gluetun does not answer the others wait behind it.

Sonarr's and Radarr's queues need their API keys, which each wrote into its
settings on its first start and which live only on this PC:
`~/.local/share/media-stack/sonarr/config.xml` and `radarr/config.xml`
(`<ApiKey>`). rServers reads them from there each time it asks, so no key is
ever in a config file or a repository. `--status` never reads them: the bar's
line has no queues.

One thread asks every server, each on a thread of its own so one slow server
costs one timeout, not four: at once when the window opens, then every half
minute while it is in view, and again when the window comes back into view, on
`r`, and a few times quickly after a command, while what it started comes up.
A hidden window asks nothing on the schedule: nobody sees it, and the bar runs
`--status` for itself.

## Keys

| Key | Does |
|-----|------|
| `j` / `k`, Down / Up, Ctrl+`j` / `k` | Next / previous row; a count first moves that many |
| `J` / `K`, `}` / `{` | Next / previous server, past its downloads |
| Ctrl+`d` / Ctrl+`u`, Page Down / Up | Half a screen down / up |
| `gg` / `G`, Home / End | First / last row; `3G` or `3gg` the third |
| Enter, `o`, double click | Open the server's page (see below) |
| `s` / `S` / `R` | Start / stop / restart: `media-stack` on the download stack's rows, Sunshine's user unit on its row |
| `c` | `media-stack check`: the stack goes out through the VPN, and nowhere while the tunnel is down |
| Ctrl+`c` | Stop the command running, with what it started |
| `r` | Ask every server now |
| `/` | Search the rows by name and state; Enter keeps the results, Escape drops them, Ctrl+`j` / `k` and Down / Up move meanwhile, Ctrl+`w` deletes the last word and Ctrl+`u` clears the line |
| Escape | Drop a count or `g` being typed; else clear the search or the message; with none of them, close |
| `q` | Close |

A command runs on a thread, one at a time, with its output and errors in one
stream: the status line shows each line as it is printed (`media-stack
check: ok the stack goes out as …`), and once it ends the last line it
printed, in red if it failed. Closing the window while a command runs does not
cut it off: media-stack writes to a pipe only rServers reads, so it would die at
its next line, half way through a start or in `check` with the tunnel stopped.
The process stays until the command ends, having given up its socket, so a
start meanwhile opens a new window; that window refuses `s`, `S`, `R` and `c`
until the closed one's command ends, through `rServers.job.lock` beside the
socket, so two media-stack commands never run side by side. A command runs in
a process group of its own: Ctrl+`c` stops it, and so do fifteen minutes, which
only a stuck one (a wedged Docker daemon) takes. Tailscale and Jellyfin are system services, which
need root, so their rows leave starting and stopping to a terminal.

Enter opens Jellyfin's, Sunshine's
and the stack's pages as Chrome app windows on the Web workspace, the window
if it is open (the one used last), else started there; Tailscale's admin
console in the browser. The popup hides first, so the page is not opened behind
it. Gluetun has no page.

## Flags

| Flag | Does |
|------|------|
| (none) | The popup |
| `--status` | Prints the servers' state as one line of JSON, as `servers.py` did, and exits |
| `--help` | The flags |

## Config

`~/.config/rServers/config.toml` (or `$RSERVERS_HOME/config.toml`), written
from `config.default.toml` on the first run and read at each start. The running
copy reads it again each time its window is shown, if it changed, and asks the
servers again at once as it now says; the status line says **config.toml read
again**. A line
rServers cannot read leaves the defaults in place and says so in the status
line, with the line it is on; `--status` then uses the defaults too, and says
why on stderr.

| Option | Default | Means |
|--------|---------|-------|
| `asking.every_seconds` | `30` | Seconds between two rounds of asking while the window is in view, the bar's half minute |
| `tailscale.unit` | `tailscaled.service` | Tailscale's system unit |
| `tailscale.page` | `https://login.tailscale.com/admin/machines` | What Enter opens on Tailscale's row |
| `jellyfin.unit` | `jellyfin.service` | Jellyfin's system unit |
| `jellyfin.port` | `8096` | Its public info and its page, `/web/` |
| `sunshine.unit` | `app-dev.lizardbyte.app.Sunshine.service` | Sunshine's user unit, which `s`, `S` and `R` run |
| `sunshine.port` | `47989` | The game-stream port; the page is one up |
| `stack.unit` | `media-stack.service` | The download stack's user unit |
| `stack.command` | `~/.local/bin/media-stack` | What `s`, `S`, `R` and `c` run on the stack's rows |
| `stack.settings` | `~/.local/share/media-stack` | Where Sonarr's and Radarr's `config.xml`, with their API keys, are |
| `stack.gluetun_port`, `qbittorrent_port`, `sonarr_port`, `radarr_port`, `prowlarr_port` | `8000`, `8080`, `8989`, `7878`, `9696` | The ports `compose.yaml` publishes on 127.0.0.1 |
| `pages.workspace` | `2` | The workspace a page's app window starts on (Web) |
| `pages.app` | `uwsm app -- google-chrome-stable --profile-directory=Default --app=` | Opens a page as an app window; the address goes after it |
| `pages.browser` | `xdg-open` | Opens a page with no app window of its own |

## Files

| File | What it holds |
|------|---------------|
| `src/main.rs` | The flags: the popup, or `--status`; one running copy per home, through `crates/resident`'s `popup` |
| `src/status.rs` | The `--status` line, written as Python's `json.dumps` writes it |
| `src/keys.rs` | Pure: what each key does (GPUI's keystrokes are sorted into keys and text by `crates/viewer`) |
| `src/footer.rs` | Pure: the key hints for the selected row |
| `src/jobs.rs` | Pure: which command a key means on a row, and its lines made plain |
| `src/worker.rs` | The asking thread on its schedule, and the thread that runs commands under the job lock |
| `src/open.rs` | Opening a page through Hyprland |
| `src/app.rs` | The window, drawn with GPUI |
| `src/paths.rs` | Where the config lives, through `crates/settings` |

What rRemote shows too is in `crates/servers`:

| File | What it holds |
|------|---------------|
| `src/lib.rs` | Asking every server, rule for rule as `servers.py`, and what the window asks beyond it |
| `src/ask.rs` | A program's output with a timeout, and plain HTTP to this machine |
| `src/board.rs` | Pure: the rows, their states and words, and the search |
| `src/config.rs`, `config.default.toml` | The config |

## Testing

`cargo test -p rservers` asks stand-ins: `crates/fake-server` answers for
Jellyfin, Gluetun, qBittorrent and the others, and `systemctl`, `tailscale`,
`ss` and `media-stack` are scripts written into each test's temporary folder.
Opening a page is tested against `hyprland::fake::FakeHyprland`. The `--status`
line is pinned against what `servers.py` prints for the same answers; the
ignored test `the_line_is_the_one_servers_py_prints_when_nothing_runs` runs
the dotfiles' `servers.py` itself (it looks for `linux-dotfiles` beside this
repository or in the home folder).

The real window runs under a headless sway as rTasks' does, with Mesa's
lavapipe for Vulkan, `grim` for screenshots and `wtype` for keys (all of a
test's keys from one `wtype`, with `-s` pauses between them).
