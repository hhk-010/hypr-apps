# rLauncher

A small keyboard launcher for Linux under Hyprland: open apps, find files and
folders in the folders you choose, do a quick sum, search the web or one site,
and browse what you copied.
It opens as a single search bar where Raycast opens, a little above the middle
of the screen, and grows a list downwards as you type. There is no settings
window; everything is one commented config file.

## Install

rLauncher is a Rust program, so it needs [Rust](https://rustup.rs). From this
folder:

```sh
./install.sh              # build it here
./install.sh --download   # or install the newest build from GitHub
```

It builds the optimised program, copies it to `~/.local/lib/rLauncher`, links it
into `~/.local/bin`, adds a desktop entry with its icon to the app menu and starts it in the
background, so the hotkeys work straight away. Run it again after a change to
update the installed copy. `./install.sh --uninstall` removes all of that and
keeps the config and the clipboard history. See [Hyprland](#hyprland) for
starting it at sign-in.

To try a build without installing it (Cargo builds into the workspace's
`target` folder, two levels up):

```sh
cargo build --release
../../target/release/rLauncher
```

## Command line

Starting rLauncher by hand opens the launcher. From then on it stays in the
background and the hotkeys bring it up. Starting it again, or with a flag, talks
to the copy that is already running:

| Command                  | What it does                                    |
| ------------------------ | ----------------------------------------------- |
| `rLauncher`              | Open the launcher, starting rLauncher if needed |
| `rLauncher --launcher`   | The same, said outright                         |
| `rLauncher --clipboard`  | Open the clipboard history                      |
| `rLauncher --background` | Start without opening the window, as at sign-in |
| `rLauncher --quit`       | Stop the running copy                           |

The flags let another tool own the keys: bind a key in Hyprland's
config to `rLauncher --clipboard` and set that hotkey to `""` in the config.

## Keys

| Keys                           | Action                                      |
| ------------------------------ | ------------------------------------------- |
| `Alt + Space`                  | Open or close the launcher                  |
| `Alt + Shift + V`              | Open or close the clipboard history         |
| `Up`, `Down`, `Ctrl + J/K/N/P` | Move the selection                          |
| `Page Up`, `Page Down`         | Move the selection by six rows              |
| `Tab`                          | Switch between apps and clipboard           |
| `Enter`                        | Open, copy the result, or paste the entry   |
| `Ctrl + Enter`                 | Show a file in its folder, or copy an entry |
| `Shift + Enter`                | Copy a login's code, or add a typed task    |
| `Alt + Enter`                  | Search the web for what you typed           |
| `Ctrl + Space`                 | Pick a clipboard entry, or put it back      |
| `Ctrl + D` or `Ctrl + Delete`  | Delete the clipboard entry, or the picked   |
| `Backspace` in an empty query  | Leave the keyword in use                    |
| `Esc`                          | Drop the picks, clear the query, then close |

Both hotkeys are set in the config. The footer of the window shows what the keys
do with the selected row. Typing a `/` searches whole paths, so
`docs/rep` finds `~/Docs/Report.pdf`.

The launcher also lists its own commands:

| Command                 | What it does                                  |
| ----------------------- | --------------------------------------------- |
| Clipboard History       | Browse and paste what you copied              |
| Clear Clipboard History | Forget everything copied so far               |
| Open rLauncher Config   | Edit hotkeys, search folders and colours      |
| Reindex Apps and Files  | Scan the search folders again now             |
| Quit rLauncher          | Stop rLauncher until it is started again      |
| Lock                    | Lock the screen and keep every app open       |
| Suspend                 | Save power until a key is pressed             |
| Restart                 | Close every app and start the PC again        |
| Shut Down               | Close every app and turn the PC off           |
| Sign Out                | Close every app and leave Hyprland            |
| Empty Trash             | Delete everything in it for good, every drive |

Suspend, Restart and Shut Down go through `systemctl`, Sign Out ends Hyprland,
and Empty Trash uses `gio trash --empty` and otherwise empties the Trash in your
home folder. Lock runs `loginctl lock-session`, which asks whatever locks the screen
for the session to do so: hypridle's `lock_cmd`, or the shell's lock screen if
it listens for that.

The ones that cannot be undone (Clear Clipboard History, Restart, Shut Down,
Sign Out and Empty Trash) ask first and run on a second `Enter`; anything else
you do in between takes the question back. An app that holds one of systemd's
inhibitor locks can still object to Restart and Shut Down; Sign Out ends every
app at once.

## Commands from other programs

Another program can list its commands for the launcher in a JSON file. Each one
is found by name, and by its subtitle too, so `toggle` lists a whole group. Its
keys are drawn beside it, so a command whose shortcut you forgot shows it, and
`Enter` runs its command line. This is the file rLauncher reads by default:

```toml
[commands]
files = ['~/.config/leader-keys/commands.json']
```

A file holds a list of commands; `subtitle` and `keys` may be left out:

```json
{
  "commands": [
    {
      "title": "Pomodoro start / pause",
      "subtitle": "toggle",
      "keys": ["t", "p"],
      "command": "~/.local/bin/run-leader-command t p"
    }
  ]
}
```

`command` is a line for `sh`, so quote a path with spaces as you
would in a terminal.

A file is read again when the window opens after it changed. One that does not
exist lists nothing, and one that cannot be read lists nothing and says why in
the log. These commands only show up for a search, never among the suggestions.

## Config

The config lives at `~/.config/rLauncher/config.toml`. rLauncher writes it on
first run with every option explained; [config.default.toml](config.default.toml)
is that file. Run **Open rLauncher Config** from the launcher to edit it.

An edit takes effect the next time the window opens, hotkeys included. A mistake
never stops rLauncher: it falls back to the defaults and names the problem and
its line in a banner at the top of the window.

To search another folder, add it to `folders`. This is the option that matters
most:

```toml
[files]
folders = ['~/Projects', '~/Documents', '~/Downloads']
max_depth = 5
exclude = [".git", "node_modules", "target", "*.tmp"]
```

Only these folders are ever read. They are scanned at start, every
`refresh_minutes`, and each time the window opens, so a file saved a moment ago
is found.

The window is compact by default: a search bar that grows to fit its results.
Set `compact = false` under `[window]` to have it always open at full height,
listing your most used apps.

The highlight glides between rows, the first results fade in, and the window
grows and shrinks with Hyprland's animation for moved windows (`windowsMove`, or
`windows` without one), so its speed is set in Hyprland's config. Set
`animations = false` under `[window]` for none of it.

The colours follow the system, read again each time the window opens: Noctalia's
palette when Noctalia writes it for rLauncher (see [Hyprland](#hyprland)), else the desktop's light or dark preference and accent from GNOME's settings,
which Noctalia keeps in step. The colours under `[theme]` are the dark look
when the system names only light or dark; set `follow_system = false` to use
them as they are:

```toml
[theme]
follow_system = false
background = "#1a1b26"
accent = "#7aa2f7"
```

## Calculator

Type a sum and its result is the first row. `Enter` copies it.

| You type               | Result       |
| ---------------------- | ------------ |
| `2 + 3 * 4`            | 14           |
| `120 - 15%`            | 102          |
| `18% of 250`           | 45           |
| `2 ^ 10` or `2 ** 10`  | 1,024        |
| `10 % 3` or `10 mod 3` | 1            |
| `sqrt(2) * pi`         | 4.4428829382 |
| `1,250,000 / 4`        | 312,500      |
| `12k + 7.5k`           | 19,500       |
| `3 x 4`                | 12           |
| `5!`                   | 120          |

It knows `+ - * / ^`, `x` and `×` for times, brackets, percentages, `!` for a
factorial, the constants `pi` and `e`, and the functions `sqrt`, `abs`,
`round`, `floor`, `ceil`, `sin`, `cos`, `tan`, `ln` and `log` (base ten). Angles
are in radians. Commas may set thousands apart, and `k` after a number means
thousands, as in the expense notes. A number on its own is not a sum, so typing
`2024` still only searches. It does no unit or currency conversions.

## Web search

The last row of every search looks up what you typed in your default browser,
and `Alt + Enter` does the same from any row. An address such as
`https://github.com` or `www.example.com` is opened instead of searched for. The
search engine is one line in the config:

```toml
[web]
search_url = "https://duckduckgo.com/?q={query}"
```

## Keywords

A keyword and a space search one place only: `gg rust` searches Google, `yt
lofi` YouTube, `file report` only your files, and `power` lists the battery's
charge and time left above Lock, Suspend, Restart, Shut Down and Sign Out. `nvim` lists the git
repositories under `~/Projects` and opens the chosen one in Neovim, and `tmux`
lists tmux's sessions and attaches to one. The keyword then sits in the search bar as a chip, and
`Backspace` in the empty query takes it away again. Each keyword is also a row
of its own, found by its key or its title, so typing `youtube` lists it with
the keys to type next time, and `Enter` on it starts it. A `?` on its own
lists every keyword.

Raycast works this way too. Noctalia's launcher starts its modes with a slash
instead, but in rLauncher a slash already searches whole paths.

Keywords are `[[keywords]]` tables at the end of the config. A config that
lists any replaces the default ones, so keep those you want:

```toml
[[keywords]]
key = "gh"
title = "GitHub"
url = "https://github.com/search?q={query}&type=repositories"
```

| Field   | What it is                                                                                                 |
| ------- | ---------------------------------------------------------------------------------------------------------- |
| `key`   | What you type before the space; one word, used by one keyword                                              |
| `title` | What the chip in the search bar says                                                                       |
| `url`   | A web address with `{query}` where the words go                                                            |
| `scope` | `apps`, `files`, `commands`, `power`, `passwords` or `tasks`, searched on their own                        |
| `list`  | A command line that prints one item a line                                                                 |
| `run`   | With `list`, the command line that opens an item at `{item}`; alone, one handed what you type at `{query}` |
| `hint`  | Words for the empty search bar, such as an example of what to type                                         |

A keyword has a `url`, a `scope`, a `list` and a `run`, or a `run` alone.
With nothing typed after it, a `scope` lists what it holds: the apps, the commands, or the files
you have opened before, most opened first. A `list` lists every line its
command prints, the ones opened most first.

A `list` runs through `sh`, on a thread of its own and again each time the keyword starts, so tmux's sessions are always the
current ones. The item reaches `run` quoted, and a line that is a full path is
shown as a name and its folder. If the command prints nothing and fails, the
window shows what it said. A list stops at 10,000 lines, and a command still
running after 10 seconds is stopped with what it printed so far. The two
defaults open a new Ghostty window; change that in `run` if your
terminal is another:

```toml
[[keywords]]
key = "nvim"
title = "Projects"
list = "find ~/Projects -maxdepth 3 -name .git -prune -printf '%h\\n'"
run = "ghostty --working-directory={item} -e nvim"

[[keywords]]
key = "tmux"
title = "tmux sessions"
list = "tmux list-sessions -F '#S'"
run = "ghostty -e tmux attach -t {item}"
```

A `run` on its own is handed what you type after the keyword, quoted as one
word, when you press `Enter`. rLauncher waits for it on a thread and keeps the
window open: once it has worked, what you typed is cleared and the last line it
printed shows under the search bar, so the next one can be typed straight
away; if it fails, what you typed stays and the window shows what it said on
stderr. A command still running after 30 seconds is stopped, and the window
says it took too long. This notes an expense in the vault:

```toml
[[keywords]]
key = "spend"
title = "Expenses"
hint = "12k food lunch, or 5 USD tech cable"
run = "python3 ~/projects/vault/.claude/scripts/expenses.py add \"$(date +%F)\" {query}"
```

## Passwords and tasks

`pw` searches your Bitwarden vault and `todo` your Todoist tasks.
The vault is reached through `bw serve`, the Bitwarden CLI's local API, on the
port set under `[bitwarden]`; rLauncher starts it if nothing answers (log in
once with `bw login`). A locked vault turns the search bar into a masked line
for the master password, and `Enter` sends it to `bw serve` and nowhere else.
While the vault is open any program on this machine can read it, so rLauncher
closes it `lock_after_minutes` after `pw` was last used, and when it quits.

| Keys            | In `pw`                 | In `todo`                                  |
| --------------- | ----------------------- | ------------------------------------------ |
| `Enter`         | Copy the password       | Tick the task off                          |
| `Ctrl + Enter`  | Copy the username       | Open the task in rTasks                    |
| `Shift + Enter` | Copy the one-time code  | Add what you typed as a new task           |
| `Alt + Enter`   | Type the login          |                                            |

A login is found by its name, username or web address. A copy closes the
window; it is marked private, so rLauncher's own history and other clipboard
managers that respect the mark leave it out, and it is taken off the clipboard
after `clear_after_seconds` unless something else was copied since.

`Alt + Enter` hides rLauncher and types the username, `Tab` and the password
into the window it was opened from, with `wtype`, so click the username box
first. It does not press `Enter`, and types nothing if another window takes the
keyboard.

`todo` lists every open task, and with nothing typed the ones due today or
overdue. Ticking one off or adding one keeps the window open for the next. A
new task is read the way Todoist's quick add reads it, so `call mum tomorrow
#Home` lands in Home with a date. The Todoist token is read from the
secret `todoist_item` in Bitwarden Secrets Manager, as rTasks does (its README
says how to set that up), and is kept in memory only. It needs no master
password.

```toml
[bitwarden]
port = 8087
lock_after_minutes = 10
clear_after_seconds = 30
todoist_item = "Todoist API token"
```

## Clipboard history

rLauncher records text, pictures, and files copied in a file manager,
which covers PDFs, documents and anything else: for files it keeps the
paths, not copies.
`Enter` puts the entry back on the clipboard and pastes it into the window you
came from.

`Ctrl + Space` picks several entries, from different searches too, and each
shows its number. `Enter` then pastes them all in that order, `Ctrl + Enter`
copies them and `Ctrl + D` deletes them; a click picks one more. A clipboard
holds one copy, so how they go depends on what they are:

| Picked                      | `Enter`                                          | `Ctrl + Enter`             |
| --------------------------- | ------------------------------------------------ | -------------------------- |
| Only text                   | One paste, each on a line of its own             | The same text              |
| Only files and pictures     | One paste of files, a picture as its stored file | The same files             |
| Text with files or pictures | One paste after another                          | Text, with the files' paths |

Between two pastes rLauncher waits until the program has read the first, at most
two seconds, and it stops if another window takes the keyboard. What a program
does with each is up to it: a plain text editor gets a picture's path. Kitty asks
before a paste of several lines into a program that does not mark pastes, such as
`cat`, and the pastes after the first are lost to that question.

- History is stored unencrypted in `~/.local/share/rLauncher/clipboard`. Set
  `enabled = false` under `[clipboard]` to record nothing.
- Copies that a password manager marks as private are skipped.
- Copying the same thing again moves it to the top instead of repeating it.
- A picture goes back on the clipboard as an image, as its stored file and as
  that file's path in text. A terminal pastes only text, so there `Enter` pastes
  the path, which Claude Code turns into an attached image.
- It watches the clipboard through the wlr-data-control protocol,
  which Hyprland offers. A Wayland clipboard holds no data of its own, so an
  entry put back stays pasteable while rLauncher runs.

## Where things are kept

| What                    | Where                                    |
| ----------------------- | ---------------------------------------- |
| Config                  | `~/.config/rLauncher/config.toml`        |
| Clipboard history       | `~/.local/share/rLauncher/clipboard`     |
| How often you open what | `~/.local/share/rLauncher/usage.json`    |
| Problems, if any        | `~/.local/share/rLauncher/rLauncher.log` |

`XDG_CONFIG_HOME` and `XDG_DATA_HOME` move them as usual.

Setting the `RLAUNCHER_HOME` environment variable moves all of it into that one
folder and makes the copy independent of the real one. Use it to try a change
without touching your config, history or running instance.

## Tests

```sh
cargo test                                   # unit tests and the program tests
cargo test --test program                    # only the program tests
cargo test -- --ignored                      # the real clipboard
cargo clippy --all-targets -- -D warnings
```

The unit tests sit at the bottom of each file in `src`.

[tests/program.rs](tests/program.rs) starts the built `rLauncher` the way
sign-in, a hotkey tool and `--quit` do, and checks what a user would see: the
first run writes the config, a second start hands over to the running copy,
`--quit` stops it, and a broken config does not stop it. Each copy gets its own
`RLAUNCHER_HOME`, so it runs beside the copy in everyday use without touching
its config, history or messages. Most also get a config with the hotkeys,
folders and clipboard switched off; the two that test the first run and a broken
config run on the defaults for the second they are up. The copies stay hidden.
Under Hyprland those two bind the default hotkeys while they run, one at a time,
and check that no bind of theirs is left once they have quit.

The program tests need a Wayland session to open the window in and
pass without one, saying so. The ignored one copies with `wl-copy`, which
replaces whatever is on the clipboard.

## How it is put together

What talks to Hyprland, the desktop or a file format of theirs sits in a folder
named after the file that uses it: `apps.rs` holds the part that is pure, and
`apps/linux.rs` reads the desktop entries. The same goes for `battery`,
`hotkey`, `icons`, `system_theme` and `window`.

| File or folder         | Job                                                   |
| ---------------------- | ----------------------------------------------------- |
| `src/main.rs`          | Command line, and handing over to a running copy      |
| `src/config.rs`        | The config file, its defaults and its error messages  |
| `src/paths.rs`         | Where every file is kept                              |
| `src/apps.rs`          | Installed apps, from their desktop entries            |
| `src/files.rs`         | Walking the search folders                            |
| `src/indexer.rs`       | Background thread that keeps apps and files fresh     |
| `src/command_files.rs` | Commands other programs list in JSON files            |
| `src/search.rs`        | Fuzzy ranking of apps, files and commands             |
| `src/calculator.rs`    | The sums typed into the launcher                      |
| `src/web.rs`           | The row that takes a query to the browser             |
| `src/keywords.rs`      | Keywords: reading them, typing them, what they list   |
| `src/accounts.rs`      | Bitwarden and Todoist, for `pw` and `todo`            |
| `src/item.rs`          | A result row and its kinds                            |
| `src/usage.rs`         | How often each item is opened                         |
| `src/shell.rs`         | Opening apps, files, folders and addresses            |
| `src/system.rs`        | Lock, suspend, restart, shut down, sign out, Trash    |
| `src/battery.rs`       | The battery's charge and time left, for `power`       |
| `src/startup.rs`       | Starting at sign-in                                   |
| `src/system_theme.rs`  | The system's colours, light or dark, and its accent   |
| `noctalia/`            | The template Noctalia fills in with its palette       |
| `src/clipboard/`       | Reading, storing, joining and writing entries          |
| `src/hotkey.rs`        | Global hotkeys and messages from a second process     |
| `src/events.rs`        | The messages every thread sends the window            |
| `src/log.rs`           | The log file, and panics written to it                |
| `src/icons.rs`         | Fetching icons on a background thread                 |
| `src/window.rs`        | Placing, showing and hiding the window, and pasting   |
| `src/ui/`              | The window: the two views, drawing, keys              |
| `icon.svg`             | The icon in the app menu and the launcher             |
| `install.sh`           | Building, installing, updating and uninstalling       |

Two choices are worth knowing before changing the window or the clipboard code;
[Hyprland](#hyprland) has the rest:

- **The window is resized to fit what it shows.** The size is asked for whenever
  the wanted one changes and arrives a frame later, so the list is drawn only
  once the window has room for it.
- **The clipboard is read 150 ms after it changes**, not at once, so a
  burst of copies is recorded once, as its final state.

While hidden and idle rLauncher hands the memory it no longer uses back to the
system until the next hotkey press.

## Hyprland

rLauncher is made for Hyprland 0.57 or later, whose config and socket
speak Lua, on Wayland only. It talks to Hyprland through its socket, so nothing
needs adding to Hyprland's config for it to work:

- **Hotkeys.** A Wayland program cannot grab keys, so rLauncher asks Hyprland
  to bind each hotkey to `rLauncher --launcher` or `rLauncher --clipboard`,
  which hands over to the running copy through a socket in
  `$XDG_RUNTIME_DIR`. A lock beside the socket keeps two copies started at
  once, by two quick presses, from both going on to run. A reload of
  Hyprland's config drops such binds, so rLauncher listens for reloads and
  binds them again. The binds outlive rLauncher, so after Quit the hotkey
  starts it again. Each bind is described
  as rLauncher's, so a restart replaces the binds it made before instead of
  adding a second set, which would toggle the window twice per key press. A key
  that something else has bound, in `hyprland.lua` or by another copy, is left
  alone and named in a banner. A copy with its own
  `RLAUNCHER_HOME` takes its binds away when it quits. To bind the keys
  yourself, set both hotkeys to `""` and add to `hyprland.lua`:

  ```lua
  hl.bind("ALT + space", hl.dsp.exec_cmd("rLauncher --launcher"))
  hl.bind("ALT + SHIFT + v", hl.dsp.exec_cmd("rLauncher --clipboard"))
  ```

  Write the full path, `~/.local/bin/rLauncher`, if that folder is not on the
  `PATH` Hyprland was started with.

- **Hiding.** Wayland has no way for a program to hide its own window, so
  rLauncher keeps it on the special workspace `special:rlauncher` while it is
  closed and moves it onto the workspace under the mouse to open it, floating,
  where Raycast would put it. When another special workspace (a scratchpad) is
  showing there, it opens on that one, so the scratchpad stays on screen. A
  window rule, added at start and after each reload, puts it in `special:rlauncher` from the
  moment it appears. A hidden window gets no frames, so the thread that hears
  the hotkey moves it rather than waiting for the window's own thread.
- **Opening things.** Apps come from the desktop entries in the XDG data
  folders, as in any app menu, and are started by Hyprland, so they get the
  session's environment and live on when rLauncher quits. Files, folders and
  addresses go to `xdg-open`; showing a file in its folder asks the file
  manager over D-Bus.
- **Pasting** sends Ctrl+V to the window you came from, or Ctrl+Shift+V when
  it is a terminal.
- **Icons** come from your icon theme: each one GNOME's settings, GTK, KDE and
  qt6ct name, in that order, passing over any that is not installed (off GNOME
  its setting often names one), then Adwaita, breeze and hicolor. A file shows
  the icon of its MIME type, which its extension gives; a type the theme has no
  icon for shows the icon of the type it is a kind of (Quarto's shows
  Markdown's), and a file whose extension no type claims is read, to show a
  text icon or a data one. To give an extension a type, describe it in a file
  in `~/.local/share/mime/packages` and run `update-mime-database
  ~/.local/share/mime`. The font is the one fontconfig gives for `sans-serif`, and for
  `monospace` in the preview of copied text; a change shows the next time the
  window opens.
- **Colours** come from Noctalia's palette, wallpaper colours included. Noctalia
  keeps no file of its palette for other programs; it fills in templates
  instead, each time the palette or the light or dark mode changes. The install
  script puts rLauncher's template beside the program, and one entry in
  Noctalia's config turns it on:

  ```toml
  [theme.templates.user.rlauncher]
  input_path  = "~/.local/lib/rLauncher/noctalia-template.toml"
  output_path = "$XDG_CONFIG_HOME/rLauncher/system-colours.toml"
  ```

  rLauncher reads `system-colours.toml` each time its window opens, so a new
  palette shows the next time you open it. Without the entry it follows the
  desktop's light or dark preference, which Noctalia sets when its sync of the
  colour scheme is on. The template is [noctalia/rlauncher.toml](noctalia/rlauncher.toml).

To start rLauncher at sign-in, either set `start_at_login = true`, which writes
an XDG autostart entry that uwsm or `dex -a` runs, or start it from
`hyprland.lua`:

```lua
hl.on("hyprland.start", function()
  hl.exec_cmd("rLauncher --background")
end)
```

Outside Hyprland rLauncher still runs on a Wayland compositor with the
data-control protocol, such as sway, but cannot hide its window or bind keys.
