# rProjects

Every project and what git says about it, in one popup. Each git repository
`tmux-sessionizer` would offer is a row with its branch, how many changes are
uncommitted, how many commits no remote has yet, and how far it is behind its
upstream, with its last commit under it. Projects with a Claude Code session
are marked, from rAgents' state file, and one waiting for an answer is
highlighted. Enter opens the project in tmux exactly as `tmux-project open`
does, by running it.

It replaces `tmux-sessionizer` for picking a project, and the bar's `repos.py`:
`rProjects --status` prints the same JSON, to the byte, so `repos.luau` draws
it unchanged.

Linux only, for Hyprland with the Noctalia shell. On other systems it builds as
a stub that says so, so the workspace still builds for the older apps' Windows
copies.

## Install

```sh
./install.sh
```

The script builds the optimised program, copies it to `~/.local/lib/rProjects`,
links it into `~/.local/bin` and writes a desktop entry. Run it again after a
change; the running copy is stopped, so the popup key starts the new one.
`./install.sh --uninstall` stops the running copy and removes the program, the
link and the entry.

rProjects draws with GPUI, Zed's UI framework, as rTasks does, so building it
needs Rust 1.100 or newer and running it needs Vulkan (any Mesa or NVIDIA
driver). It reads git through `git` and opens projects through the dotfiles'
`tmux-project`.

### Trying a build without installing it

```sh
RPROJECTS_HOME=/tmp/rprojects cargo run -p rprojects
RPROJECTS_HOME=/tmp/rprojects cargo run -p rprojects -- --status
```

`RPROJECTS_HOME` moves the config and the running copy's socket into that
folder, so a development copy neither reads the real config nor hands its start
to the real running copy.

## Flags

| Flag | What it does |
| --- | --- |
| (none) | Opens the popup, or shows the running copy's and has it read every project again. |
| `--status` | Reads every project at once, prints `{"repos": [{"name", "branch", "changed", "unpushed"}, …]}` as `repos.py` did, and exits. Nothing is fetched. |
| `--help` | Says the above. |

## Keys

| Key | What it does |
| --- | --- |
| `j` / `k`, Down / Up, Ctrl+j / Ctrl+k | Next / previous project; a count first moves that many (`5j`). |
| `gg` / `G`, Home / End | First / last project; `3G` or `3gg` the third. |
| Ctrl+d / Ctrl+u, PageDown / PageUp | Half a screen down / up. |
| Enter, `o`, a double click | Opens the project in tmux: `tmux-project open <session> <folder>`, after going to the Code workspace, then focuses the Code window, which hides the popup. |
| `a` | Goes to the project's Claude Code session, the waiting one first, as rAgents' popup does: its tmux window and pane are chosen, then that pane's session is opened as Enter opens one. |
| `w` | The next project with a session waiting for an answer, going round. |
| `/` | Searches: every word typed must be in the name, the branch or the folder. Enter keeps the results, Ctrl+j / Ctrl+k move under the line, Ctrl+u clears it, Esc drops it. |
| `f` | Fetches the selected project's remotes (`git fetch --all --prune`), then reads it again. |
| `F` | Fetches every project's. |
| `r` | Looks for the projects again and reads them all. |
| Esc | Drops a count or `g` being typed; else clears the search or a message; with none of them, closes. |
| `q` | Closes. |

## What a row says

| Mark | Meaning |
| --- | --- |
| `main` | The branch checked out; `(detached)` without one. |
| `3 changed` | Lines of `git status`: changed, staged and untracked files. |
| `↑2` | Commits on any branch that no remote-tracking branch holds, as `repos.py` counts them; never shown for a repository with no remote. |
| `↓1` | Commits the branch's upstream has and the branch does not, as of the last fetch. |
| `clean` | None of the three. |
| `● Claude waiting +1` | The project's most urgent Claude Code session and how many more it has. A waiting one also tints the row and draws a bar down its left. |
| `2h ago  Fix the footer` | The last commit, under the folder; `no commits yet` in a repository just made. |
| `can't read` | git could not read the repository, or took longer than `git.read_timeout_seconds`; why is under the name. |

The header counts the projects, those with work not yet on a remote (what the
bar counts), those behind, and the sessions waiting.

## Config

`~/.config/rProjects/config.toml`, written from `config.default.toml` on the
first run and read at each start. The running copy reads it again each time
its window is shown, if it changed, and looks for the projects again under its
roots; only `git.threads` waits for the next start. A mistake in it never stops
rProjects: the defaults stand in and the status line says what was wrong, with
the line it is on.

| Option | Default | What it does |
| --- | --- | --- |
| `projects.roots` | `["~/projects", "~/linux-dotfiles"]` | The folders whose repositories are the projects, as `tmux-sessionizer` looks in them. A root that is a repository itself counts too. |
| `projects.depth` | `2` | How far below a root to look, as `fd -d 2` does; hidden folders and links are left out, as `fd` leaves them out. |
| `git.threads` | `6` | How many repositories are read, or fetched, at once. At least two: a fetch never takes the last thread, so the counts keep coming. |
| `git.read_timeout_seconds` | `10` | A git command reading a repository is stopped after this, and the row says so. |
| `git.fetch_timeout_seconds` | `60` | The same for a fetch. |
| `open.command` | `tmux-project open {session} {folder}` | What Enter runs, through `sh`. `{session}` is the folder's name with `.` and `:` made `_`, as `tmux-sessionizer` names sessions; both are quoted for the shell. |
| `open.workspace` | `1` | The Hyprland workspace to go to first, as the leader keys go to the Code workspace (`WS_CODE`). `0` stays. |
| `open.terminal_class` | `tui.code` | Then the window with this class is focused, waiting up to two seconds for one `tmux-project` has just started. Empty: none. |
| `agents.state_file` | `""` | rAgents' state file. Empty: where rAgents writes it, `~/.local/state/rAgents/state.json` or in `RAGENTS_HOME`. |

## How it works

| File | What it holds |
| --- | --- |
| `main.rs` | The flags, `--status`, and the window's start: one running copy per home, through `crates/resident`'s `popup`. |
| `projects.rs` | Which folders are projects, and their tmux session names. Each root is searched on a thread of its own and given up after 10 s, so a network mount that went away cannot hold the list or `--status`. |
| `git.rs` | One repository's state through the git command line, and fetching, each command with a time limit and in its own process group. |
| `pool.rs` | The threads: a pool reading and fetching repositories, one running Enter's and `a`'s commands, one watching rAgents' state file. |
| `agents.rs` | rAgents' sessions, and which project each belongs to (the deepest one holding its folder). |
| `open.rs` | Enter and `a`: Hyprland's workspace and focus, tmux, `tmux-project`. `tmux-project` is stopped after 20 s and each tmux call after 5 s, through `git.rs`'s runner, so one stuck command never holds the Enters after it. |
| `board.rs` | The pure state: rows, reads in flight and their generations, sessions per project, the search, the counts. |
| `keys.rs`, `footer.rs` | The keys and the hints, pure. |
| `status.rs` | `--status`'s JSON, written as Python's `json.dumps` writes it. |
| `config.rs`, `paths.rs` | The config, and where it lives, both through `crates/settings`. |
| `app.rs` | The GPUI window: glue and painting. |

Git is asked through its command line rather than through gix, as the scripts
asked it: the counts then match `repos.py`'s to the line (a test runs the
dotfiles' `repos.py` beside `--status` on the same repositories), the user's
own git config applies as in a terminal (fsmonitor, includes, a fetch's
credential helpers), and nothing large is built. Every command runs with
`--no-optional-locks`, so a read never takes the index lock from a commit in
progress, and with `GIT_TERMINAL_PROMPT=0`, so a fetch that wants a password
fails instead of waiting for one.

Each repository is read on its own, so a slow one only holds its own row; the
window shows each answer as it comes. A read carries a generation number and
an older answer is dropped. The window reads everything again when it comes
back into view after fifteen seconds, and when a later start hands over to it.

The window's app id is `rProjects`; the dotfiles' `popup()` shows and hides it
on a special workspace as it does rTasks. One copy runs per home: a later start
sends `show` on `$XDG_RUNTIME_DIR/rProjects.sock` and exits, and the running
copy shows its window through Hyprland and reads the projects again.

## Testing

`cargo test -p rprojects` makes real repositories in temporary folders (`git
init`, commits, a bare remote, a second clone pushing to it) and checks the
counts, a fetch, a hung fetch that never holds a read back, and a git command
stopped at its time limit. A stand-in `tmux-project` in a temporary folder
records what Enter runs, and `hyprland::fake::FakeHyprland` what is asked of
Hyprland. `cargo test -p rprojects -- --ignored` also starts a tmux server of
its own to check that `a` chooses the session's window and pane.

The real window runs under a headless sway with Mesa's software Vulkan
(lavapipe), as rTasks' does; send each `wtype` a short pause first (`wtype -s
300 j`), since a seat with no keyboard loses the first key of a new virtual one.
