# rTasks

Todoist in one small window for Windows and Linux, driven by the keys of the
Todoist panel and of rPDF and rView. The lists run down the side (the Inbox,
the projects, the labels and the saved filters, each with its count), the
chosen list's tasks fill the rest, and a status line and a row of key hints sit
along the bottom. It replaces the Todoist desktop app, the `todoist-edge`
Noctalia panel and the Windows drop-down, which did the same job three times.

`rTasks --add` opens only a line for one new task, written the way Todoist's
Quick Add reads it (`Pay rent tomorrow 5pm #Home @Bills p1`), and closes once
the task is added. It is its own window, so a hotkey can open it over anything.

`rTasks --task <id>` opens on the task with that Todoist id, selected in the
first list that holds it; rLauncher's `todo` keyword opens a task this way.

On Linux one copy runs per home. Starting `rTasks` again, from the app menu,
the launcher or `--task`, hands the start to the running copy through
`$XDG_RUNTIME_DIR/rTasks.sock` and exits; the running copy shows its window
through Hyprland and opens the task asked for. A window waiting on a special
workspace no monitor shows (where the dotfiles' popup key puts it) has that
workspace shown, and one already on screen is focused. `--add` is a window of
its own each time.

## Install

rTasks is a Rust program, so it needs [Rust](https://rustup.rs), 1.100 or
newer (`rustup update`): its window is drawn with GPUI, Zed's UI framework,
which an older Rust cannot build. It reads the Todoist token from Bitwarden, so
it also needs Bitwarden's command line tool, `bw`, logged in once with
`bw login` (the vault may be locked; rTasks asks for the master password).

GPUI draws on the graphics card: through Direct3D 11 on Windows, and through
Vulkan on Linux, which any Mesa or NVIDIA driver provides. On Windows, building
also needs MinGW's `windres` on `PATH` (it comes with the gcc that ring already
needs), to embed the manifest that keeps the window sharp on a scaled screen.

### Windows

From this folder:

```powershell
.\install.ps1
```

The script builds the optimised program, copies it to
`%LOCALAPPDATA%\Programs\rTasks` and adds Start Menu shortcuts for rTasks and
for **New task** (`rTasks --add`). Run it again after a change to update the
installed copy; close rTasks first, since an open copy locks its program file.
`.\install.ps1 -Uninstall` removes the program and the shortcuts.

### Linux

From this folder:

```sh
./install.sh
```

The script builds the optimised program, copies it to `~/.local/lib/rTasks`,
links it into `~/.local/bin`, and writes desktop entries for rTasks and for
**New task**, so both are in the app menu and the launcher. Run it again after
a change to update the installed copy; an open rTasks keeps running the old one.
`./install.sh --uninstall` removes the program, the link and the entries.

On Linux rTasks is a Wayland program, made for Hyprland. Its window class is
`rTasks`, and the add window's is `rTasks-add`, so a window rule can float and
centre the add window, and the dotfiles' `popup()` can show and hide the main
one as it does rPDF.

### Trying a build without installing it

```sh
RTASKS_HOME=/tmp/rtasks cargo run -p rtasks
cargo run -p rtasks -- --add
```

`RTASKS_HOME` moves the config and the cache into that folder, so a
development copy leaves the real ones alone.

## The token

The Todoist API token (Todoist: Settings > Integrations > Developer) lives in
Bitwarden, in an item named `Todoist API token`: a Login with the token as its
password, or a Secure Note holding just the token. rTasks reads it through
`bw serve`, Bitwarden's local API on `127.0.0.1:8087`:

- Where something already runs `bw serve` (Noctalia's Bitwarden plugin does on
  Linux), rTasks uses it. Where nothing does, rTasks starts it on the same
  port, in the background, where it keeps running after rTasks closes.
- A locked vault shows a line for the master password. It goes only to
  `bw serve` on this machine, which then stays unlocked for everything that
  uses it, until Bitwarden locks itself again.
- A logged-out `bw` cannot be fixed from a window: rTasks says to run
  `bw login` in a terminal.
- An item added since `bw` last synced is found after one sync, which rTasks
  asks for when the item is missing.

The token stays in memory only, never in a file. When Todoist turns it down
(it was changed), rTasks reads it from Bitwarden again once.

## Config and cache

| File                                                             | What it holds |
| ---------------------------------------------------------------- | ------------- |
| `%APPDATA%\rTasks\config.toml`, `~/.config/rTasks/config.toml`    | The settings below; written with the defaults on the first run |
| `%LOCALAPPDATA%\rTasks\cache.json`, `~/.cache/rTasks/cache.json`  | A copy of the last full load, so the window shows the tasks at once, offline too |
| `$XDG_RUNTIME_DIR/rTasks.sock` (Linux)                            | Where a later start reaches the running copy, with a lock beside it |

| Option                     | Default               | What it does |
| -------------------------- | --------------------- | ------------ |
| `bitwarden.item`           | `"Todoist API token"` | The Bitwarden item that holds the token |
| `bitwarden.port`           | `8087`                | The port `bw serve` listens on |
| `lists.hidden_projects`    | `[]`                  | Projects left out of the lists, by id (the end of the project's address in Todoist); their tasks still show in labels, filters and search |

A broken config never stops rTasks: the defaults stand in and the status line
says what was wrong. Every start loads afresh from Todoist; the cache is only a
head start, and the window shows **syncing…** until the load is done. Coming
back to the window after a minute or more loads again.

## Keys

A digit jumps to that list, as in the Todoist panel, so keys take no counts.

| Keys                                   | Action                                          |
| -------------------------------------- | ----------------------------------------------- |
| `j` `k`, `Down` `Up`, `Ctrl + j` `Ctrl + k`, `n` `N` | Next or previous task             |
| `Ctrl + d` `Ctrl + u`, `Page Down` `Page Up` | Half a screen of tasks down or up         |
| `gg` or `Home`, `G` or `End`           | First or last task                              |
| `h` `l`, `Left` `Right`                | Previous or next list                           |
| `1` to `9`                             | The list with that number                       |
| `x`                                    | Tick the task off                               |
| `t` then `1` to `9`                    | Add or remove that label; the status line lists them |
| `a`                                    | Add a task, in Quick Add's words                |
| `/`                                    | Search every task                               |
| `Enter` or `o`                         | Open the task in Todoist (the app or the website) |
| `r`                                    | Load again from Todoist                         |
| `Esc`                                  | Clear the search and any message                |
| `q`                                    | Quit                                            |

Search finds every task whose name, description, project, section or labels
hold each word typed, in any case, and narrows as you type; `Ctrl + j` and
`Ctrl + k` move through the results meanwhile. `Enter` keeps the results on
screen until `Esc`. While typing a search, a task or the master password,
`Ctrl + u` clears the line and `Esc` or `Backspace` on an empty line closes it.

The mouse works too: a click picks a list or a task, a click on a task's circle
ticks it off, and a double click opens it in Todoist.

## What a task shows

Each task shows its circle in its priority's colour (p1 red, p2 orange, p3
blue), its name, and under it the due date, its labels and where it sits. The
due date reads `Today` or `Tomorrow`, with the time if it has one, or Todoist's
own words (`23 Dec`, `every sunday`), with `↻` when it repeats and in red when
overdue. In a project, subtasks sit indented under their parent and the place
is just the section; in labels, filters and search the place is
`Project › Section › Parent`.

A task ticked off fades at once and goes at the next load; a label added or
removed shows at once. If Todoist refuses either, the status line says why and
the task goes back as it was.

## Tests

```sh
cargo test -p rtasks
cargo clippy -p rtasks --all-targets -- -D warnings
```

The tests need no Todoist account and no Bitwarden: `crates/fake-server` stands in
for both on a local port and keeps what it was sent. They cover the API calls
(paging, the token header, a turned-down token), reading the token from
Bitwarden (a missing item, a locked vault, unlocking), the worker thread's
order of replies and its cache, and, without a window, the lists, their order,
subtasks, search, due dates, the keys and how GPUI's key presses are read.

The window itself runs under a headless sway, as rView's does, with `grim` for
screenshots and `wtype` for keys. With no graphics card, Mesa's software Vulkan
(lavapipe, in Debian's and Ubuntu's `mesa-vulkan-drivers`) draws it. sway's
headless seat has no pointer, so the mouse is not tested that way.
