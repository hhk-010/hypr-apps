# personal-apps

Small programs written to replace apps that do too much, for Windows and for
Linux under Hyprland on Wayland. Each one does only the part that gets used,
follows the same keys as the rest of the desktop, and is built for this PC
rather than for sharing.

| App                          | Replaces             | What it does                                        |
| ---------------------------- | -------------------- | --------------------------------------------------- |
| [rLauncher](apps/rlauncher/) | Raycast              | Apps, files, sums, web search, keywords, clipboard  |
| [rPDF](apps/rpdf/)           | MuPDF                | Read PDFs with Vim keys                             |
| [rView](apps/rview/)         | mpv, image viewers   | Pictures and videos with the same keys              |
| [rTasks](apps/rtasks/)       | Todoist's app        | Todoist's lists, search and quick add with Vim keys |
| [rShelf](apps/rshelf/)       | Obsidian Bases       | The vault's anime, books, games and movies          |
| [rAgents](apps/ragents/)     | Claude Code scripts  | What each Claude Code session does, and the limits  |
| [rDictate](apps/rdictate/)   | The dictate script   | Hold a key, talk, and it is typed                   |
| [rServers](apps/rservers/)   | media-stack's status | The servers, Sunshine and the download stack        |
| [rProjects](apps/rprojects/) | tmux-sessionizer     | Every project's git state, opened in tmux           |
| [rKeys](apps/rkeys/)         | The keybinds plugin  | Every Hyprland, leader and tmux key, searchable     |
| [rWalls](apps/rwalls/)       | The wallhaven plugin | Wallpapers from the folder and Wallhaven, cropped   |

Each is named r, for Rust, followed by what it does: `rLauncher`, `rPDF`, `rView`, `rTasks`, `rShelf`,
`rAgents`, `rDictate`, `rServers`, `rProjects`, `rKeys`, `rWalls`. The program file is spelled that way (`rPDF.exe`); its folder and Cargo package are
the same name in lower case, as Cargo requires.

## Layout

The repo is one Cargo workspace. Every folder in `apps/` is a program with its
own README, `install.sh` and tests; the four that also run on Windows (rLauncher,
rPDF, rView, rTasks) have an `install.ps1` too. Cargo builds all of them into the shared
`target` folder at the root, and the release settings in the root `Cargo.toml`
apply to all of them.

Code that two apps need goes into a crate under `crates/` once the second app
needs it, not before. [crates/viewer](crates/viewer/) is the first: the keys,
status line, dialogs and window that rPDF and rView share, whose egui half
rShelf and rAgents draw with too, and behind its `gpui` feature the status line, hints and key reader of the apps drawn with
GPUI (rTasks, rServers, rProjects, rKeys, rWalls).
[crates/bitwarden](crates/bitwarden/) and [crates/todoist](crates/todoist/) are
rTasks' clients for `bw serve` and Todoist, which rLauncher's `pw` and `todo`
keywords use too, and rShelf reads its AniList token through the first; [crates/fake-server](crates/fake-server/) stands in for both
in their tests. [crates/resident](crates/resident/) is the socket to the one
running copy that rAgents, rDictate, rTasks, rServers, rProjects, rKeys and
rWalls each keep, [crates/hyprland](crates/hyprland/) is Hyprland's sockets, for
rLauncher, rTasks, rServers, rProjects, rKeys, rWalls, rAgents and rDictate,
[crates/picture-cache](crates/picture-cache/) is the folder rShelf keeps its
covers in and rWalls its thumbnails, and [crates/settings](crates/settings/) is
where every app but rLauncher, rPDF and rView finds its files and how it reads
its `config.toml`.

## Build and test

Rust is installed with the GNU host (`stable-x86_64-pc-windows-gnu`), because
this PC has no MSVC Build Tools. From the root:

```powershell
cargo test                               # every app
cargo test -p rlauncher                  # one app
cargo clippy --all-targets -- -D warnings
```

rPDF draws pages with PDFium, and rView plays videos with libmpv, libraries
that are downloaded rather than kept in git. Run `.\apps\rpdf\get-pdfium.ps1`
and `.\apps\rview\get-mpv.ps1` once before the first `cargo test`.

All the apps also run on Linux, built for Wayland and the Hyprland compositor.
There `./apps/rpdf/get-pdfium.sh` downloads PDFium, libmpv comes with the
system's mpv package, and a plain `cargo test` tests everything. rLauncher needs
Hyprland 0.57 or later, whose config and IPC are Lua; its README explains the
hotkeys and window rules it sets up.

To install or update an app, run its `install.ps1` on Windows, for example
`.\apps\rlauncher\install.ps1`, or its `install.sh` on Linux, for example
`./apps/rlauncher/install.sh`.

## Configs and keys

The apps' configs and the hotkeys that open them belong to the dotfiles repos,
not here: `D:\Projects\windows-dotfiles` on Windows and the linux-dotfiles repo
on Linux, where the Linux-only apps are configured. They link configs into place
and bind keys for every program on this PC.
