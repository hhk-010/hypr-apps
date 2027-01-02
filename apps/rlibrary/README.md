# rLibrary

The vault's anime, manga, books, games, movies and series as a grid of covers,
for Linux under Hyprland. It was called rShelf until December 2026; its
`install.sh` takes the old config and covers over. It reads the records in `02 Library/` of the Obsidian vault and
changes them with Vim keys: a status, a score, one more episode. It replaces
browsing them through Obsidian Bases in the Obsidian popup, which is slow for
the everyday changes.

rLibrary follows the vault's `.claude/schema.md` and writes notes exactly as the
vault's scripts do (`records.py`), so a note it changes and one a sync writes
come out the same, byte for byte. Only the frontmatter fields that change are
rewritten; every other key keeps its bytes, and the note's body is never read
or written.

Anime and manga are different, because AniList is their source: a change to one goes
to AniList first, and the note is then written from AniList's answer, as
`anilist_sync.py` would write it. The card shows the change at once, and goes
back if AniList turns it down. Books, games, movies and series are written into
their notes straight away.

## Install

rLibrary is a Rust program, so it needs [Rust](https://rustup.rs), 1.100 or
newer: its window is drawn with GPUI, Zed's UI framework, as rTasks' is, which
draws through Vulkan (any Mesa or NVIDIA driver provides it). From this folder:

```sh
./install.sh              # build it here
./install.sh --download   # or install the newest build from GitHub
```

The script builds the optimised program, copies it to `~/.local/lib/rLibrary`,
links it into `~/.local/bin` and adds a desktop entry with its icon, so rLibrary is in the app
menu and the launcher. `./install.sh --uninstall` removes them. The window's
class is `rLibrary`, for a window rule or the dotfiles' `popup()`.

Changing anime and manga needs AniList's access token in Bitwarden Secrets Manager, read
with `bws`; [rTasks' README](../rtasks/README.md#the-token) says how to set
that up. To make the token, once:

1. On AniList, Settings → Developer → Create New Client, with the redirect URL
   `https://anilist.co/api/v2/oauth/pin`.
2. Open `https://anilist.co/api/v2/oauth/authorize?client_id=<its id>&response_type=token`,
   approve, and copy the token shown.
3. Save it in Secrets Manager as a secret named **AniList API token**.

The token lasts a year. rLibrary keeps it in memory only, and reads it again
from Secrets Manager once if AniList turns it down. An AniList sync needs no token: the lists
are public. The Steam sync runs the vault's `steam_sync.py`, which reads the Steam
key itself with the dotfiles' `desktop-secret`.

## Keys

| Keys                      | Action                                                  |
| ------------------------- | ------------------------------------------------------- |
| `h` `j` `k` `l`, arrows   | Move through the grid; a count repeats                  |
| `gg` `G`, `12G`           | First card, last card, card 12                          |
| `Home` `End`              | First card, last card                                   |
| `Ctrl + d` `Ctrl + u`     | Half a screen down or up                                |
| `Ctrl + f` `Ctrl + b`     | A screen down or up                                     |
| `/`                       | Search titles and aliases, as you type; `Ctrl + w` deletes the last word, `Ctrl + u` clears the line |
| `ta` `tM` `tb` `tg` `tm` `ts` `tt` | Show anime, manga, books, games, movies, series, or everything |
| `fc` `fp` `fd` `fh` `fx` `fr` `ff` | Show current, planning, done, on hold, dropped, repeating, or every status |
| `od` `os` `ot` `oy`       | Sort by date, score, title or year; again turns it round |
| `mc` `mp` `md` `mh` `mx` `mr` | Mark the record current, planning, done, on hold, dropped or repeating |
| `+` `-`, `3+`             | One more episode, chapter or page, one less, three more          |
| `8s`, `s`                 | Score 8; or type a score such as 8.5 (0 takes it away)  |
| `Enter`, double click     | Open the note in Obsidian                               |
| `p`                       | Play the game in Steam                                  |
| `S`, `:sync`              | Sync anime and manga with AniList, as `anilist_sync.py` does, and games with Steam |
| `R`                       | Read the notes again                                    |
| `Esc`                     | Clear the search and any message; after a count or a waiting letter, only drop it |
| `:12`, `:q`, `:reload`    | Go to card 12, quit, read the notes again               |
| `Space`                   | Show every key at the lower right; the next key does its job and closes it, `Esc` only closes it |
| `q`                       | Quit                                                    |

The status line starts with the page that is open (Games, Books, Everything), the
status it is filtered on and the sort, then says what the selected record's kind has: hours for a
game, the author and page for a book, episodes for an anime. The hints under it show
only keys that do something to that record: `+` `-` where there is something to
count, `p` for a Steam game, `ff` while one status is shown.

The key menu works as which-key does in LazyVim: after `Space`, or a moment after
`f`, `t`, `o`, `m` or `g`, it lists the letters that can follow, with what is on now
in the accent colour. `Backspace` goes from a group to every key.

The notes are also read again whenever the window comes back into focus, so a
change made in Obsidian shows up; only the notes whose time changed are read.

Quitting just after changing an anime or manga waits, up to ten seconds, for the change
to reach AniList and its note.

## What a change writes

As the schema asks, a change fills in dates and never clears one:

- **Current** sets `started` to today if there is none.
- **Done** sets `finished` to today if there is none. The `progress` of an anime, manga or series
  becomes its `episodes` or `chapters`; a book's `progress` (the page reached, kept only while reading)
  is taken out. Finishing a rewatch (`repeating`) counts one more `repeat` and
  keeps the first dates.
- **One more episode, chapter or page** on a planned, paused or dropped record makes it
  current, and the last one makes it done.
- **A score** is 0 to 10 with one decimal; 0 means unscored and is left out.

## Config

`~/.config/rLibrary/config.toml`, written on the first run with every option
explained ([config.default.toml](config.default.toml)). A mistake never stops
rLibrary: it uses the defaults and says what was wrong.

| Option                    | Default                | What it is                                    |
| ------------------------- | ---------------------- | --------------------------------------------- |
| `vault`                   | `~/projects/vault`     | The vault whose `02 Library` is shown         |
| `anilist.user`            | `hhk01`                | Whose AniList lists a sync reads              |
| `bitwarden.anilist_item`  | `AniList API token`    | The secret in Secrets Manager with AniList's token |

Covers are downloaded once and kept in `~/.cache/rLibrary/covers`, through
`crates/picture-cache` as rWalls keeps its thumbnails. Only an answer that is
a picture is kept, so a page of HTML in a cover's place is asked for again on
the next start, and a cover not shown for 60 days goes from the folder. Setting
`RLIBRARY_HOME` moves the config and the covers into that one folder, for a
development copy.

## How it is put together

| File                | Job                                                            |
| ------------------- | -------------------------------------------------------------- |
| `src/main.rs`       | Starting the window and the two threads                        |
| `crates/library`: `frontmatter.rs` | Reading and writing frontmatter as `records.py` does (pure)   |
| `crates/library`: `record.rs` | A record from its note, and the library's folders             |
| `src/edit.rs`       | What a status, score or progress change sets (pure)            |
| `crates/library`: `shelf.rs` | Filters, sorts, search and moving in the grid (pure)          |
| `src/keys.rs`       | What each key does (pure)                                      |
| `src/footer.rs`     | The key hints, for the kind of record selected                 |
| `src/menu.rs`       | The key menu: what it lists, and drawing it                    |
| `src/status.rs`     | The status line: the open page, its filter and the record      |
| `src/anilist.rs`    | AniList: the lists, the sync, and saving one change            |
| `src/steam.rs`      | Runs the vault's `steam_sync.py` and reads its report          |
| `src/worker.rs`     | The thread for AniList, and the one a Steam sync runs on       |
| `src/covers.rs`     | The thread that brings covers in; `cover.rs` in `crates/library` fetches and shrinks one, and it is cut to the card's shape here; kept through `crates/picture-cache` |
| `src/app.rs`        | The window, drawn with GPUI: the grid, and the glue            |
| `src/config.rs`, `src/paths.rs` | The config file, and where rLibrary keeps its files, both through `crates/settings` |

## Tests

```sh
cargo test -p rlibrary
RLIBRARY_VAULT=~/projects/vault cargo test -p rlibrary -- --ignored
```

AniList is stood in for by `crates/fake-server`. The ignored
test reads every anime and manga note in the real vault and checks that writing it back
from its own values, as the sync does, changes not one byte.
