# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

Small programs in Rust for Linux under Hyprland on Wayland (with the Noctalia shell), each replacing
an app that does too much. They were built for hhk's PC and are meant to be shared with teammates. It is one Cargo
workspace: every folder in `apps/` is a program with its own `Cargo.toml`, `README.md`, `install.sh` and tests. The release profile lives only in the root
`Cargo.toml`, because Cargo reads profiles from the workspace root. Code shared by two apps goes into a crate under
`crates/` once a second app needs it, not before. To see who uses one,
run `grep -l '/<name>"' apps/*/Cargo.toml crates/*/Cargo.toml`: the "shared with" notes below name only some.

The four older apps (rLauncher, rPDF, rView, rTasks) also ran on Windows until December 2026. Their Windows code
was taken out then; the tag `last-windows` is on the last commit that has it. No new Windows code is written.

Configs and the hotkeys that open the apps belong to the dotfiles repo (`~/projects/dotfiles`), not here.

Apps are named `r` (for Rust) plus what they do: `rLauncher` (replaces Raycast), `rPDF` (replaces MuPDF),
`rView` (replaces an image viewer and mpv for watching), `rTasks` (replaces Todoist's app), `rLibrary` (replaces
browsing the vault's records in Obsidian Bases), `rAgents` (replaces the dotfiles' Claude Code hook scripts and a
usage plugin), `rDictate` (replaces the dotfiles' `dictate` script), `rServers` (replaces `media-stack status` and the bar's
`servers.py`), `rProjects` (replaces `tmux-sessionizer` and the bar's `repos.py`), `rWalls` (replaces the forked Noctalia wallhaven plugin), `rRemote` (this PC on the phone), `rMatrix` (replaces `cmatrix`), `rToday` (replaces opening rTasks, rProjects and rServers in turn). The `[[bin]]` name keeps that spelling; the folder
`apps/<name>` and the package are lowercase. Name a new app by its job, never after the app it replaces.

## Commands

The toolchain is the system's `rust` package, with no rustup. Edition 2024; rustfmt uses `max_width = 120`. rTasks' GPUI
needs Rust 1.100 or newer (1.97 fails on an unstable `trim_prefix`).

```sh
cargo test                                      # every app: unit tests and program tests
cargo test -p rlauncher                         # one app
cargo test -p rlauncher calculator::            # tests whose path contains a filter
cargo test -p rlauncher --test program          # only the tests that run the built program
cargo test -- --ignored --test-threads=1        # real clipboard and on-screen window; run on purpose
cargo clippy --all-targets -- -D warnings       # must pass
cargo fmt
cargo run -p rpdf -- some.pdf
./apps/rpdf/get-pdfium.sh                       # once: rPDF's tests and debug builds load PDFium from apps/rpdf/pdfium
./apps/rpdf/install.sh                          # install to ~/.local, add a desktop entry
./apps/rlauncher/install.sh                     # build release, install to ~/.local, restart it
./apps/rview/install.sh                         # install to ~/.local (libmpv comes from the system's mpv)
./apps/rtasks/install.sh                        # install to ~/.local, desktop entries for rTasks and New task
RTASKS_HOME=/tmp/rtasks cargo run -p rtasks     # a copy with its own config and cache; --add for the add window
./apps/rlibrary/install.sh                        # install to ~/.local, a desktop entry
RLIBRARY_HOME=/tmp/rlibrary cargo run -p rlibrary     # a copy with its own config and covers
./apps/ragents/install.sh                       # install to ~/.local, stop the running copy
RAGENTS_HOME=/tmp/ragents cargo run -p ragents  # a copy with its own config, state file and running copy
./apps/rdictate/install.sh                      # install to ~/.local, fetch the model, stop the running copy
RDICTATE_HOME=/tmp/rdictate cargo run -p rdictate -- --toggle   # a copy with its own config and running copy
./apps/rservers/install.sh                      # install to ~/.local, a desktop entry (same for rprojects, rwalls)
./apps/rtasks/install.sh --download             # any app: install GitHub's build instead of building here
./update.sh                                     # the same for every installed app that differs from the release
RSERVERS_HOME=/tmp/rservers cargo run -p rservers   # a copy with its own config and running copy; --status for the bar
RPROJECTS_HOME=/tmp/rprojects cargo run -p rprojects
RWALLS_HOME=/tmp/rwalls cargo run -p rwalls -- --wallhaven
./apps/rremote/install.sh                       # install to ~/.local, restart rremote.service if it runs
RREMOTE_HOME=/tmp/rremote cargo run -p rremote  # a copy with its own config: give it another port there
./apps/rmatrix/install.sh                       # install to ~/.local
RMATRIX_HOME=/tmp/rmatrix cargo run -p rmatrix  # in a terminal, with its own config
./apps/rtoday/install.sh                        # install to ~/.local
RTODAY_HOME=/tmp/rtoday cargo run -p rtoday     # in a terminal, with its own config and kept tasks
```

rLauncher's program tests skip their bodies without `WAYLAND_DISPLAY`; they and the ignored clipboard test
(which needs `wl-copy`) run under any wlroots compositor, a headless sway
included. Hyprland itself cannot be faked, so the IPC is tested against `hyprland::fake::FakeHyprland` (`crates/hyprland`,
feature `fake`).

Without `apps/rpdf/pdfium/libpdfium.so` the rPDF document tests fail with "run get-pdfium.sh". PDFium is pinned in two
places that must move together: `build` and `sha256` in `get-pdfium.sh`, and the `pdfium_<build>` feature of
`pdfium-render` in `apps/rpdf/Cargo.toml`.

The installed rLauncher is normally running (`~/.local/lib/rLauncher/rLauncher`). To run a
development build beside it, set `RLAUNCHER_HOME` to a scratch folder: that moves config, data and log there
and gives the copy its own identity, so it neither reads the real files nor hands over to the real instance.
The ignored tests replace the clipboard contents, and the clipboard one adds entries to the real copy's history.

## The release

`.github/workflows/release.yml` tests and builds every app in an Arch container after a push to `main` that changes more
than Markdown, and replaces the files of the one release named `latest`: the programs, `COMMIT` and `SHA256SUMS`, which goes
up last. Each app is built on a machine of its own, all at once. It finds the apps by `apps/*/install.sh` and its `name=` line, as `update.sh` does. A package an app newly needs to
build or test goes into the workflow's `pacman` lines. `get-release.sh` is the one download, used by every `install.sh
--download`; it refuses a program whose hash or libraries do not fit. `HYPR_APPS_RELEASE` points both scripts at another
place, a `file://` folder in a test. `GGML_NATIVE=OFF` keeps rDictate from being built for the runner's own processor.

## rLauncher architecture

`apps/rlauncher/README.md` has a file-by-file table and the window quirks (resizes a frame late, hidden
on a special workspace, clipboard read 150 ms after a change). Read it before changing `src/ui/` or `src/window/`.
The parts that span several files:

- **One instance per home.** `main.rs` turns the flags into a `Request`. If `hotkey::is_running()` finds the
  lock beside the running copy's socket taken (named after `paths::instance_id()`), the new process
  sends its request there and exits. Otherwise it starts the window. A second start and a global hotkey both end up
  in the same `handle` on the hotkey thread.
- **Threads talk to the window only through `UiEvent`.** The hotkey listener, indexer, clipboard watcher and
  icon loader each hold a `UiSender` (`events.rs`), which sends and also wakes egui. `RLauncherApp::logic` in
  `ui/app.rs` drains the events; it runs while the window is hidden, whereas `ui` returns early then.
  `ui/app.rs` owns all state and the two views, `LauncherView` and `HistoryView`, which match the two `Mode`s.
- **All file locations come from `paths.rs`.** Never build an XDG path elsewhere,
  or `RLAUNCHER_HOME` stops isolating a copy.
- **Config never stops the program.** `config.default.toml` is compiled in with `include_str!` and written on
  the first run. A unit test checks it matches `Config::default()`, so a new option needs the struct field, its
  default and a commented entry in that file. A broken file falls back to defaults and shows a banner. The file
  is re-read when the window opens if its mtime changed; `apply_config_changes` pushes each changed section to
  the service that uses it, so a new option must be wired in there to apply without a restart.
- **Clipboard history** is `history.json` plus an `images/` folder under the data dir. It is held in an
  `Arc<Mutex<ClipboardStore>>` shared by the watcher thread and the window.
- **Hyprland.** `foo.rs` holds a module's pure code and re-exports what talks to the desktop from
  `foo/linux.rs`. The clipboard goes through wlr-data-control in `clipboard/wayland/`. `ui/` calls
  only `window.rs`, never the `hyprland` crate. Every window and key action is a request on
  Hyprland's Lua IPC socket (`crates/hyprland`, shared with rTasks, the GPUI popups, rAgents and rDictate): the window finds its own address in `j/clients` by pid, hides by
  moving to the special workspace `special:rlauncher`, and is shown by the hotkey thread itself
  (`window::bring_forward`), because eframe runs `logic` for a hidden Wayland window only every 250 ms. Hotkeys
  are `hl.bind` calls that run `rLauncher --launcher`, which reaches the running copy through a Unix socket in
  `$XDG_RUNTIME_DIR`; Hyprland drops them on a config reload, so `configreloaded` on the event socket binds
  them again. Hyprland keeps duplicate binds, so each bind's description names its copy (`hotkey::linux::owner`):
  a copy replaces its own earlier binds, leaves keys bound by anything else alone, and one with its own
  `RLAUNCHER_HOME` unbinds on Quit.
- **Animations** (`window.animations`): `motion.rs` is pure and holds the highlight's glide and the fade of the first
  results, 0.1 s on the dotfiles' `quick` curve; the window's growing is Hyprland's (`windowsMove`), let through by setting
  the window's `no_anim` off for a resize and on again to show and hide, so opening stays instant. Hyprland resizes a
  floating window around its middle, so each resize also moves it back to its corner.
- **Keywords** (`keywords.rs`) are `[[keywords]]` in the config: a key and a space start one, which
  `LauncherView` keeps beside the query and shows as a chip; Backspace on an empty query leaves it. A keyword
  has a `url` (one site), a `scope` (`Searcher::search_in` over part of the `Catalog`, or `power`, which puts
  `battery.rs`'s rows above the power commands), or a `list` and a `run`: the list command runs on a thread
  and its lines come back as `UiEvent::Listed` with a number, so an older list's late answer is dropped. A
  `run` alone is a hand keyword: the typed text is one `ItemKind::Hand` row, Enter runs it on a thread
  (`keywords::hand_over`) and `UiEvent::HandedOver` brings back the last line printed, shown in the calm
  `told` message, or stderr as a warning. Each keyword is also a `Keyword` row in the catalog, and `?` lists
  them all.
- **`pw` and `todo`** are the scopes `passwords` and `tasks`. One thread (`accounts.rs`) does every
  call to `bw serve` and Todoist, through `crates/bitwarden` and `crates/todoist`, and answers as
  `UiEvent::Accounts`; it holds the Todoist token (`bitwarden::secrets`, no master password) in memory only and reads
  it again once on a 401 or 403. It starts `bw serve` under `setpriv --pdeathsig`, so an open vault ends with
  rLauncher, and closes it `lock_after_minutes` after the last use. Alt+Enter types a login: the thread reads it, the
  window hides, and only then `TypeInto` types it (`window::type_login`), checking the focus before every part.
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
- **Dialogs** live in `crates/viewer`: `dialog.rs` asks the desktop portal through `rfd` and notifies through
  `notify-send`. rPDF is built for Wayland only, for Hyprland with the Noctalia shell.
- **Testing the real window** has no script; do it as rView's is done, below.

## rView architecture

- **One file at a time, from a folder.** `folder.rs` lists the pictures and videos beside the opened file in
  natural order; `n` and `p` move through it. `Kind::of_chosen` decides picture or video: a file opened on purpose
  with an unknown extension goes to mpv. `PICTURES` and `VIDEOS` must match the MIME types in `install.sh`: a test
  names every extension's types, so a new one fails until both have it.
- **Pictures** decode on the loader thread (`loader.rs`), as rPDF's document thread: the window sends the list it
  wants (current first, then neighbours) and a newer list replaces the queue; replies carry a generation that `R`
  bumps. `view.rs` is pure: zoom, turn, offset; a `Zoom::Scale` counts screen pixels per picture pixel, so 1 is
  one to one whatever the display scale.
- **SVGs** (resvg) have no pixels, so `Viewer::vector_redraw` asks the loader to draw one again at the size on
  screen (`Request::redraw`, served before the queue) when the zoom or window changes it by a twentieth.
  `Picture::size` stays the SVG's own size, so zoom and fit treat it like any picture. AVIF uses dav1d from the
  system through `image`'s `avif-native`.
- **Videos** go through libmpv's render API (`video.rs`). libmpv is loaded with `libloading` (`video/mpv.rs`
  mirrors the C headers by hand), so builds and picture tests need no libmpv. mpv draws into an FBO rView owns,
  and a `PaintCallback` blits it into the view; `BLOCK_FOR_TARGET_TIME` is off so mpv never stalls the window.
  The render context must exist before the first `loadfile`, and is created on the window's thread because
  eframe keeps a single window's GL context current there; `on_exit` frees the FBO while GL is current.
  `video/system.rs` finds GL functions through EGL and passes the Wayland display for hardware decoding. Video tests use `av://lavfi:testsrc` with `vo=null`.
- **Testing the real window** works under a headless sway (`WLR_BACKENDS=headless`) with `grim` for
  screenshots and `wtype` for keys. Send each batch of keys from one `wtype` process: each one brings its own
  keymap and the window can read later ones with the wrong one. With no GPU, libva crashes inside mpv's
  hardware-decoding setup (mpv itself crashes the same way), and llvmpipe draws mpv's default scaler black;
  only for such a test, set `gpu-hwdec-interop=no` and `scale=bilinear`, `dither=no`, `opengl-pbo=no`.

## rTasks architecture

- **Drawn with GPUI** (Zed's UI framework, gpui 0.3), the first app here not on egui, as a try of it. `app.rs`'s
  `TaskWindow` is a GPUI entity whose `render` builds the view from its state each frame; the task list is a
  `uniform_list` of 56-pixel rows. The platform comes from `gpui_platform_linux` (Wayland only), named directly, because `gpui_platform` also pulls in its web platform,
  whose pinned `unicode-properties` clashes with egui's in the one lockfile. It takes only `viewer`'s egui-free
  parts (`default-features = false`).
- **One thread does every network call** (`worker.rs`), as rPDF's document thread: the window sends `Request`s
  (`Load`, `Lists`, `Close`, `Change`, `Add`) and takes `Reply`s whenever the worker wakes it: the worker's
  wake sends on an `async-channel` that a task spawned on the window awaits. A load answers in steps,
  `Resources`, `Tasks`, a `Filter` per saved filter, then `Loaded`, so the lists show before the tasks. Loads
  waiting in the queue collapse into one. The thread holds the API token in memory and nowhere else, and reads
  it again once when Todoist answers 401 or 403.
- **The token comes from Bitwarden Secrets Manager** (`bitwarden::secrets`, shared with rLauncher and rLibrary), not from
  a file: `secret-tool` reads a machine account's access token from the keyring, and `bws secret list` the secret. There
  is no master password and nothing to unlock. Tests give `Secrets::read_by` a closure instead.
- **Todoist's API v1** (`crates/todoist`, shared with rLauncher): `POST /sync` for projects, sections, labels and filters, `GET /tasks` and
  `GET /tasks/filter` a page of 200 at a time with `next_cursor`, `POST /tasks/{id}/close`, `POST /tasks/{id}`
  and `/move` for a `Change`, a sync `item_update` to take a date away (a null date elsewhere means unchanged),
  `POST /tasks` for a new task with ids and `POST /tasks/quick` for quick add. The `todoist-edge` Noctalia panel in the dotfiles repo
  made the same calls first.
- **Adding and editing are pure too.** `entry.rs` reads the new task's line into coloured parts, gives the list open
  under `#` `/` `@` `+`, and decides how it is sent: as its `Words` through Quick Add when Todoist should read them,
  or as `Parts` with ids when a name has a space, a person is named, or a date was found (`dates.rs`) or made plain.
  `card.rs` is the edit card: each field's choices and the one `Change` each makes, sent on its own. `changes.rs` keeps
  the task as Todoist has it plus the unanswered changes, so a load does not undo them and a refusal undoes only its
  own. `draw.rs` paints the coloured line and the lists for both.
- **`board.rs`, `keys.rs` and `footer.rs` are pure**: the lists and their order, a project's tasks by section with
  subtasks under their parent, search, a task's place and due date; the keys (a digit jumps to a list, so there
  are no counts; `t` waits for a label's number; `viewer::gpui::input_of` sorts GPUI's `Keystroke`s into keys,
  typed text and paste); and the hints. `app.rs` is the glue and paints.
- **HTTPS is rustls on ring**, installed as the process default in `main.rs`: rustls needs its cryptography
  chosen once, before the first call. Roots are webpki-roots.
- **Show and hide are the dotfiles'**: the main window's app id is `rTasks` and `popup()` toggles it as it does
  rPDF. One copy runs per home (`instance.rs`): a later start, `--task` included, sends `show` or
  `task <id>` through `resident::popup` (`crates/resident`, feature `popup`, shared with the other popups) and exits,
  and the running copy's socket thread shows the window with `hyprland::Hyprland::show_window_of` (a hidden window
  gets no frames, so GPUI could not) before handing the `Call` to the window over an `async-channel`; `--add` opens its own window, app id `rTasks-add`, that adds one task and closes. `cache.json` (the last
  full load) gives a fresh start something to show.
- **Testing:** `crates/fake-server` is a canned HTTP server standing in for Todoist and `bw serve` in unit tests. The
  real window runs under a headless sway like rView's, with Mesa's software Vulkan (`mesa-vulkan-drivers`,
  lavapipe) where there is no GPU, since GPUI draws through Vulkan; with no `bws` it shows the cache and says `bws`
  is missing. sway's headless seat has no pointer, so clicks cannot be tested there; GPUI's `HeadlessAppContext`
  with `gpui_renderer_wgpu`'s `WgpuHeadlessRenderer` (`test-support` features, in a scratch copy: they add dozens of
  crates) draws the window with no compositor, takes keys and clicks, and saves screenshots.

## rLibrary architecture

- **The vault's records, its rules.** rLibrary shows the notes in `02 Library/` of the vault and follows
  its `.claude/schema.md`. The records, the shelf and fetching a cover are in `crates/library`, shared with rRemote, which
  only reads them; every change to a note is made here. The crate's `frontmatter.rs` is `records.py` in Rust, quoting and all: `merge` replaces only the
  changed keys where they stand (books, games, movies, series, whose fields are hhk's), `compose` writes the sync's owned
  fields first and keeps the rest (anime, manga). The body after the frontmatter is never touched. The ignored test
  `the_vaults_anilist_notes_are_written_back_byte_for_byte` checks this against the real vault; run it after a change
  to `frontmatter.rs`.
- **AniList is the source of anime and manga**, so a change to one goes to AniList (`SaveMediaListEntry`, the token from
  Secrets Manager via `crates/bitwarden`, in memory only) on the worker thread (`worker.rs`), and the note is written from
  AniList's answer. The card shows the change at once (`saving`) and is read again from disk when AniList answers
  or refuses. `anilist::sync` is `anilist_sync.py`: matched on `anilist_id`, nothing renamed or deleted, the
  planning list included. The two write the same bytes, so a field changed in one changes in the other.
- **Steam's sync is the vault's script**, `steam_sync.py`, run by `steam.rs` on a thread of its own, with `~/.local/bin`
  put on its PATH for `desktop-secret`: Hyprland's PATH has no `~/.local/bin`. `p` opens `steam://rungameid/<steam_appid>`.
- **`edit.rs`, `keys.rs`, `footer.rs` and the crate's `shelf.rs` are pure**: what a change sets (dates filled, never cleared;
  a finished rewatch counts a `repeat`), filters, sorts and grid moves, the keys, the hints. `app.rs` is the glue
  and draws, with GPUI and `viewer::gpui` as the popups do; both threads wake the window through one `async-channel`. The
  grid moves by whole rows (`top_row`) and the wheel takes the selection along, so it is no `uniform_list`. Unlike the
  popups it keeps no socket: a second start opens a second window.
- **Covers** come through `covers.rs`, a thread like rView's loader: the window sends the covers on screen first, a
  newer list replaces the queue, and each is cached under the FNV-1a hash of its address in `~/.cache/rLibrary/covers` through `crates/picture-cache`
  (shared with rWalls' thumbnails), which keeps only what decodes and clears out covers not shown for 60 days. The thread
  also cuts each to the card's shape, since GPUI draws what `ObjectFit::Cover` leaves over past the card's edges.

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
- **No window**: rProjects shows the sessions and the limits from the state file, and its `x` runs `rAgents --forget`,
  so only rAgents knows its messages. A `[popup]` section in an older config file is read and ignored.

## rDictate architecture

- **A running copy holds the model.** `--start`, `--stop`, `--toggle` and `--cancel` send one word on
  `$XDG_RUNTIME_DIR/rDictate.sock` through `crates/resident` (only `--start` and `--toggle` start a copy), taking
  turns on a `.press` lock so a quick tap's stop never passes its start. In the copy (`server.rs`) the main thread
  owns the cpal recording (`cpal::Stream` is not `Send`) and `Dictation` decides what each press does; a second
  thread owns Whisper (`transcribe.rs`, whisper-rs) and the typing, takes `Job`s in order and runs `work`. The model
  loads on that thread at start; on the graphics card it is let go after `model.free_after_minutes` idle, and a press
  loads it again while recording (`Next::Prepare`). The `System` and `Scribe` traits are what the tests replace.
- **Pure parts**: `audio.rs` (mono, resampling to 16 kHz, tap or silence or speech), `text.rs` (Whisper's sound
  notes dropped), `keymap.rs`, `layout.rs`'s parsing, `wav.rs`, `glow.rs`.
- **The light that follows the voice** (`overlay.rs`) is a layer surface on a thread of its own per recording, drawn by the
  processor into wl_shm. `microphone::Ear` reads the samples as they come. The thread paces itself rather than waiting
  for frame callbacks, which stop on a screen that is off, so it always ends. `find_place` asks Hyprland five times a
  second where the window is, as it says nothing of a move.
- **Typing** is zwp_virtual_keyboard_v1 (`keyboard.rs`), connected afresh for each text. `keymap.rs` gives each
  character its own key, at most 200 per keymap (X11 programs stop at key 255), and names the layout after the real
  keyboard's (`j/devices` on Hyprland's socket), so Noctalia's bar does not show "--". An empty `modifiers` is sent after each
  keymap: without it the compositor hands the program the keymap only with the first key, which is then lost. A
  30 ms pause before the first key covers a seat that had no keyboard (headless sway): the program sets its own up
  only once the virtual one appears, and lost a first letter in two of ten typings without it.
- **whisper.cpp is built from source** by whisper-rs-sys, which needs CMake, libclang, shaderc and the Vulkan and SPIR-V
  headers. It always has Vulkan in it, and `model.gpu` (off by default) decides whether the card is used. The crate comes
  from `vendor/`, with one line changed; `vendor/README.md` says when it can go. `get-model.sh` fetches
  `ggml-base.en.bin` with its hash, the one the dotfiles' install.sh used to fetch.
- **Testing the real thing**: the typing under a headless sway with foot running `cat > file` (`--type`); the
  microphone through PipeWire, with WirePlumber and a `pw-loopback` virtual source fed by `pw-play`, for the
  ignored test and a `--start`/`--stop` run (`PIPEWIRE_ALSA='{ target.object = <source> }'` picks the source).

## The GPUI popups: rServers, rProjects, rWalls

Popups drawn with GPUI as rTasks is, built side by side in December 2026. Each is shown and hidden by the
dotfiles' `popup()` by its app id (the bin name), takes its status line, hints and key reader from `viewer::gpui`,
keeps its logic in pure modules (`board.rs` or `grid.rs`, `keys.rs`, `footer.rs`) with `app.rs` as glue, and does
every network call and process on a thread. A later start of any of the three hands over to the running copy
through `resident::popup`, as rTasks' does, and the `Resident` it returns is held while the window is open. Their real windows are tested as rTasks' are: a headless sway of the
test's own, Mesa's lavapipe for Vulkan, `grim` and one `wtype` per batch of keys.

rLibrary followed them from egui in January 2027, for the crisper text. rPDF, rView and rLauncher stay on egui: it is
lighter and suits drawing pages and pictures, rLauncher has the most window workarounds, and moving any of them would
rewrite its window for looks alone.

- **rServers** (`apps/rservers`): `crates/servers`, shared with rRemote, asks every server rule for rule as the dotfiles' `servers.py` (Tailscale's
  CLI, Jellyfin and its clients, Moonshine's game-stream port and its system unit, Gluetun's control server,
  qBittorrent's web API, `/ping` and the queues of Sonarr and Radarr, whose API keys come from their `config.xml`).
  `rServers --status` prints `servers.py`'s line byte for byte (`status.rs` writes as Python's `json.dumps`), so the
  bar runs it, and a test pins it; `moonshine` stands where `servers.py` had Sunshine. Keys run `media-stack` and Moonshine's
  unit commands (polkit asks for the password) on a thread (`jobs.rs`, `worker.rs`), showing their lines; closing the window during one gives up the
  socket and waits for it to finish, since `media-stack` writes into a pipe only rServers reads. One copy per home.
- **rProjects** (`apps/rprojects`): the repositories `tmux-sessionizer` offers (`crates/projects`, shared with rToday), each read through the
  git CLI on a pool of threads (`pool.rs`, and `git.rs` in the crate) with a time limit, `--no-optional-locks` and
  `GIT_TERMINAL_PROMPT=0`; reads carry generations and a newer one replaces an older. Enter runs `tmux-project open`;
  `crates/agents`, shared with rRemote, reads rAgents' state file and turns its limits into the header's meters. The list is
  `Board::lines`: each project, its sessions under it by name, then the sessions in no project; the selection is kept by
  its `Subject`, since sessions come and go by themselves. `rProjects --status` is `repos.py`'s JSON. One copy per home. Tests make real repositories with a bare remote.
- **rWalls** (`apps/rwalls`): the wallpaper folder with the folders in it (`local.rs`) and Wallhaven's search (`wallhaven.rs`, the plugin's options and API
  key) as a grid (`grid.rs`); thumbnails come through `thumbs.rs`, a thread like rLibrary's covers, cached by FNV-1a
  hash in `crates/picture-cache`. `crop.rs` is `crop_stream.py`'s crop to the pixel, pure; `pairs.rs` joins two pictures for
  an ultrawide and finds those that go together (the dotfiles' old `wall-pair`), and a pair is a `Picked` like a file or a
  Wallhaven wallpaper, so preview and apply take it; `trash.rs` is `dd` and `u`, the shared Trash; `monitor.rs` reads Hyprland's `j/monitors`, and
  `noctalia.rs` runs `noctalia msg wallpaper-set`. `status.rs` is rLibrary's status line drawn with GPUI, and holds each label's colour. Keys pressed while a preview loads are held and replayed.

## rRemote architecture

A web server, not a window: `server.rs` (tiny_http, a few threads) serves the page in `web/`, compiled in, and JSON
feeds. `feed.rs` only shapes what `crates/agents`, `crates/servers` (`board::rows` are rServers' own rows) and
`crates/projects` say, so the phone never disagrees with the popups; a rule about a server, a session or a project belongs
in those crates.

- **`access.rs` is the lock, and every path goes through it.** It listens on 127.0.0.1 and Tailscale Serve sits in front.
  A request passed on needs `Tailscale-User-Login` to be this PC's own account and the host to be its tailnet name; one
  straight from this PC needs the host `localhost`, so DNS rebinding fails. Never listen on another address: the login
  header is only true because Serve writes it.
- **A guest** (`guests.logins`) gets only what `is_for_guests` in `server.rs` lists, so a new feed is the owner's until it is
  added there. `data-guest` on the page only hides the rest; it guards nothing.
- **It is read-only but for the bell, the switches and the vault's money and habits.** `/api/push`, `/api/push/off`,
  `/api/pc/switch` and `/api/vault/change` are its only POSTs, and `answer` lets none through without `access::is_own_page`: other pages can forge a POST that carries the
  owner's login, and `Origin` says which page sent it. Everything else stays GET-only.
- **The PC page** reads in `pc.rs` and switches in `switches.rs`. The page sends a `Change`, a switch and a value from its
  enums, never a command; each is set, never toggled. Caffeine is read from logind's locks. Night light is read from
  the file the dotfiles' bar-extras plugin writes (`nightlight.luau`), as no command of Noctalia's prints it and its key
  changes only Noctalia's memory; the config overrules that key only when its value changes, so `nightlight.force` is set to
  the other value first. `pc.js` holds the page still (`holding`) while a finger is on the slider.
- **Notifications** are web push. `notify.rs`'s thread looks at rAgents' state file and qBittorrent's completed torrents
  (`servers::finished`) only while a phone is subscribed; `news.rs` is pure and decides what buzzes; `push.rs` encrypts
  (RFC 8291, on ring) and signs, and calls only the push services it lists, since the address comes from the page.
  `devices.rs` keeps the phones and the signing key in `push.json`: a lost key means every phone subscribes again, which
  `app.js`'s `renew` does at the next opening. The tests replace the sending through the `Post` trait.
- **What the phone writes in the vault** goes through `keeper.rs`, which writes nothing itself: it runs the vault's own
  `expenses.py` and `habits.py` (`.claude/scripts`), and their `json` commands give the Today, Money and Habits pages
  (`day.js`) every sum and streak. A rule about money or habits belongs in those scripts, which Claude Code uses too.
  Each change carries the page's own number, so one sent again after a lost answer is made once.
- **Bases** (`bases.rs`, pure) evaluates the vault's `.base` files and `base` blocks, so Obsidian and the phone share one
  definition of each dashboard. What it does not understand is an error that is shown, never a wrong list: a function a
  Base newly uses needs adding there. `drawn.rs` makes Mermaid into SVG, LaTeX into MathML and colours code, all on the PC.
- **The vault** (`vault.rs`) is read only. It walks the folder, hidden ones and symlinks left out, and answers only for
  paths it found, so a path from the page is a key to look up and never a file to open. `markdown.rs` is pure and turns a
  note into a tree of tags that `vault.js` (`build`) makes elements of; a new kind of piece needs both. The library is
  `crates/library`'s, and a cover is asked for by its record, never by its address.
- **What is in view is in the address after the `#`** (`#vault/note?path=…`), so the back button works; `view()` in
  `app.js` turns it into the feed to ask and the function that draws the answer.
- **`app.js` and `vault.js` put everything in as text** (`make`, never `innerHTML`), and the page's policy allows no inline
  script or style. A note's SVG is shown as a picture, where its scripts do not run.
- `worker.js` keeps the page's files, never the feeds. `rremote.service` and the desktop-only rule are the dotfiles'.

## rMatrix architecture

It draws in the terminal it is started from, as rToday does. `rain.rs` (the picture) and `screen.rs` (the bytes for what
changed in it) are pure; `main.rs`'s `Show` is the loop between them and the keys.

- **The terminal is asked for its colours** (`input::QUESTION`: OSC 4, 10 and 11, then a device attributes request, whose
  answer says no more are coming), so it needs no Noctalia template and works in tmux, which passes them on. The answers
  come in among the keys, which is why there is no crossterm. It asks again every 5 seconds, and waits for answers on their
  way before it ends, or they would be typed into the shell.
- **Never set a background colour**: the terminal's own must show through.
- **`terminal.rs` puts the terminal back** on every way out; the release build aborts on a panic, so that is a panic hook
  as well as a `Drop`. Every character must be one cell wide (`characters.rs`), or its row moves.

## rToday architecture

One screen in the terminal over what the other apps already know: `crates/agents`, `crates/projects` (rProjects' config
too), `crates/servers` (rServers' config too) and `crates/todoist`. `sources.rs` has a thread for each and sends `News`;
`main.rs`'s `Show` takes it in, `day.rs` makes the rows, `app.rs` turns keys into moves or a `Wish`, and `draw.rs` draws.
The middle three are pure.

- **It only reads.** `Enter` hands over to the app that owns the thing (`open.rs`), started by Hyprland, so it outlives the
  terminal.
- **The cursor is on an item's `key`, not a row**, as rows come and go with every answer.
- **Text goes through `one_line`** before it is a row: a control character in a task or a prompt would move the screen.
- `ratatui` with crossterm here, unlike rMatrix, since nothing is asked of the terminal. It sends only the cells that
  changed, so a test on its output waits for one word, never a phrase.
- Text and headings use the terminal's own colours, a state `viewer::palette::Fixed`: a theme's green may be orange.

## crates/viewer

What rPDF, rView and the GPUI apps (rLibrary too) share, so they look and answer keys alike: `keys.rs` gathers keys into presses (a count,
a waiting prefix such as `g`, the key; Escape after a count or prefix only drops it) and holds the typed line, but each
app's own `keys.rs` decides what a press does, the list moves aside: `Press::list_motion` (j k, Ctrl+d/u, `gg`, `G`,
`12G` to row 12) is shared by rServers, rProjects and rWalls; `bars.rs` splits the window into view, status line and hints row, paints them, and holds the
palette; `dialog.rs` is the file dialog and crash message; `run` opens the window. The palette is in
`palette.rs` as `0xRRGGBB`, which `bars` turns into egui colours. It follows the desktop: each app calls `palette::refresh`
at the top of its frame, which reads the file Noctalia fills in for rLauncher (`~/.config/rLauncher/system-colours.toml`)
when its date changed, and falls back to Tokyo Night without it. So a colour is asked for each time, `TEXT.get()`, never
kept; colours that mean something (rProjects' states) are `palette::Fixed`, the same under every palette but darker on a
light one. The font follows the desktop too: `font.rs` asks fontconfig for `sans-serif` (the dotfiles' `desktop-look ui-font`),
again once `~/.config/fontconfig` changes, since egui brings its own font and GPUI picks from a list of its own. The egui
apps call `font::follow_text` beside `palette::refresh` (rLauncher `theme::follow_fonts`, when its window opens: semibold and
`monospace` too); a GPUI window sets `viewer::gpui::font_family()` on its outermost element, and measures text in
`viewer::gpui::text_style`, as `window.text_style()` is still GPUI's own font while a window is being built. One file may
hold every weight, so a font is a file and an index. The `egui` feature (the window, the painting, the
egui key events) and `file-dialog` (rfd) are on by default; the GPUI apps turn both off and keep the key reader, the
typed line, `bars::fitting`, the palette and the crash message, and turn on `gpui`, which gives them
`viewer::gpui`: `input_of` (GPUI's `Keystroke`s into keys, typed text and paste), `TypedLine::take_input`
(which feeds one of those to an open line), the status line, the hints row,
`note`, `ring` and `faded`. A change here changes every app that uses it, so
run their tests, and `cargo clippy -p viewer --all-targets --no-default-features` (and `--features gpui`) too.

## crates/settings

What every app but rLauncher, rPDF and rView shares about its own files. `settings::Home` (the app's folder name and
its `*_HOME` variable) says where they are: the XDG folders, or all in the one folder the
variable names, made absolute because `resident` starts a copy in `/`. Its `socket()` is in `$XDG_RUNTIME_DIR` (the state folder without one), or in the overridden home unless that path is
longer than a socket's may be, when it goes to the runtime folder under a hash of the home. Each app's `paths.rs`
only names its files through it, so never build an XDG path in an app. `settings::expand` is the one `~`.
`settings::load` reads `config.toml` the
one way: a missing file is written from `config.default.toml` (compiled in with `include_str!`; rServers' and rProjects' are in `crates/servers` and `crates/projects`, whose config rToday and rRemote read too), and a
broken one never stops the app; the defaults stand in and the problem names the line. `settings::parse` is the same
reading for a test that the default file matches `Config::default()`, and `settings::modified` the mtime that a
running copy compares to read the file again. rTasks, rServers and rProjects keep a `settings::Watched` and read the
config again each time the window is shown, if it changed, pushing each part to the thread that uses it, so a new
option there must be wired into that app's `read_config_again` to apply without a restart. Each app keeps its own structs and its own checks after reading
(rWalls' Wallhaven values). rRemote keeps a `Watched` for each feed that has a config and checks it each time the feed is asked for (`feed.rs`).

## Conventions

- Unit tests sit in `#[cfg(test)] mod tests` at the bottom of each module. Test names are sentences describing
  behaviour (`a_typed_address_is_opened_as_it_is`). A test that touches the real clipboard or the screen is
  `#[ignore = "<reason>"]`. rLauncher's `tests/program.rs` runs the built exe, each copy in its own `tempfile`
  home; its `QUIET_CONFIG` switches off hotkeys, folders and clipboard. rPDF's document tests write their own
  PDFs with PDFium (`document::tests::write_pdf`) instead of keeping fixtures; PDFium cannot write an outline,
  so `write_pdf_with_outline` writes that PDF by hand.
- Doc comments, READMEs and commit messages are plain English and explain why, not what. A commit
  subject is `area: what changed`, at most 72 characters, with no full stop (`rlauncher: search apps only`). The area is
  the app or crate in lowercase, or `todo`, `readme`, `claude`, `install`…; the why goes in the body.
- When a flag, key, config option or module changes, update the app's README too: its tables are the user
  documentation. A new app also gets a row in the root README's table.
- An app with a desktop entry has an `icon.svg`, which its `install.sh` copies into the user's hicolor icon theme under
  the app's name: a `#1a1b26` tile with a `#c0caf5` outline and one or two colours of the palette, as the others.
- `TODO.md` is the plan: tick an item in the commit that lands it. `/work-through-todo` works through it one item
  at a time.
- `/repo-audit` (`.claude/skills/repo-audit/`) audits every app and crate with a workflow of reviewers and
  checkers, and `/repo-audit fix` fixes the findings the user picks with a second one. Each costs a few million
  tokens, so they run only when typed. Their reports go into `audit/`, which git ignores.
