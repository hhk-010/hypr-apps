# rAgents

What every Claude Code session is doing, and how much of the plan's limits is
used, for Linux under Hyprland with tmux and Noctalia. It replaces five pieces
that each worked it out on their own: `claude-chime` (the chimes),
`claude-tmux-state` (the marks on tmux windows), the Claude widget's own
reading of both in Noctalia's bar, the third-party Noctalia plugin that showed
the usage, and the usage reading itself.

Claude Code hands each hook event and each status line render to rAgents as
JSON. A copy of rAgents that keeps running takes them in, in order, and:

- marks the session's tmux window: waiting for you, working, or done;
- plays a chime when a session finishes or starts waiting for you;
- writes one state file, which Noctalia's bar shows (the 5-hour usage, and an
  icon for the most urgent session) and the popup lists.

The popup lists the sessions, waiting ones first, then by project, and Enter
goes to a session's tmux window.

## Install

From this folder:

```sh
./install.sh
```

It builds the release, copies `rAgents` to `~/.local/lib/rAgents`, links it as
`~/.local/bin/rAgents` and adds a desktop entry. Run it again after a change:
it stops the running copy, and the next hook starts the new build.
`./install.sh --uninstall` takes the program away and leaves the config and
the state file.

Claude Code then needs it in `~/.claude/settings.json` (the dotfiles keep it
there): `rAgents --hook` for each of the events `UserPromptSubmit`,
`PreToolUse`, `PostToolUse`, `PostToolUseFailure`, `PermissionRequest`,
`Notification`, `Stop` and `SessionEnd`, and the status line piped through it:

```json
"statusLine": { "type": "command", "command": "$HOME/.local/bin/rAgents --status-line | node \"$HOME/.claude/scripts/context-bar.mjs\"" }
```

`--status-line` writes its input back out unchanged, so the status line itself
stays whatever comes after it in the pipe.

## Flags

| Flag            | What it does                                                                        |
| --------------- | ----------------------------------------------------------------------------------- |
| none            | Opens the popup.                                                                     |
| `--hook`        | A Claude Code hook: sends the event on stdin to the running copy, starting it if none runs. Prints nothing and always succeeds, so it never gets in Claude's way. |
| `--status-line` | Writes stdin back to stdout, and sends the plan's limits in it to the running copy. |
| `--serve`       | The running copy. The first hook starts it; a second one leaves at once.           |
| `--stop`        | Stops the running copy.                                                             |

## Keys

| Key            | What it does                                                                |
| -------------- | --------------------------------------------------------------------------- |
| `j` `k`        | Next, previous session; a count moves that many                              |
| `gg` `G`       | First, last session; with a count, that session                              |
| Enter          | Goes to the session's tmux window and pane (also a double click)             |
| `x`            | Forgets a session that is gone without saying so                             |
| `q`, Escape    | Closes the popup                                                             |

Enter chooses the session's window and pane in its tmux session, then runs the
config's `open` command, which brings that tmux session up in the terminal
(`tmux-project open <session> <folder>` from the dotfiles), and focuses the
terminal's window, which hides the popup.

## What a session is doing

These are claude-chime's rules, kept as they were:

| Event                                   | The session is now                                         |
| --------------------------------------- | ---------------------------------------------------------- |
| `UserPromptSubmit`                      | working                                                    |
| `Notification`                          | waiting, when it is a permission prompt or a question; the "waiting for your input" reminder changes nothing |
| `PreToolUse` of `AskUserQuestion` or `ExitPlanMode` | waiting                                        |
| `PermissionRequest`                     | as it was: it only notes which agent asks                  |
| `PostToolUse`, `PostToolUseFailure`     | working, unless the turn already finished (a late hook) or another agent's question is still open |
| `Stop`                                  | done                                                       |
| `SessionEnd`                            | gone                                                       |

A session is kept under its name, the one `claude-session` gives it (the last
`customTitle` in its transcript), so the session `/clear` starts under the same
name takes the old one's row. The transcript is read once, and after that only
the lines added since. A session without a name is kept under its id, and
shows its project's name.

Only a change chimes, so a second permission prompt stays quiet. The tmux mark
follows every change: each pane keeps its own Claude's state in
`@claude_pane`, and the window shows the most urgent of its panes in `@claude`,
which `~/.tmux.conf` draws. A session that sends nothing for a long while (it
crashed, its terminal was closed, or it was stopped with Escape, which sends no
hook) shows as idle, and is forgotten after a day.

## The state file

`~/.local/state/rAgents/state.json`, rewritten (whole, by renaming a new file
onto it) whenever what it says changes:

| Field      | What it holds                                                                     |
| ---------- | --------------------------------------------------------------------------------- |
| `mode`     | The bar's icon: `waiting`, `working`, `done` for a few seconds after a session finishes, or `idle` |
| `rows`     | The sessions in the popup's order, each with its `name`, `project`, `folder`, `state` (`waiting`, `working`, `done` or `idle`), `at` (Unix milliseconds of its last news), its last `prompt` and its tmux `pane` |
| `usage`    | `five_hour` and `seven_day`, each `used_percentage` (0 to 100) and `resets_at` (Unix seconds), as Claude Code's status line reports them. A window is dropped once it resets, and both are missing until a session on a Pro, Max or Ultra plan has had a reply |
| `problem`  | What was wrong with the config, if anything                                       |
| `sessions` | The sessions as the running copy keeps them, so a new copy carries on              |

## Config

`~/.config/rAgents/config.toml`, written on the first run from
[`config.default.toml`](config.default.toml), which explains each setting. The
running copy reads it again when it changes. A mistake in it never stops
rAgents: the defaults stand in, and the popup says what was wrong.

| Setting                            | Default                                    |
| ---------------------------------- | ------------------------------------------ |
| `chimes.play`                      | `true`                                     |
| `chimes.folder`, `done`, `waiting` | `~/.local/share/sounds/claude`, `claude-done.wav`, `claude-waiting.wav` |
| `sessions.working_stale_minutes`   | `30`                                       |
| `sessions.waiting_stale_minutes`   | `60`                                       |
| `sessions.done_for_seconds`        | `10`                                       |
| `sessions.forget_after_hours`      | `24`                                       |
| `popup.open`                       | `tmux-project open {session} {folder}`     |
| `popup.terminal_class`             | `tui.code`                                 |

`RAGENTS_HOME` moves the config, the state file and the socket into one folder,
so a development copy has its own running copy and never takes the real one's
events:

```sh
RAGENTS_HOME=/tmp/ragents cargo run -p ragents
```

## How it is put together

| File          | What it does                                                                        |
| ------------- | ----------------------------------------------------------------------------------- |
| `main.rs`     | The flags                                                                            |
| `client.rs`   | The messages the short-lived commands send on the socket, and starting the running copy |
| `server.rs`   | The running copy: the socket, the order of messages, the chimes and marks of a change, the state file |
| `sessions.rs` | Pure: what each hook event does to a session                                         |
| `board.rs`    | Pure: the state file, with every time-based rule (idle, done for a few seconds, a reset limit) |
| `titles.rs`   | A session's name from its transcript, reading only what was added                    |
| `tmux.rs`     | The marks on panes and windows, and choosing a pane                                  |
| `app.rs`      | The popup                                                                            |
| `keys.rs`, `footer.rs` | Pure: the popup's keys and the hints under its status line                  |
| `config.rs`, `paths.rs` | The settings, read through `crates/settings`, and where the files are     |

The socket is `$XDG_RUNTIME_DIR/rAgents.sock`, reached through
[crates/resident](../../crates/resident/), which rDictate uses too, with a lock
beside it so two hooks that find no copy at once start only one. A copy
started while another is stopping waits for it to let go of the lock, up to
half a second, and takes over, so the hook that started it is not lost. A hook sends one JSON message
and nothing comes back, so it is done in a few milliseconds, and Claude Code
runs the hooks in order, so their events arrive in order. On other systems
than Linux rAgents builds as a stub that says so, only so the workspace still
builds for the older apps' Windows copies.

## Tests

```sh
cargo test -p ragents
cargo test -p ragents -- --ignored   # the tmux marks, on a tmux server of its own
```

The state rules are tested event by event, the running copy with its chimes
and marks recorded, and once for real on a socket in a scratch folder.
