# rShelf

The vault's anime, books, games and movies as a grid of covers, for Linux under
Hyprland. It reads the records in `03 Library/` of the Obsidian vault and
changes them with Vim keys: a status, a score, one more episode. It replaces
browsing them through Obsidian Bases in the Obsidian popup, which is slow for
the everyday changes.

rShelf follows the vault's `.claude/schema.md` and writes notes exactly as the
vault's scripts do (`records.py`), so a note it changes and one a sync writes
come out the same, byte for byte. Only the frontmatter fields that change are
rewritten; every other key keeps its bytes, and the note's body is never read
or written.

Anime are different, because AniList is their source: a change to an anime goes
to AniList first, and the note is then written from AniList's answer, as
`anilist_sync.py` would write it. The card shows the change at once, and goes
back if AniList turns it down. Books, games and movies are written into their
notes straight away.

## Install

From this folder:

```sh
./install.sh              # build it here
./install.sh --download   # or install the newest build from GitHub
```

The script builds the optimised program, copies it to `~/.local/lib/rShelf`,
links it into `~/.local/bin` and adds a desktop entry, so rShelf is in the app
menu and the launcher. `./install.sh --uninstall` removes them. The window's
class is `rShelf`, for a window rule or the dotfiles' `popup()`.

Changing anime needs AniList's access token in Bitwarden, read through `bw
serve` (Noctalia's Bitwarden plugin runs it; rShelf starts it if nothing
answers). To make one, once:

1. On AniList, Settings → Developer → Create New Client, with the redirect URL
   `https://anilist.co/api/v2/oauth/pin`.
2. Open `https://anilist.co/api/v2/oauth/authorize?client_id=<its id>&response_type=token`,
   approve, and copy the token shown.
3. Save it in Bitwarden as an item named **AniList API token**: a Login with
   the token as its password, or a Secure Note holding only the token.

The token lasts a year. rShelf keeps it in memory only, and reads it again
from Bitwarden once if AniList turns it down. A sync needs no token: the list is
public.

## Keys

| Keys                      | Action                                                  |
| ------------------------- | ------------------------------------------------------- |
| `h` `j` `k` `l`, arrows   | Move through the grid; a count repeats                  |
| `gg` `G`, `12G`           | First card, last card, card 12                          |
| `Home` `End`              | First card, last card                                   |
| `Ctrl + d` `Ctrl + u`     | Half a screen down or up                                |
| `Ctrl + f` `Ctrl + b`     | A screen down or up                                     |
| `/`                       | Search titles and aliases, as you type; `Ctrl + w` deletes the last word, `Ctrl + u` clears the line |
| `ta` `tb` `tg` `tm` `tt`  | Show anime, books, games, movies, or everything         |
| `fc` `fp` `fd` `fh` `fx` `fr` `ff` | Show current, planning, done, on hold, dropped, repeating, or every status |
| `od` `os` `ot` `oy`       | Sort by date, score, title or year; again turns it round |
| `mc` `mp` `md` `mh` `mx` `mr` | Mark the record current, planning, done, on hold, dropped or repeating |
| `+` `-`, `3+`             | One more episode or page, one less, three more          |
| `8s`, `s`                 | Score 8; or type a score such as 8.5 (0 takes it away)  |
| `Enter`, double click     | Open the note in Obsidian                               |
| `S`, `:sync`              | Sync the anime with AniList, as `anilist_sync.py` does  |
| `R`                       | Read the notes again                                    |
| `Esc`                     | Clear the search and any message; after a count or a waiting letter, only drop it |
| `:12`, `:q`, `:reload`    | Go to card 12, quit, read the notes again               |
| `q`                       | Quit                                                    |

The notes are also read again whenever the window comes back into focus, so a
change made in Obsidian shows up; only the notes whose time changed are read.

Quitting just after changing an anime waits, up to ten seconds, for the change
to reach AniList and its note.

## What a change writes

As the schema asks, a change fills in dates and never clears one:

- **Current** sets `started` to today if there is none.
- **Done** sets `finished` to today if there is none. An anime's `progress` becomes
  its `episodes`; a book's `progress` (the page reached, kept only while reading)
  is taken out. Finishing a rewatch (`repeating`) counts one more `repeat` and
  keeps the first dates.
- **One more episode or page** on a planned, paused or dropped record makes it
  current, and the last episode or page makes it done.
- **A score** is 0 to 10 with one decimal; 0 means unscored and is left out.

## Config

`~/.config/rShelf/config.toml`, written on the first run with every option
explained ([config.default.toml](config.default.toml)). A mistake never stops
rShelf: it uses the defaults and says what was wrong.

| Option                    | Default                | What it is                                    |
| ------------------------- | ---------------------- | --------------------------------------------- |
| `vault`                   | `~/projects/hhk-vault` | The vault whose `03 Library` is shown         |
| `anilist.user`            | `hhk01`                | Whose AniList list a sync reads               |
| `bitwarden.port`          | `8087`                 | `bw serve`'s port                             |
| `bitwarden.anilist_item`  | `AniList API token`    | The Bitwarden item holding AniList's token    |

Covers are downloaded once and kept in `~/.cache/rShelf/covers`, through
`crates/picture-cache` as rWalls keeps its thumbnails. Only an answer that is
a picture is kept, so a page of HTML in a cover's place is asked for again on
the next start, and a cover not shown for 60 days goes from the folder. Setting
`RSHELF_HOME` moves the config and the covers into that one folder, for a
development copy.

## How it is put together

| File                | Job                                                            |
| ------------------- | -------------------------------------------------------------- |
| `src/main.rs`       | Starting the window and the two threads                        |
| `src/frontmatter.rs` | Reading and writing frontmatter as `records.py` does (pure)   |
| `src/record.rs`     | A record from its note, and the library's folders             |
| `src/edit.rs`       | What a status, score or progress change sets (pure)            |
| `src/shelf.rs`      | Filters, sorts, search and moving in the grid (pure)          |
| `src/keys.rs`       | What each key does (pure)                                      |
| `src/footer.rs`     | The key hints                                                  |
| `src/anilist.rs`    | AniList: the list, the sync, and saving one change             |
| `src/worker.rs`     | The thread for AniList and Bitwarden                           |
| `src/covers.rs`     | The thread that fetches and shrinks covers, kept through `crates/picture-cache` |
| `src/app.rs`        | The window: the grid, the status line, and the glue            |
| `src/config.rs`, `src/paths.rs` | The config file, and where rShelf keeps its files, both through `crates/settings` |

## Tests

```sh
cargo test -p rshelf
RSHELF_VAULT=~/projects/hhk-vault cargo test -p rshelf -- --ignored
```

AniList and `bw serve` are stood in for by `crates/fake-server`. The ignored
test reads every anime note in the real vault and checks that writing it back
from its own values, as the sync does, changes not one byte.
