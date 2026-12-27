# rKeys

A searchable sheet of every key on this desktop, in one window with Vim keys.
It lists three places, each under its own header:

- **Hyprland**: the global binds, in the sections the bind files' `-- N. Name`
  headings make (Apps, Windows, Workspaces, ...).
- **Leader**: the key sequences that start with a tap on Super (`Leader a u`),
  one section per group of the leader table (Apps, Apps › Downloads, Window ›
  Send to workspace, ...).
- **tmux**: the binds with a note (`bind -N "..."`) in the tmux config, after
  the prefix, without it, and in copy mode.

Each key is drawn as key caps: modifiers in their colour, the leader and tmux's
prefix in cyan. Runs of the same bind are one row, as the keybind list showed
them: workspaces `1–9`, the four directions as `H J K L` and the arrows, and
two keys for one action side by side.

It replaces the Noctalia `keybinds` plugin (leader `?`) and the list that
`hypr-keybind-index` printed for it. The keymap (`SUPER + /`), which draws the
binds on a picture of the keyboard, still reads `hypr-keybind-index
--keyboard`.

## Where the keys come from

The same places `hypr-keybind-index` read, so the sheet shows what is really
bound rather than what a file says:

| Place | Keys | Descriptions and sections |
| --- | --- | --- |
| Hyprland | the running Hyprland's `binds` list, through its socket | each bind's description; the section is the heading above the line that writes the description out as a literal (`description = "..."`, or `"Focus " .. dir`, the longest such start winning), in `[hyprland] files` |
| Leader | the same list: the binds in the submaps `leader`, `leader a`, ... | a bind whose description starts with `+` names the group it opens; Esc and BackSpace (close, back) are left out |
| tmux | the config's noted binds; when a server runs, only those it has bound, and its prefix | the note; tmux's own binds have notes too and stay out |

Outside Hyprland its two places say so and tmux is still listed. A running
tmux server is asked for its keys with `list-keys -F`, as `hypr-keybind-index`
asked; a tmux without `-F` (3.4 has none) is asked with `list-keys -N`, one
key table at a time. With no server the config alone says what is bound: rKeys
never starts a tmux server, which would load the whole config, plugins too.
A tmux that has not answered within 2 seconds is given up on, so a hung
server leaves the config to decide instead of holding up the whole sheet.

The sheet is read on a thread when the window opens, and again each time it
comes back into view (the popup key shows it again), so a changed bind shows
without a restart. Enter runs nothing: the sheet only shows the keys.

## Keys

| Key | What it does |
| --- | --- |
| `j` `k`, `↓` `↑`, `Ctrl+j` `Ctrl+k`, `Ctrl+n` `Ctrl+p` | next / previous bind; a count first moves that many (`5j`) |
| `Ctrl+d` `Ctrl+u`, `PageDown` `PageUp` | half a page down / up |
| `gg` `G`, `Home` `End` | first / last bind; `12G` or `12gg` the twelfth |
| `l` `h`, `}` `{`, `→` `←` | next section / back to this section's start, then the one before |
| `]` `[` | next / previous place (Hyprland, Leader, tmux) |
| `/` | search: every word typed, in any order, must be in the bind's description, its keys, its section or its place; the cursor goes to the bind whose words start with what was typed, its first word counting most and words in brackets least, so `/sc` is on "Screenshot region" |
| `Enter` (searching) | keep the results and move through them with the keys above |
| `Ctrl+j` `Ctrl+k`, `↓` `↑` (searching) | move through the results while typing |
| `Ctrl+w` `Ctrl+u` (searching) | delete the last word / clear the line |
| `Esc` | after a count or `g`: drop it; while searching: cancel; with results kept: show everything again; otherwise close |
| `r` | read the keys again |
| `q` | close |

## Flags

| Flag | What it does |
| --- | --- |
| (none) | opens the sheet |
| `--help` | prints the flags |

## Config

`~/.config/rKeys/config.toml`, written from `config.default.toml` on the first
run. A file rKeys cannot read leaves the defaults in place, and the status line
says what was wrong. `~/` in a path is the home folder.

| Option | Default | What it does |
| --- | --- | --- |
| `places` | `["hyprland", "leader", "tmux"]` | the places listed, in this order |
| `[hyprland] files` | `binds.lua`, `host.lua` and `leader.lua` under `~/.config/hypr` | the bind files whose headings make the Hyprland sections; a missing one is skipped |
| `[tmux] files` | `["~/.tmux.conf", "~/.config/tmux/host.conf"]` | the tmux configs whose noted binds are listed; a missing one is skipped |
| `[tmux] program` | `"tmux"` | the tmux program asked for the running server's keys and prefix |

## Install

rKeys is a Rust program drawn with GPUI, like rTasks, so it needs Rust 1.100 or
newer and a Vulkan driver (any Mesa or NVIDIA one). It is a Wayland
program, made for Hyprland.

```sh
./install.sh              # build it here
./install.sh --download   # or install the newest build from GitHub
```

The script builds the optimised program, copies it to `~/.local/lib/rKeys`,
links it into `~/.local/bin` and writes a desktop entry. Run it again after a
change; the running copy is stopped, so the popup key starts the new one.
`./install.sh --uninstall` stops it too and removes the program, the link and
the entry.

The window's class is `rKeys`, so the dotfiles' `popup()` can show and hide it
on a special workspace as it does rTasks. One copy runs per home: starting
rKeys again (the app menu, the launcher) sends `show` on
`$XDG_RUNTIME_DIR/rKeys.sock` and exits, and the running copy shows its window
through Hyprland and reads the sheet again if it is stale, so there is never a
second window under the same class. Closing it ends it, and the popup key
starts it again.

### Trying a build without installing it

```sh
RKEYS_HOME=/tmp/rkeys cargo run -p rkeys
```

`RKEYS_HOME` moves the config and the socket into that folder, so a
development copy leaves the real one alone and never hands its start to it.

## Files

| File | What it holds |
| --- | --- |
| `src/main.rs` | the flags, the loader thread and the window; one running copy per home, through `crates/resident`'s `popup` |
| `src/app.rs` | the window: the places along the top, the sheet, the status line and hints; it owns all state |
| `src/sheet.rs` | the sheet's places, sections and binds, the rows a search leaves, and moving between them |
| `src/hypr.rs` | Hyprland's binds and the leader's, and the headings of the bind files |
| `src/tmux.rs` | tmux's noted binds, its prefix and its key names |
| `src/merge.rs` | runs of the same bind as one row |
| `src/loader.rs` | the thread that reads Hyprland's socket, the files and the tmux server |
| `src/keys.rs` | what each key does |
| `src/footer.rs` | which key hints the bottom row shows |
| `src/config.rs`, `src/paths.rs` | the config, and where it lives, both through `crates/settings` |
| `fixtures/` | copies of parts of the dotfiles' bind files, tmux config and a Hyprland binds list, for the tests |
