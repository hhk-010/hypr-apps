# rRemote

This PC on your phone. rRemote serves one page, which the phone keeps on its
home screen like an app:

- **Today**: [habits](#habits-and-money) to tick, each with its last seven days, an expense to add, what this month
  has cost, and the ways to the savings, the dashboards and the recipes.
- **Vault**: the Obsidian vault, to read. The notes `todo.md` lists as unread, a
  search over names and text, and every note by folder with working `[[links]]`.
  The library is there as rLibrary shows it: covers by kind, status and sort.
- **Servers**: each server with its state, those that need a look first, then the ones
  in use, and the downloads and queues under qBittorrent, Sonarr and Radarr, the ones
  that are moving first.
- **Projects**: every repository rProjects lists, with its branch, its uncommitted
  and unpushed work, how far it is behind and its last commit. Under each are its
  Claude Code sessions, with what each is doing and was last asked, and on top how much
  of the plan's limits is used. A project whose session waits for you comes first, then
  the others with sessions, then the ones with work; those with neither have a list of
  their own below. Nothing is fetched, so this is as
  the PC last saw the remotes.
- **PC**: how busy the processor and the NVIDIA graphics card are, memory, disks,
  temperatures, network speed and uptime, under a few [switches](#the-switches).

The arrow at the top of a page behind a tab goes back to where you were.

The bell at the top turns on notifications for that phone: it buzzes when a
session has waited for you for 30 seconds, and when a download finishes.

Beyond the bell, the switches, and habits and money it only shows things. While the page is in view it asks again every few seconds, and out of view it asks nothing.
If the PC does not answer, the page still opens, says so, and shows what it last
heard, with the time.

## Who can open it

rRemote listens on `127.0.0.1` only. [Tailscale Serve](https://tailscale.com/docs/features/tailscale-serve)
brings the phone's requests to it over HTTPS and says who sent each one, and
rRemote answers only the account this PC is signed in with, and the guests you
name. Everyone else gets "403": other people on the tailnet, devices shared with it, tagged devices, and
the internet, should Tailscale Funnel ever be turned on for its port.

A browser on this PC can open <http://localhost:7710> as well.

### Guests

`guests.logins` in the config names people who may open the page too. They get two
pages, **Servers** and **Library**, and rRemote refuses them everything else: the
sessions, the projects, the Today page, the notes behind the covers, the PC page, its
switches and the bell. They can change nothing.

Each guest needs a Tailscale account and this PC shared with it (admin console →
Machines → Share). First limit what they reach on the PC under Access controls, as
Tailscale otherwise lets them at every port that listens to the network.

## Notifications

Tap the bell and allow notifications; a first one arrives to show that the whole
way works. Tap it again to turn them off. Each phone or browser has its own bell.

- A session buzzes once for each time it waits, and not if you answer it within
  the 30 seconds. One that has only finished stays quiet.
- A download counts from the time qBittorrent says it completed, so deleting one
  is quiet and a restart repeats nothing. More than three at once are one message.

They are web push, which goes through the browser's own push service: Google's
for Chrome. rRemote encrypts each message for the phone, so that service sees when
one is sent and to which phone, but not what it says. This is the only thing
rRemote sends out of the tailnet, and only while a bell is on. A message arrives
with Tailscale off too; opening the page still needs it.

On an iPhone the page has to be on the home screen first.

## The vault

Every note outside hidden folders (`.obsidian`, `.claude`, `.git`) can be read, the
personal ones included. Tables, callouts, highlights, checkboxes, SVG drawings,
Mermaid diagrams, LaTeX and the colours of code are drawn, and so is a note, or a
part of one, that another embeds. ABC notation stays as it is written, and a
canvas, a PDF or a picture file is only named, since those need the PC.

Obsidian's Bases are drawn from their own files, as tables, cards and lists, each
with its views along the top, and so are those that a note embeds: a dashboard
changed in Obsidian is changed here. A board is shown as a table for each column.
A Base that uses something `src/bases.rs` does not know says that it can only be
seen in Obsidian.

Code too wide for the screen scrolls sideways, or has its long lines wrapped with
**Wrap lines** above it, which that phone remembers for every note. A wide table
scrolls too, and its first column stays in view.

A recipe keeps the screen on while it is in view, and a tap strikes out an
ingredient or a step, on that phone only.

## Habits and money

The Today page and the two behind it are the only ones that write in the vault:

- **Habits**: one to do, daily or so many days a week, or one to stop, where only
  the slips are marked. Each has its streak, its best, and its last five weeks to
  correct; it can be paused, dropped and taken up again.
- **Money**: a month's expenses by category and day, to add to or take a line
  from, and the savings, to add to, take from or count anew. Everything is shown in IQD,
  dollars at the rate kept in the vault's `Savings.md`, with the dollars beside it.
  Each one's savings have a column of their own, here and on Today.
  The notes keep what was paid. Without a rate, dollars stay dollars.
  Dinars can be typed in thousands: an expense under 1,000 and savings under 100,000
  are taken so, so `50` is 50,000 IQD spent and `20 000` is 20,000,000 IQD saved. The
  form shows what it will save under the amount. Dollars are always as typed.

rRemote runs the vault's own scripts for this, `expenses.py` and `habits.py` in
its `.claude/scripts`, with `python3`. They check what is typed, write the notes
and work out every sum. A vault without them has the rest of the page. If the PC
does not answer, tapping the button again saves the same thing only once.

## The switches

Keep awake (Noctalia's caffeine), Do Not Disturb, night light and its warmth, mute, volume
and the power profile. Each is set to what you tap and never toggled, so a second tap or a
page left open does not do the opposite. One this PC does not have is left out.

Night light goes on by its schedule, so by day its tile says when it starts. The times
are Noctalia's: the sunset, or `sunset` and `sunrise` under `[location]` with
`custom_schedule`. Its key on the PC turns it on whatever the time ("On all day"), and
turning it off and on here puts it back on the schedule. The warmth is the night's
temperature in kelvin, warmer to the right. Both are kept in Noctalia's settings, so they
outlast a restart. No command of Noctalia's says whether night light is on, so the
dotfiles' `bar-extras` plugin writes it to a file; without that plugin the tile and the
slider are left out.

The page can only name a switch and a value from the list in `src/switches.rs`, and
only rRemote's own page is listened to. Wi-Fi is not on it, as turning that off could
cut the phone off, and neither are locking and shutting down.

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
| `notify.waiting` | `true` | Whether phones hear of a session that waits for you. |
| `notify.waiting_after_seconds` | `30` | How long it waits first, so one you answer at the PC stays quiet. |
| `notify.downloads` | `true` | Whether phones hear of a finished download. |
| `vault.folder` | `"~/projects/vault"` | The Obsidian vault the page shows. |
| `guests.logins` | `[]` | Tailscale logins of people who may see the servers and the library. |
| `agents.state_file` | `""` | rAgents' state file. Empty: where rAgents writes it, `~/.local/state/rAgents/state.json` or in `RAGENTS_HOME`. |

Where each server is comes from rServers' config, and where the projects are from
rProjects', each read again when it changes.
The phones whose bell is on, and the key their messages are signed with, are in
`~/.local/state/rRemote/push.json`, readable by you only. Without that file each
phone subscribes again when it next opens the page.
The library's covers are kept with rLibrary's, in `~/.cache/rLibrary/covers`.
`RREMOTE_HOME` moves rRemote's own config and phones, so a development copy can
listen on another port and tells no real phone.

## How it works

| File | What it holds |
| --- | --- |
| `src/main.rs` | The flags, and the start |
| `src/access.rs` | Who is let in, as the owner or a guest, by the host and Tailscale's login header, and whether rRemote's own page sent a change |
| `src/server.rs` | The requests: the door first, then the page's files (built into the program) or a feed |
| `src/feed.rs` | `/api/servers` and `/api/projects` with its sessions, shaped from `crates/agents`, `crates/servers` and `crates/projects` |
| `src/pc.rs` | What this PC is doing, from `/proc`, `/sys`, `nvidia-smi` and `crates/disks` |
| `src/switches.rs` | The switches the page may turn, how each is read and how it is set |
| `src/news.rs` | What is worth a buzz, and what it says |
| `src/notify.rs` | The thread that looks for news and sends it |
| `src/push.rs` | Web push: the encryption, the signature, and the push services it may call |
| `src/devices.rs` | The phones whose bell is on, in `push.json` |
| `src/vault.rs` | The vault's notes, links, search, Bases and library, read again when they change |
| `src/bases.rs` | Obsidian's Bases: their filters, formulas, views and sums |
| `src/keeper.rs` | What the phone writes in the vault, each change one run of the vault's own script |
| `src/markdown.rs` | A note as pieces the page builds, never as HTML |
| `src/drawn.rs` | Diagrams as SVG, maths as MathML, and the colours of code |
| `src/config.rs`, `src/paths.rs` | The config, and where the files are, both through `crates/settings` |
| `web/app.js`, `web/vault.js`, `web/day.js`, `web/pc.js`, `web/style.css`, `web/index.html` | The page: plain JavaScript and CSS, no build step |
| `web/worker.js` | Shows the notifications. Keeps the page's files on the phone, never what the PC said |

`icon-192.png` and `icon-512.png` are drawn from `icon.svg`:
`rsvg-convert -w 512 -h 512 icon.svg -o icon-512.png`.

## Testing

`cargo test -p rremote` starts the server on a free port with a stand-in
`tailscale`, and asks it as the phone, as someone else on the tailnet, as the
internet and as a web page elsewhere would. A recorder stands in for the push
service, and the encryption is held to the example in its standard (RFC 8291).
To look at the page, run
`RREMOTE_HOME=/tmp/rremote cargo run -p rremote` with another port in that
folder's `config.toml`, and open it in a browser at a phone's size. Give it a copy of
the vault in `vault.folder` too, as the Today page writes in it.
