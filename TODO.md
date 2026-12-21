# TODO

Ideas and planned work. Tick a task when it lands; delete it once it has been ticked for a while, since git keeps
the history.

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
- [ ] SVG and AVIF, which open in Zen until then. SVG through `resvg`, which rLauncher already draws its icons
      with; an SVG has no pixel size, so draw it again at each zoom instead of scaling one picture. AVIF through
      the `image` crate's `avif-native` feature, which needs the dav1d library: check that it builds with the GNU
      toolchain on Windows and that Linux has it from the system. Then add both types to `install.sh` and
      `install.ps1`, and point the dotfiles' `xdg-mime` lines for them at rView.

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
- [ ] One instance per home and hide to a `special:` workspace on Hyprland, with rLauncher's code moved into a crate
      under `crates/` now that a second app needs it. Not needed while the dotfiles' `popup()` shows and hides the
      window by its class, as it does rPDF's.
- [ ] Try it against the real Todoist and Bitwarden: the cloud sessions it was written in could not reach Todoist.
- [x] Move the window from egui to GPUI, as the experiment in Ideas.
- [ ] Run the GPUI build on Windows: it builds and passes clippy for `x86_64-pc-windows-gnu` from Linux, but has
      not been started there. Check that `windres` is found, the window is sharp at 150%, and typing works.
- [ ] Click the lists, a task and its circle: the headless sway it was tested under has no pointer.
- [x] `install.ps1`, `install.sh`, README, a row in the root README and a section in CLAUDE.md.
- [x] Point the dotfiles' `SUPER + T` and leader `n` (`rTasks --add`, floating) at it, and drop the Todoist app and
      the panel.

## rDictate: voice typing

Windows types with WisprFlow, a cloud subscription; Linux with the `dictate` script (`pw-record`, `whisper-cli`,
`wtype`), which loads the model again on every press. One resident program keeps the model in memory, so text
arrives sooner after the key is released, and works the same on both systems. Name it `rDictate` in
`apps/rdictate`.

- [ ] Record from the default microphone with `cpal` while the push-to-talk key is held (Right Alt), at 16 kHz mono
      as Whisper wants.
- [ ] Transcribe with `whisper-rs` (whisper.cpp), the model loaded once at start from the same
      `ggml-base.en.bin` the script uses, and a `get-model` script that fetches and checks it as `get-pdfium` does.
- [ ] An initial prompt of expected words from the config, seeded with the medical terms of nvim's
      `medical.utf-8.spl`, for thesis work.
- [ ] Type the text into the focused window: SendInput on Windows, a Wayland virtual keyboard on Linux. Give the
      virtual keyboard's keymap a layout name and check whether that makes `noctalia-layout-resync` unnecessary.
- [ ] Start and stop through the running copy (`rDictate --start`, `--stop`, `--toggle`), so the dotfiles bind the
      key on each system; a small cue on screen while recording.
- [ ] `install.ps1`, `install.sh`, README, root README and CLAUDE.md; then drop WisprFlow and the `dictate` script.

## rAgents: Claude Code's sessions and usage

The same logic is written many times: `claude-chime` (Node), `claude-tmux-state` and `claude.luau` on Linux, a
third-party Noctalia plugin for usage (leader `a u`), `claude-state.mjs`, `claude-usage.js`, `claude-activity.js`
and `claude-panel.js` in Zebar on Windows, and `context-bar.mjs` in both dotfiles repos. One program reads the
hook events and the limits, and the bars only show its answer.

- [ ] Take Claude Code's hook events (working, waiting, done, tool) through the running copy, keyed by session
      name, as `claude-session` names them.
- [ ] Read the 5-hour and weekly usage, and write one state file both bars read: Noctalia's `bar-extras` and
      Zebar.
- [ ] Play the done and waiting chimes, from the sounds both dotfiles repos already keep.
- [ ] A popup listing sessions by project, waiting ones on top; Enter goes to the session's tmux window (herdr on
      Windows).
- [ ] Replace the scripts and widgets above in both dotfiles repos, one at a time.

## rBar: a status bar for Windows

Zebar 3.3.1 crashes when a USB audio device changes, so `zebar-watchdog.ahk` relaunches it, and its widgets are HTML
and JS fed by PowerShell scripts that poll. Windows only, since Noctalia stays the shell on Linux, which breaks the
rule that every app runs on both: build it only if the crashes keep coming.

- [ ] Workspaces from GlazeWM's IPC, the focused app, clock and calendar, media, audio, battery.
- [ ] The widgets of `glzr/zebar`: repos with unpushed work, the media servers, Claude (from rAgents), pomodoro,
      keep awake and do not disturb.
- [ ] The three bar styles and the desktop theme's colours.

## rShelf: the vault's records

The vault keeps 565 anime records and the books, games and movies, browsed today through Obsidian Bases in the
Obsidian popup. A grid with Vim keys is quicker for the everyday changes.

- [ ] Read the records' frontmatter from `03 Library/`, following the vault's `.claude/schema.md` exactly, and never
      touch a note's body.
- [ ] A cover grid with Vim keys; filter by type and status, sort by score, date or title, `/` searches titles and
      aliases.
- [ ] Change status and score, `+` for one more episode or chapter, with dates set as the schema says.
- [ ] Anime: sync with AniList in Rust, as `anilist_sync.py` does, since AniList is their source.

## rLauncher: more keywords

Jobs too small for an app of their own.

- [ ] A keyword that hands the typed text to a command: `spend 12k lunch` runs the vault's `expenses.py add`.
- [ ] Check that rLauncher's sums cover the calculator popup (leader `a =`), then drop GNOME Calculator.

## rLauncher: Todoist and the Bitwarden vault, later

Searching tasks and passwords from the launcher saves opening an app for one quick look. Later, once rTasks
exists: its Todoist client and its `bw serve` code move into crates under `crates/`, and rLauncher uses them rather
than a second copy.

- [ ] Bitwarden through `bw serve`: a `pw` keyword searches the vault's items by name, URL and username; Enter copies
      the password, other keys the username and the TOTP code. The copy is left out of the clipboard history and
      cleared after a while. While the vault is locked, the row asks for the master password and unlocks it.
- [ ] Todoist: a `todo` keyword searches every task, with its project and due date; Enter ticks it off, another key
      opens it in rTasks. Typing a new task and a key adds it with Todoist's natural dates, as `rTasks --add` does.
- [ ] Today's and overdue tasks as rows when `todo` is typed with nothing after it.
- [ ] README and CLAUDE.md for both keywords.

## Ideas

- GPUI (Zed's UI framework) is being tried on rTasks (gpui 0.3, December 2026). It builds with the GNU toolchain
  for Windows, given MinGW's `windres`, but needs Rust 1.100 and a GPU (Vulkan on Linux). After living with it,
  decide whether rLauncher, rPDF or rView should follow; until then they stay on egui.
