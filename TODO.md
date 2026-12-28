# TODO

Ideas and planned work. Tick a task when it lands; delete it once it has been ticked for a while, since git keeps
the history.
`/work-through-todo` works through it from the top, one item at a time.

The apps are for Linux only, under Hyprland with Noctalia.

## rRemote's next pages

Now and Servers are in. Each of these is a page or a feature of its own, in this order:

- [ ] Notifications: the phone buzzes when a session waits for you or a download finishes (web push).
- [ ] Vault (`~/projects/hhk-vault`): search and read the notes with working `[[links]]`, the reading list in
  `todo.md`, and rLibrary's records with their covers. rLibrary's `record.rs`, `frontmatter.rs` and `shelf.rs` go into a crate first.
- [ ] Projects: every repository's branch, uncommitted and unpushed work. rProjects' `git.rs`, `projects.rs` and
  `pool.rs` go into a crate first.
- [ ] PC: a page with this PC's state, and switches for some of it.
  - Read-only: processor, memory, graphics card, disks, temperatures, network and uptime.
  - Switches that work from the phone: caffeine, Do Not Disturb, night light, and others like them (sound mute and
    volume, power profile). They go through `noctalia msg`; use its set, enable and disable commands where there are
    any, not the toggles, so a second tap or an old page cannot do the opposite of what it shows.
  - Noctalia prints Do Not Disturb's state (`notification-dnd-status`) but has no such command for caffeine or night
    light, so first find where to read those.
  - These are rRemote's first actions, so the check against forged requests (`Origin`, POST only) comes first; see
    `access.rs` in CLAUDE.md. Only a fixed list of switches, never a command sent by the page. Leave out Wi-Fi, which
    could cut the phone off. rRemote's README and CLAUDE.md say it is read-only, so change both.
- [ ] More actions, if wanted: tick a note off the reading list, restart a server. Read CLAUDE.md on what that needs first.

## rDictate on the desktop's GPU

- [ ] Let rDictate use the desktop's RTX 4080, so it can run a large model and still type quickly. whisper-rs has
  `vulkan` and `cuda` features, both off now, so whisper.cpp runs on the CPU everywhere.
  - A Cargo feature of rDictate's turns on whisper-rs's `vulkan`, and `install.sh` builds with it on the desktop only.
    The laptop stays on the CPU with `base.en`. Vulkan first, since CUDA's package takes about 6 GB; CUDA only if
    Vulkan feels slow.
  - `get-model.sh` can also fetch `ggml-large-v3-turbo.bin` and check its hash, and the desktop's
    `~/.config/rDictate/config.toml` names it in `model.file`. Full `large-v3` if turbo still gets medical words wrong.
  - Add the build packages Vulkan needs to `packages/` in linux-dotfiles, and say all this in rDictate's README.
  - On the desktop: check that the GPU is used, time a short dictation, and see how much video memory the running copy
    holds.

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
  the Hyprland config so the two feel alike. rLibrary, being small, could follow. rPDF and rView stay on
  egui, which suits drawing pages and pictures and is lighter; rLauncher moves last if at all, since it has the
  most window workarounds.
