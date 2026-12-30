# rToday

The day on one screen, in a terminal: the tasks due, Claude Code's sessions, the
projects, the servers and the disks. `Enter` opens each in the app it belongs to.
It replaces opening rTasks, rProjects and rServers in turn to see what needs you.

- **Tasks:** what is overdue or due today in Todoist, the latest first, with the
  project and the time. The last ones are kept, so they show at once and offline.
- **Claude:** each Claude Code session from rAgents, the ones waiting for you
  first, with its last prompt. The plan's limits are in the top line.
- **Projects:** each git repository rProjects lists, with what is not committed,
  not pushed or behind.
- **Servers:** those this machine runs, as rServers sees them.
- **Disks:** how full each one is, yellow from 80% and red from 90%.

It only reads: nothing is ticked off, fetched, started or stopped here.

## Keys

| Key | What it does |
| --- | --- |
| `j` / `k` | Down / up, through every section |
| `h` / `l` | The other column; in one column, the section before / after |
| `1` to `5` | To a section |
| `g` / `G` | To the top / the end |
| `Ctrl + D` / `Ctrl + U` | Half a page down / up |
| `/` | Search: it moves as you type, `Ctrl + J` / `Ctrl + K` go to the next / the one before, `Enter` keeps it, `Esc` goes back |
| `n` / `N` | The next match / the one before |
| `Enter` | Open the task in rTasks, the server in rServers, the project or the session in tmux |
| `r` | Ask everything again |
| `?` | The keys |
| `q`, `Esc`, `Ctrl + C` | Close |

The arrow keys and `Tab` do what `h` `j` `k` `l` do.

## Install

```sh
./install.sh              # build it here
./install.sh --download   # or install the newest build from GitHub
```

It copies `rToday` to `~/.local/lib/rToday` and links it into `~/.local/bin`.
`./install.sh --uninstall` removes both.

From 110 columns it has two columns. The terminal needs 24-bit colour. A source
whose app is not there only leaves its own section empty. The tasks need the
Todoist API token in Bitwarden Secrets Manager, as rTasks does.

## Config

`~/.config/rToday/config.toml`, written from `config.default.toml` on the first
run and read at each start. A mistake in it is named in the bottom line, and the
defaults stand in.

| Option | Default | What it does |
| --- | --- | --- |
| `tasks.query` | `"(overdue \| today) & !assigned to: others"` | Which tasks, as a Todoist filter. |
| `tasks.token` | `"Todoist API token"` | The secret that holds the API token. |
| `disks.paths` | `[]` | The folders whose disks are shown. Empty: every mounted disk but the boot partition. |
| `refresh.seconds` | `60` | How often everything is asked again; five times less often without the focus, and at once when it comes back. At least 10. |
| `open.task` | `"~/.local/bin/rTasks --task {id}"` | What `Enter` runs on a task. |
| `open.servers` | `"~/.local/bin/rServers"` | What `Enter` runs on a server. |

Where the projects are and how one is opened is in rProjects' config, and where
the servers are in rServers'.

`RTODAY_HOME` moves the config and the kept tasks, so a development copy never
touches the real ones.

## How it works

| File | What it holds |
| --- | --- |
| `src/main.rs` | The flags, and the loop: news from the sources and keys in, one picture out |
| `src/sources.rs` | A thread for each source, so a slow one holds back only its own section |
| `src/day.rs` | The sections and their rows, from what the sources last said; pure |
| `src/app.rs` | The cursor, the search and what each key does; pure |
| `src/draw.rs` | The screen, with `ratatui` |
| `src/tasks.rs` | Asking Todoist, the kept copy, and how a due date is said |
| `src/disks.rs` | Which disks are mounted and how full they are, counted as `df` counts |
| `src/open.rs` | What `Enter` runs |
| `src/config.rs`, `src/paths.rs` | The config and where the files are, through `crates/settings` |

## Testing

`cargo test -p rtoday`. `tests/program.rs` runs the program in a pseudo-terminal
of its own with nothing but git on its `PATH`, so it reaches no secret and no
server, and checks that the terminal is as it was after `q` and a kill.
