# hypr-apps

Small programs written to replace apps that do too much, for Linux under
Hyprland on Wayland. Each one does only the part that gets used and follows the
same keys as the rest of the desktop. They began as one person's apps, so some
still expect that setup: a certain Obsidian vault, media stack or dotfiles.

| App                          | Replaces             | What it does                                        |
| ---------------------------- | -------------------- | --------------------------------------------------- |
| [rLauncher](apps/rlauncher/) | Raycast              | Apps, files, sums, web search, keywords, clipboard  |
| [rPDF](apps/rpdf/)           | MuPDF                | Read PDFs with Vim keys                             |
| [rView](apps/rview/)         | mpv, image viewers   | Pictures and videos with the same keys              |
| [rTasks](apps/rtasks/)       | Todoist's app        | Todoist's lists, search, quick add and editing with Vim keys |
| [rLibrary](apps/rlibrary/)   | Obsidian Bases       | The vault's anime, manga, books, games, movies and series |
| [rAgents](apps/ragents/)     | Claude Code scripts  | What each Claude Code session does, and the limits  |
| [rDictate](apps/rdictate/)   | The dictate script   | Hold a key, talk, and it is typed                   |
| [rServers](apps/rservers/)   | media-stack's status | The servers, Moonshine and the download stack       |
| [rProjects](apps/rprojects/) | tmux-sessionizer     | Every project's git state and Claude Code sessions  |
| [rKeys](apps/rkeys/)         | The keybinds plugin  | Every Hyprland, leader and tmux key, searchable     |
| [rWalls](apps/rwalls/)       | The wallhaven plugin | Wallpapers from the folder and Wallhaven, cropped   |
| [rRemote](apps/rremote/)     | Walking to the PC    | Claude Code's sessions, the servers and the vault on your phone |
| [rMatrix](apps/rmatrix/)     | cmatrix              | The Matrix's falling characters, in the terminal    |
| [rToday](apps/rtoday/)       | Opening them in turn | Tasks, sessions, projects, servers and disks on one screen |

Each is named r, for Rust, followed by what it does: `rLauncher`, `rPDF`, `rView`, `rTasks`, `rLibrary`,
`rAgents`, `rDictate`, `rServers`, `rProjects`, `rKeys`, `rWalls`, `rRemote`, `rMatrix`, `rToday`. The program file is spelled that way (`rPDF`); its folder and Cargo package are
the same name in lower case, as Cargo requires.

Their windows take the desktop's colours when Noctalia is the shell and rLauncher is installed: they read
the palette Noctalia fills in for it ([how to set that up](apps/rlauncher/README.md#hyprland)) and follow a new
wallpaper or light mode by themselves. Otherwise they are dark blue, Tokyo Night's colours.

## Layout

The repo is one Cargo workspace. Every folder in `apps/` is a program with its
own README, `install.sh` and tests. Cargo builds all of them into the shared
`target` folder at the root, and the release settings in the root `Cargo.toml`
apply to all of them.

Code that two apps need goes into a crate under `crates/` once the second app
needs it, not before. [crates/viewer](crates/viewer/) is the first: the keys,
status line, dialogs and window that rPDF and rView share, whose egui half
rLibrary draws with too, and behind its `gpui` feature the status line, hints and key reader of the apps drawn with
GPUI (rTasks, rServers, rProjects, rKeys, rWalls).
[crates/bitwarden](crates/bitwarden/) reads the apps' API tokens from Bitwarden
Secrets Manager (rTasks, rLibrary, rLauncher) and the vault through `bw serve`
(rLauncher's `pw`); [crates/todoist](crates/todoist/) is Todoist's client, for rTasks and
rLauncher's `todo`; [crates/fake-server](crates/fake-server/) stands in for `bw serve`, Todoist and
AniList in their tests. [crates/resident](crates/resident/) is the socket to the one
running copy that rAgents, rDictate, rTasks, rServers, rProjects, rKeys and
rWalls each keep, [crates/hyprland](crates/hyprland/) is Hyprland's sockets, for
rLauncher, rTasks, rServers, rProjects, rKeys, rWalls, rAgents and rDictate,
[crates/picture-cache](crates/picture-cache/) is the folder rLibrary keeps its
covers in and rWalls its thumbnails, and [crates/servers](crates/servers/) asks this PC's servers and
[crates/agents](crates/agents/) reads rAgents' state file, so rRemote says what
rServers and rProjects say, [crates/library](crates/library/) reads the vault's
records and their covers for rLibrary and rRemote, [crates/projects](crates/projects/) finds the projects for rProjects and
rToday, [crates/disks](crates/disks/) says how full the disks are for rToday and
rRemote, and [crates/settings](crates/settings/) is
where every app but rLauncher, rPDF and rView finds its files and how it reads
its `config.toml`.

## Build and test

Rust comes from the system's `rust` package, 1.100 or newer for the apps drawn
with GPUI. From the root:

```sh
cargo test                               # every app
cargo test -p rlauncher                  # one app
cargo clippy --all-targets -- -D warnings
```

rPDF draws pages with PDFium, and rView plays videos with libmpv, libraries
that are not kept in git. Run `./apps/rpdf/get-pdfium.sh`
once before the first `cargo test`; libmpv comes with the system's mpv package.

All the apps but rMatrix and rToday, which run in any terminal, are built for Wayland and the Hyprland compositor. rLauncher needs
Hyprland 0.57 or later, whose config and IPC are Lua; its README explains the
hotkeys and window rules it sets up.

## Install and update

GitHub tests and builds every app after each push to `main` and keeps the
newest programs in the [latest release](https://github.com/hhk-010/hypr-apps/releases/tag/latest),
so nothing has to be built on your PC:

```sh
./apps/rlauncher/install.sh --download   # install one app from the release
./update.sh                              # update every installed app that has a newer build
./apps/rlauncher/install.sh              # build it here instead, to try a change
```

The programs are for x86_64 and an up-to-date Arch (or CachyOS); on another
system, build them there. Each download is checked against the release's hashes,
and one that does not match, or needs libraries this system lacks, is never
installed. The desktop entries and
libraries come from this checkout, so `git pull` first; the download says when
the two differ. `update.sh` also replaces a copy you built yourself.

A build takes a while after a push. When it fails, the release stays as it was,
and the repo's Actions page says why (`.github/workflows/release.yml`).

## Configs and keys

The apps' configs and the hotkeys that open them belong to the
linux-dotfiles repo (`~/projects/linux-dotfiles` on this PC), not here. It links configs
into place and binds keys for every program on this PC.
