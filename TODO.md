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

## Ideas

- Try GPUI (Zed's UI framework) on a later new app, as an experiment, before moving anything else to it. Check
  first that it builds with the GNU toolchain on Windows. rLauncher, rPDF and rView stay on egui.
