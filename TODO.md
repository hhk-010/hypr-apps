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
- [ ] `install.ps1` and `install.sh`, registering "Open with" for image and video types.
- [ ] README, a row in the root README's table, and an rView section in CLAUDE.md.

## Ideas

- Try GPUI (Zed's UI framework) on a later new app, as an experiment, before moving anything else to it. Check
  first that it builds with the GNU toolchain on Windows. rLauncher, rPDF and rView stay on egui.
