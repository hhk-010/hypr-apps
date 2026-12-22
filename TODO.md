# TODO

Ideas and planned work. Tick a task when it lands; delete it once it has been ticked for a while, since git keeps
the history.
`/work-through-todo` works through it from the top, one item at a time.

From December 2026 the work below is for Linux only, under Hyprland with Noctalia: new apps get no `install.ps1`,
and new features in the older apps need not work on Windows.

## rView: a viewer for images and videos

A new app beside rPDF, not a mode of it: almost all of rPDF (PDFium, outline, search, the page column) is about
PDFs, and video would make rPDF ship a second large native library. Name it by its job, e.g. `rView` in
`apps/rview`.

- [x] Move the code both viewers share into a crate under `crates/`: the Vim key state machine (`keys.rs`), the
      footer's key hints (`footer.rs`), the file dialog per system (`dialog/`) and the eframe/Wayland window setup.
      Point rPDF at it and keep its tests passing.
- [x] Images first, with the `image` crate: fit, zoom, pan, rotate, next and previous file in the folder.
- [x] Decode on one worker thread, as `document.rs` does in rPDF: requests in, replies out, generation numbers to
      drop stale replies, so a large image never freezes the window.
- [x] Video through libmpv's render API: play and pause, seek, volume, audio and subtitles.
- [x] `get-mpv.ps1` and `get-mpv.sh` that fetch a pinned libmpv, like `get-pdfium`. (On Linux it checks for the
      system's libmpv instead, which matches the system's FFmpeg and drivers.)
- [x] `install.ps1` and `install.sh`, registering "Open with" for image and video types.
- [x] README, a row in the root README's table, and an rView section in CLAUDE.md.
- [x] SVG and AVIF, which open in Zen until then. SVG through `resvg`, which rLauncher already draws its icons
      with; an SVG has no pixel size, so draw it again at each zoom instead of scaling one picture. AVIF through
      the `image` crate's `avif-native` feature, which needs the dav1d library from the system. Then add both types
      to `install.sh`, and point the dotfiles' `xdg-mime` lines for them at rView.

## rLauncher: keywords

Raycast's way, not Noctalia's `/power`: a keyword and a space search one place only, since `/` already means a
path search in rLauncher and starts every Linux path. Each keyword is also a row of its own, so typing `yout`
finds YouTube's and teaches its key. Configured as `[[keywords]]` in `config.toml`.

- [x] Keywords in the config, and web keywords (`url` with `{query}`): `gg` searches Google, `yt` YouTube.
      Typing a keyword and a space shows it as a chip in the search bar; Backspace on an empty query leaves it.
- [x] Scope keywords (`scope = "files"`, `"apps"` or `"commands"`), searching only that part of the catalog:
      `file` searches files only.
- [x] List keywords: a `list` command prints one item per line, run on a thread, and `run` opens the chosen one
      with `{item}`: `nvim` lists the git repositories under `~/Projects`, `tmux` the tmux sessions.
- [x] Power: Lock and Suspend commands beside Restart and Shut down, and `scope = "power"` with the battery's
      state on top: `power`.
- [x] `?` lists every keyword; README and CLAUDE.md.

## rTasks: Todoist in one window

Todoist is used through three things today: the Electron app as a popup (`SUPER + T`) on both systems, the
`todoist-edge` Noctalia panel (Luau) on Linux and `todoist-dropdown.ahk` on Windows. Todoist's own Quick Add
shortcut cannot reach the app on Wayland, so leader `n` works around it. One app replaces all three, with the keys
the panel already has. Name it `rTasks` in `apps/rtasks`. It is the GPUI experiment below.

- [x] Read the API token from Bitwarden through `bw serve`, as the panel does, never from a file; ask for the
      master password while the vault is locked, and start `bw serve` where nothing runs it.
- [x] Fetch with Todoist's sync API on a thread, as rPDF's document thread works: requests in, replies out, and a
      copy kept on disk so the window opens at once and shows the last state while offline.
- [x] Inbox, projects, labels and saved filters with their counts; `h` / `l` and `1`–`9` switch lists, `j` / `k`,
      `g` / `G`, `Ctrl+d` / `Ctrl+u` move, `x` ticks the task off, `r` refreshes, `/` searches every task by name,
      description, project, section and label.
- [x] Each task shows its project, section and due date (Today, Tomorrow, red when overdue, ↻ when it repeats);
      label chips add or remove a label.
- [x] Quick add: `a` in the window, and `rTasks --add`, its own small window (app id `rTasks-add`) that adds one
      task with Todoist's natural dates (`tomorrow 5pm #Dev @Review`) and closes.
- [x] One instance per home and hide to a `special:` workspace on Hyprland, with rLauncher's code moved into a crate
      under `crates/` now that a second app needs it. (A later start, `--task` too, hands over to the running copy,
      which shows its window; hiding stays the dotfiles' `popup()`, which already puts it on `special:tasks`.)
- [ ] Try it against the real Todoist and Bitwarden: the cloud sessions it was written in could not reach Todoist.
- [x] Move the window from egui to GPUI, as the experiment in Ideas.
- [ ] Click the lists, a task and its circle: the headless sway it was tested under has no pointer.
- [x] `install.ps1`, `install.sh`, README, a row in the root README and a section in CLAUDE.md.
- [x] Point the dotfiles' `SUPER + T` and leader `n` (`rTasks --add`, floating) at it, and drop the Todoist app and
      the panel.

## rDictate: voice typing

Linux types with the `dictate` script (`pw-record`, `whisper-cli`, `wtype`), which loads the model again on every
press. One resident program keeps the model in memory, so text arrives sooner after the key is released. Name it
`rDictate` in `apps/rdictate`.

- [x] Record from the default microphone with `cpal` while the push-to-talk key is held (Right Alt), at 16 kHz mono
      as Whisper wants.
- [x] Transcribe with `whisper-rs` (whisper.cpp), the model loaded once at start from the same
      `ggml-base.en.bin` the script uses, and a `get-model` script that fetches and checks it as `get-pdfium` does.
- [x] An initial prompt of expected words from the config, seeded with the medical terms of nvim's
      `medical.utf-8.spl`, for thesis work.
- [x] Type the text into the focused window through a Wayland virtual keyboard. Give the virtual keyboard's keymap
      a layout name and check whether that makes `noctalia-layout-resync` unnecessary. (Named after the real
      keyboard's layout, dictation no longer upsets the bar; the script stays for Noctalia's own paste keyboard.)
- [x] Start and stop through the running copy (`rDictate --start`, `--stop`, `--toggle`), so the dotfiles bind the
      key; a small cue on screen while recording.
- [x] `install.sh`, README, root README and CLAUDE.md; then drop the `dictate` script.

## rAgents: Claude Code's sessions and usage

The same logic is written several times: `claude-chime` (Node), `claude-tmux-state`, `claude.luau`, a
third-party Noctalia plugin for usage (leader `a u`) and `context-bar.mjs`. One program reads the hook events and
the limits, and the bar only shows its answer.

- [x] Take Claude Code's hook events (working, waiting, done, tool) through the running copy, keyed by session
      name, as `claude-session` names them.
- [x] Read the 5-hour and weekly usage, and write one state file Noctalia's `bar-extras` reads.
- [x] Play the done and waiting chimes, from the sounds the dotfiles already keep.
- [x] A popup listing sessions by project, waiting ones on top; Enter goes to the session's tmux window.
- [x] Replace the scripts and widgets above in the dotfiles, one at a time.

## rShelf: the vault's records

The vault keeps 565 anime records and the books, games and movies, browsed today through Obsidian Bases in the
Obsidian popup. A grid with Vim keys is quicker for the everyday changes.

- [x] Read the records' frontmatter from `03 Library/`, following the vault's `.claude/schema.md` exactly, and never
      touch a note's body.
- [x] A cover grid with Vim keys; filter by type and status, sort by score, date or title, `/` searches titles and
      aliases.
- [x] Change status and score, `+` for one more episode or chapter, with dates set as the schema says.
- [x] Anime: sync with AniList in Rust, as `anilist_sync.py` does, since AniList is their source.

## rLauncher: more keywords

Jobs too small for an app of their own.

- [x] A keyword that hands the typed text to a command: `spend 12k lunch` runs the vault's `expenses.py add`.
- [x] Check that rLauncher's sums cover the calculator popup (leader `a =`), then drop GNOME Calculator.

## rLauncher: Todoist and the Bitwarden vault

Searching tasks and passwords from the launcher saves opening an app for one quick look. Later, once rTasks
exists: its Todoist client and its `bw serve` code move into crates under `crates/`, and rLauncher uses them rather
than a second copy.

- [x] Bitwarden through `bw serve`: a `pw` keyword searches the vault's items by name, URL and username; Enter copies
      the password, other keys the username and the TOTP code. The copy is left out of the clipboard history and
      cleared after a while. While the vault is locked, the row asks for the master password and unlocks it.
- [x] Todoist: a `todo` keyword searches every task, with its project and due date; Enter ticks it off, another key
      opens it in rTasks. Typing a new task and a key adds it with Todoist's natural dates, as `rTasks --add` does.
- [x] Today's and overdue tasks as rows when `todo` is typed with nothing after it.
- [x] README and CLAUDE.md for both keywords.

## rServers: the media stack and the servers

The download stack and the servers were spread over the `media-stack` script (`status`, `check`, `start`, `stop`),
the bar's server icons (`servers.py`, `server.luau`) and each server's own web page. One popup shows them together
and runs the commands: `rServers` in `apps/rservers`.

- [x] One thread asks every server, as `servers.py` does and on its schedule: Tailscale through its CLI, Jellyfin's
      public info and its clients, Sunshine's stream port, Gluetun's control server for the tunnel, its address and
      forwarded port, qBittorrent's web API, and `/ping` for Sonarr, Radarr and Prowlarr.
- [x] A row per server with its state, and under qBittorrent the downloads with their progress and speed; the
      Sonarr and Radarr queues under theirs.
- [x] Sunshine's game streaming: whether its user unit is wanted and running, whether a stream is on now, its web
      page, and keys to start, stop and restart it.
- [x] Keys for `media-stack`'s commands (start, stop, restart, `check` that traffic really leaves through the VPN),
      run on a thread with their lines shown; Enter opens a server's web page as `open-server` does. Closing the
      window during a command waits for it, since `media-stack` writes into a pipe only rServers reads.
- [x] `rServers --status` prints `servers.py`'s line byte for byte, and the bar runs it; `servers.py` is gone.
- [x] `install.sh`, README, a row in the root README and a section in CLAUDE.md; leader `a d d` in the dotfiles.
- [ ] Try it on the PC: real Tailscale, Jellyfin, Sunshine, Gluetun, qBittorrent, Sonarr and Radarr, and
      `media-stack` itself under the wait on close. The cloud session it was written in had only stand-ins.

## rProjects: the projects and their git state

Projects were opened through `tmux-sessionizer` and `tmux-project`, and the bar's `repos.py` counted the ones with
work left. One popup lists every project with what git says about it: `rProjects` in `apps/rprojects`.

- [x] Every git repository `tmux-sessionizer` offers, with uncommitted, unpushed and behind counts, read on a pool of
      threads so a slow repository never holds the list.
- [x] Vim keys and `/` to search; Enter opens the project in tmux as `tmux-project open` does, `f` and `F` fetch.
- [x] Mark the projects that have a Claude Code session, from rAgents' state file, and `a` goes to its window.
- [x] `rProjects --status` prints `repos.py`'s JSON, and the bar runs it; `repos.py` is gone. `tmux-sessionizer`
      stays on leader `s ?` and tmux's `prefix f`, for zoxide's folders that are not repositories.
- [x] `install.sh`, README, root README and CLAUDE.md; leader `s /` in the dotfiles.
- [ ] Try it on the PC: Enter from the popup into the Code window, and a second start showing the running copy.

## rKeys: a sheet of every key

The Noctalia `keybinds` plugin and `hypr-keybind-index` listed Hyprland's binds. One searchable window lists those,
the leader keys and tmux's: `rKeys` in `apps/rkeys`.

- [x] Read the binds as `hypr-keybind-index` does, with their descriptions, and the leader table; tmux's from the
      running server (`list-keys -F`, or `-N` table by table) or the config.
- [x] Group by place (Hyprland, leader, tmux), Vim keys, `/` searching key and description, so "screenshot" is two
      keystrokes away (`/sc`).
- [x] Replace the `keybinds` plugin and `hypr-keybind-index`'s list mode (its `--keyboard` and `--focus` stay, for
      the keymap); `install.sh`, README, root README and CLAUDE.md.
- [ ] Try it on the PC against the real Hyprland's `j/binds` (it was tested on the bind files run under a stub).

## rWalls: the wallpaper picker

The forked `wallhaven` Noctalia plugin and its `crop_stream.py` picked and cropped wallpapers: `rWalls` in
`apps/rwalls` replaces them.

- [x] A grid like rShelf's, from `~/Pictures/Wallpapers` and from Wallhaven's search, thumbnails cached as rShelf's
      covers are.
- [x] Crop to the monitor's size as `crop_stream.py` does, then set the wallpaper through Noctalia.
- [x] Replace the plugin; `install.sh`, README, root README and CLAUDE.md. Copy the plugin's API key, if it had
      one, from `~/.local/state/noctalia/settings.toml` into `~/.config/rWalls/config.toml` by hand.
- [ ] Try it on the PC: the real wallhaven.cc (unreachable from the cloud session), `noctalia msg wallpaper-set`,
      rotated monitors, and the speed of a release build on a 5K picture.

## The GPUI apps

- [x] Move the status line, hints and GPUI key reader the five GPUI apps had copied into `crates/viewer`'s `gpui`
      feature.
- [ ] Clicks in all five: the headless sway they were tested under has no pointer.
- [ ] Perhaps also share `instance.rs` (rTasks, rServers, rProjects) and the FNV-1a cover cache (rShelf, rWalls).

## Later: system updates in a window

`system-update` runs yay, then lists the `.pacnew` files and says whether to reboot. A window could show what will
be updated before it runs, but sudo and yay's questions make it fiddly, so it may stay a script. Decide after the
apps above.

## Ideas

- GPUI (Zed's UI framework) is being tried on rTasks (gpui 0.3, December 2026). It needs Rust 1.100 and a GPU
  (Vulkan). It looks more finished without styling work (crisp text, soft shadows, rounded corners), and it animates
  elements inside the window with a duration and an easing curve, where egui eases only single values. Hyprland's
  own animations, the slides and fades of every window, are the compositor's and come whatever the toolkit.
- So the new popups above (rServers, rProjects, rKeys, rWalls) are written in GPUI, perhaps with the bezier curves of
  the Hyprland config so the two feel alike. rAgents and rShelf, being small, could follow. rPDF and rView stay on
  egui, which suits drawing pages and pictures and is lighter; rLauncher moves last if at all, since it has the
  most window workarounds.
