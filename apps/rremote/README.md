# rRemote

This PC on your phone. rRemote serves one page, which the phone keeps on its
home screen like an app:

- **Now**: every Claude Code session with what it is doing and what it was last
  asked, the ones waiting for you first, and how much of the plan's limits is used.
- **Servers**: each server with its state, and the downloads and queues under
  qBittorrent, Sonarr and Radarr, the ones that are moving first.

It only shows things; nothing on the page changes anything on the PC. While the
page is in view it asks again every few seconds, and out of view it asks nothing.
If the PC does not answer, the page still opens, says so, and shows what it last
heard, with the time.

## Who can open it

rRemote listens on `127.0.0.1` only. [Tailscale Serve](https://tailscale.com/docs/features/tailscale-serve)
brings the phone's requests to it over HTTPS and says who sent each one, and
rRemote answers only the account this PC is signed in with. Everyone else gets
"403": other people on the tailnet, devices shared with it, tagged devices, and
the internet, should Tailscale Funnel ever be turned on for its port.

A browser on this PC can open <http://localhost:7710> as well.

## Install

```sh
./install.sh              # build it here
./install.sh --download   # or install the newest build from GitHub
```

It copies `rRemote` to `~/.local/lib/rRemote` and links it into `~/.local/bin`.
The dotfiles' `rremote.service` runs it (`systemctl --user enable --now rremote`);
running `install.sh` again restarts that. `./install.sh --uninstall` stops it and
removes the program.

Then, once, on the PC:

```sh
sudo tailscale up --operator="$USER"   # sign in; the operator may run serve without sudo
tailscale serve --bg 7710              # prints the page's address, and remembers it over restarts
```

The first `serve` may print a link to turn on HTTPS for the tailnet. HTTPS puts
the PC's name and the tailnet's into the public log of certificates, though
nothing there can be opened from outside.

On the phone, with Tailscale on and the same account: open the address in
Chrome, then menu → Add to Home screen → Install.

## Config

`~/.config/rRemote/config.toml`, written from `config.default.toml` on the first
run and read at each start.

| Option | Default | What it does |
| --- | --- | --- |
| `listen.port` | `7710` | The port on `127.0.0.1`. After a change, run `tailscale serve --bg <port>` again. |
| `agents.state_file` | `""` | rAgents' state file. Empty: where rAgents writes it, `~/.local/state/rAgents/state.json` or in `RAGENTS_HOME`. |

Where each server is comes from rServers' config, read again when it changes.
`RREMOTE_HOME` moves rRemote's own config, so a development copy can listen on
another port.

## How it works

| File | What it holds |
| --- | --- |
| `src/main.rs` | The flags, and the start |
| `src/access.rs` | Who is let in, by the host and Tailscale's login header |
| `src/server.rs` | The requests: the door first, then the page's files (built into the program) or a feed |
| `src/feed.rs` | `/api/now` and `/api/servers`, shaped from `crates/agents` and `crates/servers` |
| `src/config.rs`, `src/paths.rs` | The config, and where the files are, both through `crates/settings` |
| `web/app.js`, `web/style.css`, `web/index.html` | The page: plain JavaScript and CSS, no build step |
| `web/worker.js` | Keeps the page's files on the phone, never what the PC said |

`icon-192.png` and `icon-512.png` are drawn from `icon.svg`:
`rsvg-convert -w 512 -h 512 icon.svg -o icon-512.png`.

## Testing

`cargo test -p rremote` starts the server on a free port with a stand-in
`tailscale`, and asks it as the phone, as someone else on the tailnet, as the
internet and as a web page elsewhere would. To look at the page, run
`RREMOTE_HOME=/tmp/rremote cargo run -p rremote` with another port in that
folder's `config.toml`, and open it in a browser at a phone's size.
