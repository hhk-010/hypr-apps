# TODO

Ideas and planned work. Tick a task when it lands; delete it once it has been ticked for a while, since git keeps
the history.
`/work-through-todo` works through it from the top, one item at a time.

From December 2026 the work below is for Linux only, under Hyprland with Noctalia: new apps get no `install.ps1`,
and new features in the older apps need not work on Windows.

## Drop Windows support

Only rLauncher, rPDF, rView and rTasks still run on Windows. Dropping it takes out about 25 files, the `windows` crate
and the rule that a change in an older app must not break its Windows build. One item per commit, with the Linux tests
and clippy passing after each.

- [ ] Tag the last commit that builds for Windows (`last-windows`), so the code is easy to find again. Then drop the
      rule first, so the items below need no Windows check: the intro above, "What this is" in CLAUDE.md, and the
      `--target x86_64-pc-windows-gnu` lines in CLAUDE.md, `/work-through-todo` and `/repo-audit` (its two workflow
      scripts too).
- [ ] rLauncher, the largest: `win.rs`, every `win32.rs`, `clipboard/win32/`, `install.ps1`, and
      `clipboard-stress.ps1` with the test in `tests/program.rs` that runs it. Where a facade (`foo.rs`) is left with
      only `foo/linux.rs`, fold the two into one file unless the shared half is worth keeping apart. Make
      `config.default.linux.toml` the one `config.default.toml`.
- [ ] rPDF: `install.ps1`, `get-pdfium.ps1` and `tests/manual/keys.ps1`, and the Windows names in `document.rs`. PDFium
      is then pinned in two places, not three.
- [ ] rView: `install.ps1`, `get-mpv.ps1` and `video/win32.rs`. The test in `folder.rs` that checks the extensions
      against `install.ps1`, and its `LINUX_ONLY` list, go; have it check all of `install.sh`'s MIME types instead.
- [ ] rTasks: `install.ps1`, `gpui_platform_windows` and the manifest feature, and the `cfg`s in `instance.rs`,
      `main.rs`, `app.rs` and `paths.rs`.
- [ ] The shared crates, once no app needs their Windows half: `dialog/win32.rs` and the `windows` crate in `viewer`,
      `%APPDATA%` in `settings`, and the `cfg`s in `bitwarden`, `hyprland` and `resident`.
- [ ] The stubs and `cfg`s in rAgents, rDictate, rServers, rProjects, rKeys and rWalls, and every
      `[target.'cfg(...)'.dependencies]` table still left, which become plain `[dependencies]`.
- [ ] The docs: the Windows parts of CLAUDE.md, the root README and the apps' READMEs, and the "twin of `install.ps1`"
      comments in the `.sh` scripts. At the end, `git grep -iE 'windows|win32|\.ps1|appdata'` should find only windows
      on the screen.

## Later: system updates in a window

`system-update` runs yay, then lists the `.pacnew` files and says whether to reboot. A window could show what will
be updated before it runs, but sudo and yay's questions make it fiddly, so it may stay a script. Not decided
yet.

## Ideas

- GPUI (Zed's UI framework) was first tried on rTasks (gpui 0.3, December 2026). It needs Rust 1.100 and a GPU
  (Vulkan). It looks more finished without styling work (crisp text, soft shadows, rounded corners), and it animates
  elements inside the window with a duration and an easing curve, where egui eases only single values. Hyprland's
  own animations, the slides and fades of every window, are the compositor's and come whatever the toolkit.
- So the popups after it (rServers, rProjects, rKeys, rWalls) are written in GPUI too, perhaps with the bezier curves of
  the Hyprland config so the two feel alike. rAgents and rShelf, being small, could follow. rPDF and rView stay on
  egui, which suits drawing pages and pictures and is lighter; rLauncher moves last if at all, since it has the
  most window workarounds.
