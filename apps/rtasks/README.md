# rTasks

Todoist in one small window for Linux, driven by the keys of the
Todoist panel and of rPDF and rView. The lists run down the side (the Inbox,
the projects, the labels and the saved filters, each with its count), the
chosen list's tasks fill the rest, and a status line and a row of key hints sit
along the bottom. It replaces the Todoist desktop app, the `todoist-edge`
Noctalia panel and an old drop-down on Windows, which did the same job three times.

`rTasks --add` opens only a line for one new task, written the way Todoist's
Quick Add reads it (`Pay rent tomorrow 5pm #Home @Bills p1`), with a list to
choose from for `#`, `/`, `@` and `+`, and closes once the task is added. It is its own window, so a hotkey can open it over anything.

`rTasks --task <id>` opens on the task with that Todoist id, selected in the
first list that holds it; rLauncher's `todo` keyword opens a task this way.

One copy runs per home. Starting `rTasks` again, from the app menu,
the launcher or `--task`, hands the start to the running copy through
`$XDG_RUNTIME_DIR/rTasks.sock` and exits; the running copy shows its window
through Hyprland and opens the task asked for. A window waiting on a special
workspace no monitor shows (where the dotfiles' popup key puts it) has that
workspace shown, and one already on screen is focused. `--add` is a window of
its own each time.

## Flags

| Flag          | Does |
| ------------- | ---- |
| (none)        | The lists and their tasks; shows the running copy if there is one |
| `--add`       | Only a line for one new task, in Quick Add's words; closes once it is added |
| `--task <id>` | Opens on the task with that Todoist id, in the first list that holds it |

## Install

rTasks is a Rust program, so it needs [Rust](https://rustup.rs), 1.100 or
newer (`rustup update`): its window is drawn with GPUI, Zed's UI framework,
which an older Rust cannot build. It reads the Todoist token from Bitwarden, so
it also needs Bitwarden's command line tool, `bw`, logged in once with
`bw login` (the vault may be locked; rTasks asks for the master password).

GPUI draws on the graphics card through Vulkan, which any Mesa or NVIDIA driver
provides.

From this folder:

```sh
./install.sh              # build it here
./install.sh --download   # or install the newest build from GitHub
```

The script builds the optimised program, copies it to `~/.local/lib/rTasks`,
links it into `~/.local/bin`, and writes desktop entries for rTasks and for
**New task**, so both are in the app menu and the launcher. Run it again after
a change to update the installed copy: it stops the installed copy if it runs,
so the next start is the new build (a development copy is left alone).
`./install.sh --uninstall` stops it too and removes the program, the link and
the entries.

rTasks is a Wayland program, made for Hyprland. Its window class is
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

- Where something already runs `bw serve` (Noctalia's Bitwarden plugin
  does), rTasks uses it. Where nothing does, rTasks starts it on the same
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

| File                          | What it holds |
| ----------------------------- | ------------- |
| `~/.config/rTasks/config.toml` | The settings below; written with the defaults on the first run |
| `~/.cache/rTasks/cache.json`  | A copy of the last full load, so the window shows the tasks at once, offline too |
| `$XDG_RUNTIME_DIR/rTasks.sock` | Where a later start reaches the running copy, with a lock beside it |

| Option                     | Default               | What it does |
| -------------------------- | --------------------- | ------------ |
| `bitwarden.item`           | `"Todoist API token"` | The Bitwarden item that holds the token |
| `bitwarden.port`           | `8087`                | The port `bw serve` listens on |
| `lists.hidden_projects`    | `[]`                  | Projects left out of the lists, by id (the end of the project's address in Todoist); their tasks still show in labels, filters and search |

A broken config never stops rTasks: the defaults stand in and the status line
says what was wrong, with the line it is on. The running copy reads the config
again each time its window is shown, if it changed, and loads the lists again
to apply it. Every start loads afresh from Todoist; the cache is only a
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
| `a`                                    | Add a task, in Quick Add's words (below)        |
| `e`                                    | Edit the task (below)                           |
| `/`                                    | Search every task                               |
| `Enter` or `o`                         | Open the task in Todoist (the app or the website) |
| `r`                                    | Load again from Todoist                         |
| `Esc`                                  | Clear the search and any message                |
| `q`                                    | Quit, once ticks, changes and a new task still on their way have reached Todoist (10 seconds at most) |

Search finds every task whose name, description, project, section or labels
hold each word typed, in any case, and narrows as you type; `Ctrl + j` and
`Ctrl + k`, or `Down` and `Up`, move through the results meanwhile. `Enter` keeps the results on
screen until `Esc`. While typing a search, a task or the master password,
`Ctrl + w` deletes the last word, `Ctrl + u` clears the line and `Esc` or `Backspace` on an empty line closes it.

## Adding a task

The line reads Todoist's Quick Add words, and colours each one it understands
as it is typed:

| Typed | Gives the task |
| ----- | -------------- |
| `today`, `2day`, `tomorrow 5pm`, `next friday`, `23 dec`, `every monday 9am` | Its due date |
| `#`   | A project, or one of its sections |
| `/`   | A section of the project named, or of the Inbox |
| `@`   | A label; a name that isn't one yet makes a new label |
| `+`   | A person, once a shared project is named |
| `p1` to `p4` | Its priority |
| `//`  | A description, which is everything after it |

`#`, `/`, `@` and `+` open a list that narrows as you type. `Down` and `Up`, or
`Ctrl + j` and `Ctrl + k`, move in it, `Enter`, `Tab` or a click takes a row, and
`Esc` closes only the list. A name typed whole needs no choosing: `Enter` then
adds the task. `Ctrl + t` makes a date plain words again, for a task called
"Read Monday's notes", and a second press makes it a date. The arrows, `Home`,
`End` and `Delete` move and edit inside the line, with `Ctrl` a word at a time.

A date rTasks does not colour is still sent for Todoist to read, unless the
line holds something only rTasks can send: a name with a space, a person, or
words made plain with `Ctrl + t`. When Todoist refuses the task, the line comes
back as it was typed, with the reason in front of it.

## Editing a task

`e` opens the task in place of the list: its name, description, date, priority,
project and section, labels, and the person it is assigned to. `j` and `k` move
through them, `Enter` or a click changes one, and `Esc` goes back to the list.
`o` opens the task in Todoist.

A name or description is typed (`Shift + Enter` starts a new line in a
description), and a date is typed in Todoist's words or chosen; emptied, the
task has none. The others open a list that works as the ones above; `Enter` on a
label adds or removes it and leaves the list open for the next. Only a task in a
shared project can be assigned. Each change is sent as it is made, so there is
nothing to save at the end.

The mouse works too: a click picks a list or a task, a click on a task's circle
ticks it off, and a double click opens it in Todoist.

## What a task shows

Each task shows its circle in its priority's colour (p1 red, p2 orange, p3
blue), its name, and under it the due date, its labels, the person it is
assigned to and where it sits. The
due date reads `Today` or `Tomorrow`, with the time if it has one, or Todoist's
own words (`23 Dec`, `every sunday`), with `↻` when it repeats and in red when
overdue. In a project, subtasks sit indented under their parent and the place
is just the section; in labels, filters and search the place is
`Project › Section › Parent`.

A task ticked off fades at once and goes at the next load; any other change
shows at once. A load already under way when you tick or change a task does
not undo that on screen, and a run of changes is followed by one load,
not one each. If Todoist refuses one, the status line says why and the task
goes back as it was. A due time set in a time zone of its own reads in local
time.

When Bitwarden turns out to be locked while a task or a search is being typed,
the line is kept and the status line says so: Enter on a new task, or `r`
afterwards, asks for the master password.

## How it is put together

| File               | What it holds |
| ------------------ | ------------- |
| `src/main.rs`      | The flags, handing a start to the running copy, the window's options, and waiting for the worker on quit |
| `src/app.rs`       | The window, drawn with GPUI: state, replies, keys and painting |
| `src/worker.rs`    | The thread that does every call to Bitwarden and Todoist, and counts the changes quitting waits for |
| `src/board.rs`     | Pure: the lists, a list's tasks in Todoist's order, search, a task's place and due date |
| `src/changes.rs`   | Pure: ticks and changes to tasks not yet shown back by a load |
| `src/entry.rs`     | Pure: what a new task's line says, the list open under it, and what is sent |
| `src/dates.rs`     | Pure: finding a due date in words, to colour it |
| `src/names.rs`     | Pure: the projects, sections, labels and people a task can be given |
| `src/card.rs`      | Pure: the card a task is edited on, its lists and the change each choice makes |
| `src/line.rs`      | Pure: a typed line with a cursor in it |
| `src/draw.rs`      | Painting a coloured line and a list to choose from |
| `src/keys.rs`      | Pure: what each key does (GPUI's keystrokes are sorted by `crates/viewer`) |
| `src/footer.rs`    | Pure: the key hints for what is on screen |
| `src/cache.rs`     | The last full load, kept for a fresh start |
| `src/instance.rs`  | What a later start asks the running copy, handed over through `crates/resident`'s `popup` |
| `src/config.rs`, `src/paths.rs` | The config, and where every file lives, both through `crates/settings` |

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
subtasks, search, due dates, the keys, how GPUI's key presses are read, what a
new task's line says and lists, and every change the card makes.

The window itself runs under a headless sway, as rView's does, with `grim` for
screenshots and `wtype` for keys. With no graphics card, Mesa's software Vulkan
(lavapipe, in Debian's and Ubuntu's `mesa-vulkan-drivers`) draws it. sway's
headless seat has no pointer, so the mouse is not tested that way. GPUI can also
draw the window with no compositor, clicks included: `HeadlessAppContext` with
`gpui_renderer_wgpu`'s `WgpuHeadlessRenderer`, both behind their `test-support`
features, which bring in too many crates to keep here.
