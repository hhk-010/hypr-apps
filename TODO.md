# TODO

Ideas and planned work. Tick a task when it lands; delete it once it has been ticked for a while, since git keeps
the history.
`/work-through-todo` works through it from the top, one item at a time.

## rDictate on the desktop's GPU

hhk is still thinking about these (2026-12-31): ask before starting.

- [ ] Let rDictate use the desktop's RTX 4080 with `large-v3`. whisper-rs has `cuda` and `vulkan` features, both off now,
  so whisper.cpp runs on the CPU everywhere. With `whisper-cli` on an 11-second clip, `large-v3` on CUDA took about
  0.3 to 0.4 s once loaded, and `base.en` on the CPU about 0.45 s.
  - CUDA rather than Vulkan: it is already on the desktop, for jmr-quarto's `whisper-cli` (`ggml-cuda` in the dotfiles'
    `packages/desktop.txt`). A Cargo feature of rDictate's turns on whisper-rs's `cuda`, and `install.sh` builds with it
    on the desktop only. The laptop stays on the CPU with `base.en`.
  - The model is already there: `~/whisper/ggml-large-v3.bin`, which jmr-quarto uses. The desktop's
    `~/.config/rDictate/config.toml` names it in `model.file`. There is no Whisper v4, and turbo is faster, not more
    accurate.
  - Turn on `flash_attn` in `transcribe.rs`: whisper-rs leaves it off, `whisper-cli` has it on.
  - `update.sh` and `install.sh --download` would put GitHub's CPU build over the desktop's own: keep them from it.
  - Say all this in rDictate's README.
  - Check that the GPU is used, time a short dictation, compare the medical words with `base.en`'s, and see how much
    video memory the running copy holds (`whisper-cli` took about 3.8 GB).
- [ ] Use fewer threads on the CPU. `threads = 0` takes all 24 on the desktop, and `--transcribe` then took 1.2 to 1.5 s,
  against about 0.65 s with 8. Set 8 in the desktop's config, or make 0 choose better, timing the laptop too.
- [ ] A glow that follows the voice along the bottom edge of the window dictated into, in the desktop's colours, instead of
  only the "Listening…" pill. Omarchy's overlay is the model (`shell/plugins/dictation/Dictation.qml` and `effect.frag`
  in omacom/omarchy). rDictate already has the sound, so it could draw this itself on a click-through layer surface,
  with no Noctalia plugin.

## The apps on the desktop

- [ ] rView: next and previous image with `Space` and `b`, as in rPDF
- [ ] rLauncher: remove tmux sessions from its shortcuts: the `tmux` keyword in linux-dotfiles'
      `home/.config/rLauncher/config.toml`
- [ ] rLauncher: a way to search apps only, and one to search JMR only (due 2026-12-21). Config only, no code: two more
      keywords in the same file, then `app zen` and `jmr table`:

  ```toml
  [[keywords]]
  key = "app"
  title = "Apps"
  scope = "apps"

  [[keywords]]
  key = "jmr"
  title = "JMR"
  list = "find ~/projects/jmr-quarto -type f -not -path '*/.git/*'"
  run = "xdg-open {item}"
  ```

- [ ] rLauncher: check what dmenu is and whether to build it in. A dmenu mode lets any script show a menu: it pipes in lines,
      you pick one, and the choice is printed back, as in `git branch | rofi -dmenu`. It is rofi's main strength and the
      main thing rLauncher lacks.
  - What there is today: a `[[keywords]]` entry with `list` and `run` is a fixed menu, set in the config and opened from
    the launcher. A script can't open one and wait for the answer.
  - How it could work: `rLauncher --dmenu [--prompt text]` reads stdin, hands the lines to the running copy, waits, prints
    the choice and exits 0, or exits 1 on `Esc`.
  - What changes, in `apps/rlauncher`: `src/main.rs` (`Request`, the new flag), `src/hotkey.rs` and `src/hotkey/linux.rs` (`Remote` and the
    socket, which now carries a short one-way message: it needs the lines in and an answer back), `src/events.rs` (`Mode`)
    and `src/ui/launcher.rs` (show the lines, answer instead of running). The fuzzy search and the list can be reused.
  - First list the scripts that would use it. With none, skip it, or install rofi just for them.
  - Compared (rofi 2.1 supports Wayland officially since 2.0; wofi adds nothing over either):

    | | rLauncher | rofi |
    |---|---|---|
    | Apps | Yes | Yes |
    | File search | My chosen folders, always indexed | Basic file browser |
    | Calculator | Built in | Plugin |
    | Clipboard with images, pastes for you | Built in | Needs other tools |
    | Bitwarden, Todoist, expenses | Built in or already set up | Scripts |
    | Web search keywords | Yes | Scripts |
    | Noctalia colours | Yes | Needs a template |
    | Window switching | No (`SUPER + Tab` does it) | Yes |
    | Menu for any script (dmenu) | No | Yes, its main strength |

- [ ] Add icons to the r apps

## Claude Code

- [ ] Run `/doctor prompt-audit` once. Type it in a Claude Code session here: it checks `CLAUDE.md` and the skills for
  outdated or conflicting instructions.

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
