# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

Small programs in Rust for Windows and for Linux under Hyprland on Wayland (with the Noctalia shell), each
replacing an app that does too much and built for this one PC. It is one Cargo workspace: every folder in `apps/`
is a program with its own `Cargo.toml`, `README.md`, `install.sh` and tests (and `install.ps1` for the four older
apps). From December 2026 new work is for Linux only: a new app gets no `install.ps1` and no Windows code, and a
new feature in an older app need not work on Windows, though it must not break that app's Windows build. The release profile lives only in the root `Cargo.toml`, because Cargo reads profiles from the
workspace root. Code shared by two apps goes into a crate under `crates/` once a second app needs it, not before.

Configs and the hotkeys that open the apps belong to the dotfiles repo (`D:\Projects\windows-dotfiles`), not here.

Apps are named `r` (for Rust) plus what they do: `rLauncher` (replaces Raycast), `rPDF` (replaces MuPDF),
`rView` (replaces an image viewer and mpv for watching), `rTasks` (replaces Todoist's app), `rShelf` (replaces
browsing the vault's records in Obsidian Bases), `rAgents` (replaces the dotfiles' Claude Code hook scripts and a
usage plugin), `rDictate` (replaces the dotfiles' `dictate` script), `rServers` (replaces `media-stack status` and the bar's
`servers.py`), `rProjects` (replaces `tmux-sessionizer` and the bar's `repos.py`), `rKeys` (replaces the Noctalia
keybinds plugin), `rWalls` (replaces the forked Noctalia wallhaven plugin). The `[[bin]]` name keeps that spelling; the folder
`apps/<name>` and the package are lowercase. Name a new app by its job, never after the app it replaces.

## Commands

The toolchain is `stable-x86_64-pc-windows-gnu`, because this PC has no MSVC Build Tools. Edition 2024; rustfmt
uses `max_width = 120`. rTasks' GPUI needs Rust 1.100 or newer (1.97 fails on an unstable `trim_prefix`), and on
Windows MinGW's `windres` on `PATH` for its manifest.

```powershell
cargo test                                      # every app: unit tests and program tests
cargo test -p rlauncher                         # one app
cargo test -p rlauncher calculator::            # tests whose path contains a filter
cargo test -p rlauncher --test program          # only the tests that run the built exe
cargo test -- --ignored --test-threads=1        # real clipboard and on-screen window; run on purpose
cargo clippy --all-targets -- -D warnings       # must pass
cargo fmt
.\apps\rlauncher\install.ps1                    # build release, install, restart the installed copy
.\apps\rpdf\get-pdfium.ps1                      # once: rPDF's tests and debug builds load PDFium from apps\rpdf\pdfium
.\apps\rpdf\install.ps1                         # build release, copy rPDF.exe + pdfium.dll, register "Open with"
cargo run -p rpdf -- some.pdf
./apps/rpdf/get-pdfium.sh                       # Linux: PDFium into apps/rpdf/pdfium
./apps/rpdf/install.sh                          # Linux: install to ~/.local, add a desktop entry
./apps/rlauncher/install.sh                     # Linux: build release, install to ~/.local, restart it
.\apps\rview\get-mpv.ps1                         # once: rView's video tests and debug builds load apps\rview\mpv
.\apps\rview\install.ps1                         # build release, copy rView.exe + libmpv-2.dll, register "Open with"
./apps/rview/install.sh                         # Linux: install to ~/.local (libmpv comes from the system's mpv)
.\apps\rtasks\install.ps1                        # build release, copy rTasks.exe, Start Menu shortcuts
./apps/rtasks/install.sh                        # Linux: install to ~/.local, desktop entries for rTasks and New task
RTASKS_HOME=/tmp/rtasks cargo run -p rtasks     # a copy with its own config and cache; --add for the add window
./apps/rshelf/install.sh                        # Linux: install to ~/.local, a desktop entry
RSHELF_HOME=/tmp/rshelf cargo run -p rshelf     # a copy with its own config and covers
./apps/ragents/install.sh                       # Linux: install to ~/.local, stop the running copy
RAGENTS_HOME=/tmp/ragents cargo run -p ragents  # a copy with its own config, state file and running copy
./apps/rdictate/install.sh                      # Linux: install to ~/.local, fetch the model, stop the running copy
RDICTATE_HOME=/tmp/rdictate cargo run -p rdictate -- --toggle   # a copy with its own config and running copy
./apps/rservers/install.sh                      # Linux: install to ~/.local, a desktop entry (same for rprojects, rkeys, rwalls)
RSERVERS_HOME=/tmp/rservers cargo run -p rservers   # a copy with its own config and running copy; --status for the bar
RPROJECTS_HOME=/tmp/rprojects cargo run -p rprojects
RKEYS_HOME=/tmp/rkeys cargo run -p rkeys
RWALLS_HOME=/tmp/rwalls cargo run -p rwalls -- --wallhaven
cargo clippy -p rlauncher --all-targets --target x86_64-pc-windows-gnu -- -D warnings   # check Windows from Linux
```

On Linux the toolchain is the host's. rLauncher's program tests skip their bodies without `WAYLAND_DISPLAY`;
they and the ignored clipboard test (which needs `wl-copy`) run under any wlroots compositor, a headless sway
included. Hyprland itself cannot be faked, so the IPC is tested against `hyprland::fake::FakeHyprland` (`crates/hyprland`,
feature `fake`).

Without `apps\rpdf\pdfium\pdfium.dll` (`libpdfium.so` on Linux) the rPDF document tests fail with "run
get-pdfium.ps1" (or `.sh`). PDFium is pinned in three places that must move together: `$Build` and `$Sha256` in
`get-pdfium.ps1`, `build` and `sha256` in `get-pdfium.sh`, and the `pdfium_<build>` feature of `pdfium-render` in
`apps/rpdf/Cargo.toml`.

The installed rLauncher is normally running (`%LOCALAPPDATA%\Programs\rLauncher\rLauncher.exe`). To run a
development build beside it, set `RLAUNCHER_HOME` to a scratch folder: that moves config, data and log there
and gives the copy its own identity, so it neither reads the real files nor hands over to the real instance.
The ignored tests replace the clipboard contents, and the clipboard one adds entries to the real copy's history.

## rLauncher architecture

`apps/rlauncher/README.md` has a file-by-file table and the window quirks (tool window, starts off screen,
resizes a frame late, clipboard read 150 ms after a change). Read it before changing `src/ui/` or `src/win.rs`.
The parts that span several files:

- **One instance per home.** `main.rs` turns the flags into a `Request`. If `hotkey::is_running()` finds the
  hidden message window titled `rLauncherMessages:<instance id>` (id from `paths::instance_id()`), the new
  process posts a `WM_APP_*` message to it and exits. Otherwise it starts the window. A second start and a
  global hotkey both end up in the same `toggle` on the hotkey thread.
- **Threads talk to the window only through `UiEvent`.** The hotkey listener, indexer, clipboard watcher and
  icon loader each hold a `UiSender` (`events.rs`), which sends and also wakes egui. `RLauncherApp::logic` in
  `ui/app.rs` drains the events; it runs while the window is hidden, whereas `ui` returns early then.
  `ui/app.rs` owns all state and the two views, `LauncherView` and `HistoryView`, which match the two `Mode`s.
- **`environment::start_fresh()` must run before any thread starts.** It replaces the inherited environment
  with a fresh sign-in one, keeping only `RLAUNCHER_HOME`, so anything launched does not inherit a terminal's
  variables.
- **All file locations come from `paths.rs`.** Never build `%APPDATA%` or `%LOCALAPPDATA%` paths elsewhere,
  or `RLAUNCHER_HOME` stops isolating a copy.
- **Config never stops the program.** `config.default.toml` is compiled in with `include_str!` and written on
  the first run. A unit test checks it matches `Config::default()`, so a new option needs the struct field, its
  default and a commented entry in that file. A broken file falls back to defaults and shows a banner. The file
  is re-read when the window opens if its mtime changed; `apply_config_changes` pushes each changed section to
  the service that uses it, so a new option must be wired in there to apply without a restart.
- **Clipboard history** is `history.json` plus an `images/` folder under the data dir. It is held in an
  `Arc<Mutex<ClipboardStore>>` shared by the watcher thread and the window.
- **Win32 calls live in `win.rs`.** Window handles cross threads as plain `isize`.
- **Windows and Hyprland.** A module that differs per system is a facade `foo.rs` holding the shared code, with
  `foo/win32.rs` and `foo/linux.rs` behind `cfg` and re-exported (never `foo/windows.rs`, which clashes with the
  `windows` crate). The clipboard's Linux side is `clipboard/wayland/`, through wlr-data-control. `ui/` calls
  only `window.rs`, never `win.rs` or the `hyprland` crate. On Linux every window and key action is a request on
  Hyprland's Lua IPC socket (`crates/hyprland`, shared with rTasks, the GPUI popups, rAgents and rDictate): the window finds its own address in `j/clients` by pid, hides by
  moving to the special workspace `special:rlauncher`, and is shown by the hotkey thread itself
  (`window::bring_forward`), because eframe runs `logic` for a hidden Wayland window only every 250 ms. Hotkeys
  are `hl.bind` calls that run `rLauncher --launcher`, which reaches the running copy through a Unix socket in
  `$XDG_RUNTIME_DIR`; Hyprland drops them on a config reload, so `configreloaded` on the event socket binds
  them again. Hyprland keeps duplicate binds, so each bind's description names its copy (`hotkey::linux::owner`):
  a copy replaces its own earlier binds, leaves keys bound by anything else alone, and one with its own
  `RLAUNCHER_HOME` unbinds on Quit. Linux's defaults are `config.default.linux.toml`.
- **Keywords** (`keywords.rs`) are `[[keywords]]` in the config: a key and a space start one, which
  `LauncherView` keeps beside the query and shows as a chip; Backspace on an empty query leaves it. A keyword
  has a `url` (one site), a `scope` (`Searcher::search_in` over part of the `Catalog`, or `power`, which puts
  `battery.rs`'s rows above the power commands), or a `list` and a `run`: the list command runs on a thread
  and its lines come back as `UiEvent::Listed` with a number, so an older list's late answer is dropped. A
  `run` alone is a hand keyword: the typed text is one `ItemKind::Hand` row, Enter runs it on a thread
  (`keywords::hand_over`) and `UiEvent::HandedOver` brings back the last line printed, shown in the calm
  `told` message, or stderr as a warning. Each keyword is also a `Keyword` row in the catalog, and `?` lists
  them all.
- **`pw` and `todo`** are the scopes `passwords` and `tasks` (Linux). One thread (`accounts.rs`) does every
  call to `bw serve` and Todoist, through `crates/bitwarden` and `crates/todoist`, and answers as
  `UiEvent::Accounts`; it holds the Todoist token in memory only and reads it again once on a 401 or 403.
  `LauncherView` keeps the rows and an `AccountState`: while the vault is locked the search bar is masked, Enter
  goes to `/unlock` and every other Enter is blocked, so the password can never reach a web search. A copied
  secret goes through `clipboard::write_secret`, which marks it private (the watcher then skips it) and takes
  it off the clipboard after `clear_after_seconds` if it is still the current selection.
- **Colours follow the system** unless `theme.follow_system` is off. `system_theme::read` runs at start and on
  a thread each time the window opens, and its answer arrives as `UiEvent::SystemTheme`;
  `system_theme::colours` decides between it and the config. Noctalia publishes no palette file, so rLauncher
  ships a template (`noctalia/rlauncher.toml`) that Noctalia renders into `system-colours.toml` beside the
  config; its keys are `config::Colours`, so a new colour needs a line in the template too.

## rPDF architecture

- **One thread owns PDFium and the document** (`document.rs`). The window sends `Request`s (`Open`, `Draw`,
  `Search`) and drains `Reply`s each frame; the thread wakes egui after each reply. Between every unit of work
  (one page drawn, one page searched) it takes in all waiting requests, and a `Draw` replaces the queue, so it
  only ever draws what is on screen now. PDFium is loaded once per process into a `static` and shared
  (`thread_safe` feature), because `pdfium-render` binds the library globally and tests run in parallel.
- **Generations.** Every `Open`, reloads included, gets a new generation number; replies carry it and the window
  drops stale ones. A cached picture is reused only if its generation and its `Picture` key (page, pixel size,
  rotation, dark) both match.
- **`layout.rs`, `keys.rs`, `found.rs`, `outline.rs` and `footer.rs` are pure** and hold the logic worth testing: page
  positions per zoom and rotation, the Vim key state machine (counts, `g` `[` `]` prefixes, the `/` `?` `:`
  line), match navigation, heading moves plus the contents panel's folding, and which key hints
  the footer shows (add a hint there when a key is added). `outline.rs` never sees the
  layout: `app.rs` passes each heading's y in the column (`heading_places`), and the heading last jumped to
  while the window has not moved, because near the end the window cannot bring a heading to its top.
  `app.rs` is the glue: it turns egui events into `keys::Key`, applies `Action`s to the scroll offset, paints.
  Typed characters arrive as `Event::Text`; only named keys and Ctrl+letters come from `Event::Key`.
- **Search areas** are fractions of the upright page from its top-left; `Rotation::turn_area` and
  `layout::area_on` place them on a turned, zoomed page.
- **Windows and Linux.** Only the dialogs differ per system, and they live in `crates/viewer`: `dialog/win32.rs`
  calls Win32, `dialog/linux.rs` asks the desktop portal through `rfd` and notifies through `notify-send`. On
  Linux rPDF is built for Wayland only, for Hyprland with the Noctalia shell. Everything else, `LIBRARY` in
  `document.rs` aside, is shared, so keep system calls in the crate's `dialog/` and check Windows from Linux with
  `cargo clippy -p rpdf -p viewer --all-targets --target x86_64-pc-windows-gnu`.
- **Testing the real window:** `apps/rpdf/tests/manual/keys.ps1` posts keys to rPDF's window (not the focused
  one) and saves screenshots. Posted characters ride on an `F24` key-down because winit ignores a `WM_CHAR`
  that does not follow a key-down, and a real key's own translated character would be typed twice.

## rView architecture

- **One file at a time, from a folder.** `folder.rs` lists the pictures and videos beside the opened file in
  natural order; `n` and `p` move through it. `Kind::of_chosen` decides picture or video: a file opened on purpose
  with an unknown extension goes to mpv. `PICTURES` and `VIDEOS` must match `$Extensions` in `install.ps1` (a test
  checks, skipping the Linux-only `LINUX_ONLY`) and the MIME types in `install.sh` (a test checks a few).
- **Pictures** decode on the loader thread (`loader.rs`), as rPDF's document thread: the window sends the list it
  wants (current first, then neighbours) and a newer list replaces the queue; replies carry a generation that `R`
  bumps. `view.rs` is pure: zoom, turn, offset; a `Zoom::Scale` counts screen pixels per picture pixel, so 1 is
  one to one whatever the display scale.
- **SVGs** (resvg) have no pixels, so `Viewer::vector_redraw` asks the loader to draw one again at the size on
  screen (`Request::redraw`, served before the queue) when the zoom or window changes it by a twentieth.
  `Picture::size` stays the SVG's own size, so zoom and fit treat it like any picture. AVIF uses dav1d from the
  system through `image`'s `avif-native`, a Linux-only dependency.
- **Videos** go through libmpv's render API (`video.rs`). libmpv is loaded with `libloading` (`video/mpv.rs`
  mirrors the C headers by hand), so builds and picture tests need no libmpv. mpv draws into an FBO rView owns,
  and a `PaintCallback` blits it into the view; `BLOCK_FOR_TARGET_TIME` is off so mpv never stalls the window.
  The render context must exist before the first `loadfile`, and is created on the window's thread because
  eframe keeps a single window's GL context current there; `on_exit` frees the FBO while GL is current.
  `video/linux.rs` finds GL functions through EGL and passes the Wayland display for hardware decoding;
  `video/win32.rs` uses WGL with opengl32.dll's fallback. Video tests use `av://lavfi:testsrc` with `vo=null`.
- **Testing the real window on Linux** works under a headless sway (`WLR_BACKENDS=headless`) with `grim` for
  screenshots and `wtype` for keys. Send each batch of keys from one `wtype` process: each one brings its own
  keymap and the window can read later ones with the wrong one. With no GPU, libva crashes inside mpv's
  hardware-decoding setup (mpv itself crashes the same way), and llvmpipe draws mpv's default scaler black;
  only for such a test, set `gpu-hwdec-interop=no` and `scale=bilinear`, `dither=no`, `opengl-pbo=no`.

## rTasks architecture

- **Drawn with GPUI** (Zed's UI framework, gpui 0.3), the one app here not on egui, as a try of it. `app.rs`'s
  `TaskWindow` is a GPUI entity whose `render` builds the view from its state each frame; the task list is a
  `uniform_list` of 48-pixel rows. The platform comes from `gpui_platform_linux` (Wayland only) or
  `gpui_platform_windows` (Direct3D 11) named directly, because `gpui_platform` also pulls in its web platform,
  whose pinned `unicode-properties` clashes with egui's in the one lockfile. It takes only `viewer`'s egui-free
  parts (`default-features = false`).
- **One thread does every network call** (`worker.rs`), as rPDF's document thread: the window sends `Request`s
  (`Load`, `Close`, `SetLabels`, `Add`, `Unlock`) and takes `Reply`s whenever the worker wakes it: the worker's
  wake sends on an `async-channel` that a task spawned on the window awaits. A load answers in steps,
  `Resources`, `Tasks`, a `Filter` per saved filter, then `Loaded`, so the lists show before the tasks. Loads
  waiting in the queue collapse into one. The thread holds the API token in memory and nowhere else, and reads
  it again once when Todoist answers 401 or 403.
- **The token comes from Bitwarden through `bw serve`** (`crates/bitwarden`, shared with rLauncher) on `127.0.0.1:<port>`, not from a file.
  rTasks starts `bw serve` only when nothing answers on the port (Noctalia's Bitwarden plugin runs it on Linux),
  and a locked vault opens the master-password line, sent to `/unlock`. `bw serve` answers failures with a 400
  and a JSON reason, so its agent has `http_status_as_error(false)`.
- **Todoist's API v1** (`crates/todoist`, shared with rLauncher): `POST /sync` for projects, sections, labels and filters, `GET /tasks` and
  `GET /tasks/filter` a page of 200 at a time with `next_cursor`, `POST /tasks/{id}/close`, `POST /tasks/{id}`
  for labels and `POST /tasks/quick` for quick add. The `todoist-edge` Noctalia panel in the linux-dotfiles repo
  made the same calls first.
- **`board.rs`, `keys.rs` and `footer.rs` are pure**: the lists and their order, a project's tasks by section with
  subtasks under their parent, search, a task's place and due date; the keys (a digit jumps to a list, so there
  are no counts; `t` waits for a label's number; `viewer::gpui::input_of` sorts GPUI's `Keystroke`s into keys,
  typed text and paste); and the hints. `app.rs` is the glue and paints.
- **HTTPS is rustls on ring**, installed as the process default in `main.rs`, because ureq's default provider,
  aws-lc-rs, needs CMake and NASM on Windows. Roots are webpki-roots.
- **Show and hide are the dotfiles'**: the main window's app id is `rTasks` and `popup()` toggles it as it does
  rPDF. On Linux one copy runs per home (`instance.rs`): a later start, `--task` included, sends `show` or
  `task <id>` through `resident::popup` (`crates/resident`, feature `popup`, shared with the other popups) and exits,
  and the running copy's socket thread shows the window with `hyprland::Hyprland::show_window_of` (a hidden window
  gets no frames, so GPUI could not) before handing the `Call` to the window over an `async-channel`; `--add` opens its own window, app id `rTasks-add`, that adds one task and closes. `cache.json` (the last
  full load) gives a fresh start something to show.
- **Testing:** `crates/fake-server` is a canned HTTP server standing in for Todoist and `bw serve` in unit tests. The
  real window runs under a headless sway like rView's, with Mesa's software Vulkan (`mesa-vulkan-drivers`,
  lavapipe) where there is no GPU, since GPUI draws through Vulkan; with no `bw` it shows the cache and says `bw`
  is missing. sway's headless seat has no pointer, so clicks cannot be tested there.

## rShelf architecture

- **The vault's records, its rules.** rShelf (Linux only) shows the notes in `03 Library/` of the vault and follows
  its `.claude/schema.md`. `frontmatter.rs` is `records.py` in Rust, quoting and all: `merge` replaces only the
  changed keys where they stand (books, games, movies, whose fields are hhk's), `compose` writes the sync's owned
  fields first and keeps the rest (anime). The body after the frontmatter is never touched. The ignored test
  `the_vaults_anime_notes_are_written_back_byte_for_byte` checks this against the real vault; run it after a change
  to `frontmatter.rs`.
- **AniList is the anime's source**, so an anime's change goes to AniList (`SaveMediaListEntry`, the token from
  Bitwarden via `crates/bitwarden`, in memory only) on the worker thread (`worker.rs`), and the note is written from
  AniList's answer. The card shows the change at once (`saving`) and is read again from disk when AniList answers
  or refuses. `anilist::sync` is `anilist_sync.py`: matched on `anilist_id`, nothing renamed or deleted, planning
  skipped. A locked vault opens the masked master-password line, and Escape there sends `Request::Forget`.
- **`edit.rs`, `shelf.rs`, `keys.rs` and `footer.rs` are pure**: what a change sets (dates filled, never cleared;
  a finished rewatch counts a `repeat`), filters, sorts and grid moves, the keys, the hints. `app.rs` is the glue
  and paints; a line (`/`, `:`, `s`) opens at once so the keys after it in the same frame are typed into it.
- **Covers** come through `covers.rs`, a thread like rView's loader: the window sends the covers on screen first, a
  newer list replaces the queue, and each is cached under the FNV-1a hash of its address in `~/.cache/rShelf/covers` through `crates/picture-cache`
  (shared with rWalls' thumbnails), which keeps only what decodes and clears out covers not shown for 60 days.

## rAgents architecture

- **Two halves.** `rAgents --hook` and `--status-line` are short-lived: each sends one JSON message
  (`client::Message`) on `$XDG_RUNTIME_DIR/rAgents.sock` and exits, and nothing comes back. The first to find no
  running copy starts `rAgents --serve` in its own process group; a lock beside the socket keeps a second from
  starting. The socket, the lock and the starting are `crates/resident`, shared with rDictate and the GPUI apps. The running copy (`server.rs`) takes the messages in the order they came, and each change sets the tmux
  mark (`tmux.rs`) and plays a chime through the `Effects` trait, which the tests replace with a recorder.
- **`sessions.rs` and `board.rs` are pure.** `sessions.rs` is claude-chime's rules (a late `PostToolUse` doesn't
  restart a finished turn, another agent's tool doesn't clear an open question, `PermissionRequest` only notes the
  asker); sessions are keyed by name (`titles.rs` reads the transcript's last `customTitle`, then only what was
  added), so the session `/clear` starts takes the old one's row. `board.rs` is the state file, and decides every
  time-based rule, so Noctalia's `claude.luau` does no sums.
- **Usage comes from the status line**: Claude Code's statusLine input carries `rate_limits.five_hour` and
  `seven_day` (`used_percentage`, `resets_at` in Unix seconds) for subscribers. `--status-line` writes its input
  back out, so it sits in front of `context-bar.mjs` in a pipe.
- **The popup** (`app.rs`) reads the state file twice a second and asks the running copy only to forget a session.
  Enter selects the pane in tmux, runs the config's `open` (`tmux-project open`), and focuses the terminal through
  Hyprland's socket (`crates/hyprland`).
- **Linux only**: on other systems it builds as a stub, and its dependencies are `cfg(unix)`, so the workspace still
  builds for Windows.

## rDictate architecture

- **A running copy holds the model.** `--start`, `--stop`, `--toggle` and `--cancel` send one word on
  `$XDG_RUNTIME_DIR/rDictate.sock` through `crates/resident` (only `--start` and `--toggle` start a copy), taking
  turns on a `.press` lock so a quick tap's stop never passes its start. In the copy (`server.rs`) the main thread
  owns the cpal recording (`cpal::Stream` is not `Send`) and `Dictation` decides what each press does; a second
  thread owns Whisper (`transcribe.rs`, whisper-rs) and the typing, takes `Job`s in order and runs `work`. The model
  loads on that thread at start. The `System` and `Scribe` traits are what the tests replace.
- **Pure parts**: `audio.rs` (mono, resampling to 16 kHz, tap or silence or speech), `text.rs` (Whisper's sound
  notes dropped), `keymap.rs`, `layout.rs`'s parsing, `wav.rs`.
- **Typing** is zwp_virtual_keyboard_v1 (`keyboard.rs`), connected afresh for each text. `keymap.rs` gives each
  character its own key, at most 200 per keymap (X11 programs stop at key 255), and names the layout after the real
  keyboard's (`j/devices` on Hyprland's socket), so Noctalia's bar does not show "--". An empty `modifiers` is sent after each
  keymap: without it the compositor hands the program the keymap only with the first key, which is then lost. A
  30 ms pause before the first key covers a seat that had no keyboard (headless sway): the program sets its own up
  only once the virtual one appears, and lost a first letter in two of ten typings without it.
- **whisper.cpp is built from source** by whisper-rs-sys, which needs CMake and libclang. `get-model.sh` fetches
  `ggml-base.en.bin` with its hash, the one the dotfiles' install.sh used to fetch.
- **Testing the real thing**: the typing under a headless sway with foot running `cat > file` (`--type`); the
  microphone through PipeWire, with WirePlumber and a `pw-loopback` virtual source fed by `pw-play`, for the
  ignored test and a `--start`/`--stop` run.

## The GPUI popups: rServers, rProjects, rKeys, rWalls

Linux-only popups drawn with GPUI as rTasks is, built side by side in December 2026. Each is shown and hidden by the
dotfiles' `popup()` by its app id (the bin name), takes its status line, hints and key reader from `viewer::gpui`,
keeps its logic in pure modules (`board.rs` or `sheet.rs`, `keys.rs`, `footer.rs`) with `app.rs` as glue, and does
every network call and process on a thread. A later start of any of the four hands over to the running copy
through `resident::popup`, as rTasks' does, and the `Resident` it returns is held while the window is open. Their real windows are tested as rTasks' are: a headless sway of the
test's own, Mesa's lavapipe for Vulkan, `grim` and one `wtype` per batch of keys.

- **rServers** (`apps/rservers`): `servers.rs` asks every server rule for rule as the dotfiles' `servers.py` (Tailscale's
  CLI, Jellyfin and its clients, Sunshine's game-stream port and its user unit, Gluetun's control server,
  qBittorrent's web API, `/ping` and the queues of Sonarr and Radarr, whose API keys come from their `config.xml`).
  `rServers --status` prints `servers.py`'s line byte for byte (`status.rs` writes as Python's `json.dumps`), so the
  bar runs it; a test pins it and an ignored one runs `servers.py` beside it. Keys run `media-stack` and Sunshine's
  unit commands on a thread (`jobs.rs`, `worker.rs`), showing their lines; closing the window during one gives up the
  socket and waits for it to finish, since `media-stack` writes into a pipe only rServers reads. One copy per home.
- **rProjects** (`apps/rprojects`): the repositories `tmux-sessionizer` offers (`projects.rs`), each read through the
  git CLI on a pool of threads (`pool.rs`, `git.rs`) with a time limit, `--no-optional-locks` and
  `GIT_TERMINAL_PROMPT=0`; reads carry generations and a newer one replaces an older. Enter runs `tmux-project open`;
  `agents.rs` reads rAgents' state file for the sessions per project. `rProjects --status` is `repos.py`'s JSON. One
  copy per home. Tests make real repositories with a bare remote.
- **rKeys** (`apps/rkeys`): `loader.rs` reads Hyprland's `j/binds`, the bind files' `-- N. Name` headings and the leader
  submaps (`hypr.rs`, as `hypr-keybind-index`'s list mode), and tmux's noted keys from the running server
  (`list-keys -F`, else `-N` table by table) or the config (`tmux.rs`); `merge.rs` folds runs (Super 1–9) into one
  row. `sheet.rs`'s search ranks a description's first word above the rest, so `/sc` finds "Screenshot region". The
  tests read `fixtures/`, copies of parts of the dotfiles' files.
- **rWalls** (`apps/rwalls`): the wallpaper folder and Wallhaven's search (`wallhaven.rs`, the plugin's options and API
  key) as a grid (`grid.rs`); thumbnails come through `thumbs.rs`, a thread like rShelf's covers, cached by FNV-1a
  hash in `crates/picture-cache`. `crop.rs` is `crop_stream.py`'s crop to the pixel, pure; `monitor.rs` reads Hyprland's `j/monitors`, and
  `noctalia.rs` runs `noctalia msg wallpaper-set`. Keys pressed while a preview loads are held and replayed.

## crates/viewer

What rPDF, rView and the GPUI apps share, so they look and answer keys alike: `keys.rs` gathers keys into presses (a count,
a waiting prefix such as `g`, the key; Escape after a count or prefix only drops it) and holds the typed line, but each
app's own `keys.rs` decides what a press does, the list moves aside: `Press::list_motion` (j k, Ctrl+d/u, `gg`, `G`,
`12G` to row 12) is shared by rServers, rProjects, rKeys and rWalls; `bars.rs` splits the window into view, status line and hints row, paints them, and holds the
palette; `dialog/` is the file dialog and crash message per system; `run` opens the window. The palette is in
`palette.rs` as `0xRRGGBB`, which `bars` turns into egui colours. The `egui` feature (the window, the painting, the
egui key events) and `file-dialog` (rfd) are on by default; the GPUI apps turn both off and keep the key reader, the
typed line, `bars::fitting`, the palette and the crash message, and turn on `gpui`, which gives them
`viewer::gpui`: `input_of` (GPUI's `Keystroke`s into keys, typed text and paste), `TypedLine::take_input`
(which feeds one of those to an open line), the status line, the hints row,
`note`, `ring` and `faded`. A change here changes every app that uses it, so
run their tests, and `cargo clippy -p viewer --all-targets --no-default-features` (and `--features gpui`) too.

## crates/settings

What every app but rLauncher, rPDF and rView shares about its own files. `settings::Home` (the app's folder name and
its `*_HOME` variable) says where they are: the XDG folders, or `%APPDATA%` and `%LOCALAPPDATA%` for rTasks on
Windows, or all in the one folder the variable names, made absolute because `resident` starts a copy in `/`. Its
`socket()` is in `$XDG_RUNTIME_DIR` (the state folder without one), or in the overridden home unless that path is
longer than a socket's may be, when it goes to the runtime folder under a hash of the home. Each app's `paths.rs`
only names its files through it, so never build an XDG path in an app. `settings::expand` is the one `~`.
`settings::load` reads `config.toml` the
one way: a missing file is written from the app's `config.default.toml` (compiled in with `include_str!`), and a
broken one never stops the app; the defaults stand in and the problem names the line. `settings::parse` is the same
reading for a test that the default file matches `Config::default()`, and `settings::modified` the mtime that a
running copy compares to read the file again. rTasks, rServers and rProjects keep a `settings::Watched` and read the
config again each time the window is shown, if it changed, pushing each part to the thread that uses it, so a new
option there must be wired into that app's `read_config_again` to apply without a restart. Each app keeps its own structs and its own checks after reading
(rWalls' Wallhaven values). rTasks builds for Windows, so the crate must too.

## Conventions

- Unit tests sit in `#[cfg(test)] mod tests` at the bottom of each module. Test names are sentences describing
  behaviour (`a_typed_address_is_opened_as_it_is`). A test that touches the real clipboard or the screen is
  `#[ignore = "<reason>"]`. rLauncher's `tests/program.rs` runs the built exe, each copy in its own `tempfile`
  home; its `QUIET_CONFIG` switches off hotkeys, folders and clipboard. rPDF's document tests write their own
  PDFs with PDFium (`document::tests::write_pdf`) instead of keeping fixtures; PDFium cannot write an outline,
  so `write_pdf_with_outline` writes that PDF by hand.
- Doc comments, READMEs and commit messages are plain English and explain why, not what. Commit subjects are
  imperative sentences with no prefix (`Open as a search bar and add a calculator and web search`).
- When a flag, key, config option or module changes, update the app's README too: its tables are the user
  documentation. A new app also gets a row in the root README's table.
- `TODO.md` is the plan: tick an item in the commit that lands it. `/work-through-todo` works through it one item
  at a time.
- `/repo-audit` (`.claude/skills/repo-audit/`) audits every app and crate with a workflow of reviewers and
  checkers, and `/repo-audit fix` fixes the findings the user picks with a second one. Each costs a few million
  tokens, so they run only when typed. Their reports go into `audit/`, which git ignores.
