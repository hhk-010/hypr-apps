# rWalls

The wallpaper picker, for Linux under Hyprland with the Noctalia shell. One tab
shows the pictures in the wallpaper folder, the other Wallhaven's search, both
as a grid of thumbnails with Vim keys. `Enter` crops the picture to the focused
monitor's size and has Noctalia show it there; `Space` opens it large first,
with the crop drawn on it to move and size. It replaces the forked `wallhaven`
Noctalia plugin and its `crop_stream.py`, which drew the crop by streaming
frames from a Python process into the panel, and needed ImageMagick to cut it.

The crop is the plugin's to the pixel. The box has the monitor's shape and, at
first, the monitor's own size in the picture's pixels, in the middle; a picture
smaller than the monitor gets the largest box of that shape that fits. The
exact rectangle the outline is drawn from is the one cut, and the cut is then
scaled to exactly the monitor's size, as `magick -crop WxH+X+Y +repage -resize
MWxMH!` did. The fitted copy is saved beside the picture it was cut from (in the
wallpaper folder for a file from elsewhere given to `--set`) as `<name>-fit-<W>x<H>-<X>-<Y>-<MW>x<MH>.<ext>`, a new name for each crop, so
Noctalia always loads the new one; older fitted copies of the same picture go,
unless another monitor still shows one. A picture already the monitor's size is
set as it is.

`rWalls --set <file>` does what `Enter` does, for one file and with no window.

## Install

rWalls is a Rust program, so it needs [Rust](https://rustup.rs), 1.100 or
newer: its window is drawn with GPUI, Zed's UI framework, as rTasks' is, which
draws through Vulkan (any Mesa or NVIDIA driver provides it). From this folder:

```sh
./install.sh              # build it here
./install.sh --download   # or install the newest build from GitHub
```

The script builds the optimised program, copies it to `~/.local/lib/rWalls`,
links it into `~/.local/bin`, and writes a desktop entry, so rWalls is in the
app menu and the launcher. Run it again after a change to update the installed
copy; the running copy is stopped, so the popup key starts the new one.
`./install.sh --uninstall` stops it too and removes the program, the link and
the entry, and leaves the config and the thumbnails.

rWalls is a Wayland program. Its window class is `rWalls`, so the dotfiles'
`popup()` can float it over the current workspace and show and hide it, as it
does rTasks. One copy runs per home: starting rWalls again (the app menu, the
launcher) sends `show` on `$XDG_RUNTIME_DIR/rWalls.sock` and exits, and the
running copy shows its window through Hyprland, turning to Wallhaven's tab for
`--wallhaven` unless a preview is open, so there is never a second window under
the same class nor one clearing the other's preview download. It asks Hyprland which monitor is focused and Noctalia (`noctalia
msg wallpaper-set`) to show the wallpaper, so both need to be running.

### Trying a build without installing it

```sh
RWALLS_HOME=/tmp/rwalls cargo run -p rwalls
RWALLS_HOME=/tmp/rwalls cargo run -p rwalls -- --wallhaven
```

`RWALLS_HOME` moves the config, the cache and the socket into that folder, so
a development copy leaves the real ones alone and never hands its start to them. The wallpapers stay in the folder
the config names.

## Flags

| Flag            | What it does |
| --------------- | ------------ |
| (none)          | The window, on the wallpaper folder's tab |
| `--wallhaven`   | The window, on Wallhaven's tab, searching at once |
| `--set <file>`  | Crops `<file>` for the focused monitor and sets it there; prints the path set |
| `--help`        | The flags |

## Keys

In the grid. A number before a move repeats it (`3l`).

| Keys                                         | Action |
| -------------------------------------------- | ------ |
| `h` `l`, `Left` `Right`                      | Previous or next wallpaper |
| `j` `k`, `Down` `Up`, `Ctrl + j` `Ctrl + k`  | A row down or up (`Ctrl + n` `Ctrl + p` too) |
| `Ctrl + d` `Ctrl + u`, `Page Down` `Page Up` | Half a screen down or up |
| `gg` or `Home`, `G` or `End`                 | First or last; `12G` or `12gg` the twelfth |
| `Tab`                                        | The wallpaper folder or Wallhaven |
| `Enter`                                      | Fetch it if it is Wallhaven's, crop it for the focused monitor and set it there |
| `Space` or `p`                               | The picture large, with the crop |
| `/`                                          | Search Wallhaven (`Enter` searches, `Esc` leaves the line) |
| `n` `N`                                      | Wallhaven's next or previous page |
| `:`                                          | Go to a page of Wallhaven's results: type its number, `Enter` |
| `c` `C`                                      | Local: the next or previous folder, or all of them. Wallhaven: next or previous categories: Anime, General, People, all three |
| `s` `S`                                      | Next or previous sorting: Relevance, Random, Date added, Views, Favorites, Toplist, Hot |
| `o`                                          | Descending or ascending (Random shuffles again) |
| `r`                                          | Read the folder again, or search again |
| `q`                                          | Quit; while a wallpaper is being set, once it is set, or not if it fails (pressed again, at once) |
| `Esc`                                        | Clear the message under the grid, or quit as `q` does when there is none (after a count or `g`, only drop it) |

In the preview:

| Keys                             | Action |
| -------------------------------- | ------ |
| `Enter`                          | Set it: the crop on the focused monitor, or the whole picture on every monitor |
| `h` `j` `k` `l`, the arrows      | Move the crop |
| `+` or `=`, `-`                  | Grow or shrink the crop, about its middle |
| `r`                              | The crop back as it started |
| `f`                              | Fit to the monitor, or the whole picture on every monitor (Noctalia scales it) |
| `n` `N`, `]` `[`                 | Next or previous wallpaper |
| `Esc`, `q`, `Space`, `Backspace` | Back to the grid |

A key held down repeats, so the crop glides. Crop keys and `Enter` pressed
while the picture is still coming are kept and done once it is there. In the search and page lines,
`Ctrl + w` deletes the last word, `Ctrl + u` clears it and `Backspace` on an empty line closes it. A click picks a tile.

## What the tiles show

The folder's tab lists its JPEG, PNG and WebP pictures and those of the folders
in it (one level down, hidden ones left out), the newest first, so a picture
just brought from Wallhaven is at the top. `c` and `C` show one folder at a
time, named at the top right; pictures in no folder show only among all. Wallhaven's tab shows a page
of 24 with each one's size, and a red mark on any that is not SFW. The tile of
the picture the focused monitor shows, or of a crop of it, says **on screen**.

Thumbnails are fetched by four threads, those on screen first, then the rows
below, then the rest of the page; a newer list replaces what still waits, so
paging fast fetches only where the grid stopped. Each is kept in the cache,
under the FNV-1a hash of its address (or of the file's path, time and size),
so the next start shows them at once; one not shown for 60 days goes from the
cache. The window holds only the folder's thumbnails near the rows on screen,
and fetches again any of Wallhaven's that failed when its page comes back (`r`).

A preview's download stops as soon as another preview is opened or it closes.
Under Random, the pages after the first continue the same shuffle, and `o`
shuffles again.

## Config and cache

| File                                  | What it holds |
| ------------------------------------- | ------------- |
| `~/.config/rWalls/config.toml`        | The settings below; written with the defaults on the first run |
| `~/.cache/rWalls/thumbnails/`         | The thumbnails shown in the last 60 days, Wallhaven's as fetched, the folder's shrunk |
| `~/.cache/rWalls/full/`               | A Wallhaven picture while it is previewed; removed when the preview closes or the picture is set |

| Option                  | Default                         | What it does |
| ----------------------- | ------------------------------- | ------------ |
| `folders.wallpapers`    | `"~/Pictures/Wallpapers"`       | The folder listed, with the folders in it: Noctalia's `[wallpaper] directory`, so its own picker shows them too |
| `folders.wallhaven`     | `"wallhaven"`                   | The folder in it where those picked from Wallhaven are saved; `""` for the wallpaper folder itself |
| `wallhaven.address`     | `"https://wallhaven.cc/api/v1"` | Wallhaven's API; only a test or a mirror needs another |
| `wallhaven.api_key`     | `""`                            | A Wallhaven API key, sent as `X-API-Key`; needed only for NSFW results |
| `wallhaven.categories`  | `["anime"]`                     | What a search starts with: `"general"`, `"anime"`, `"people"` |
| `wallhaven.purity`      | `["sfw"]`                       | `"sfw"`, `"sketchy"`, `"nsfw"` (nsfw only with a key) |
| `wallhaven.sorting`     | `"toplist"`                     | `"relevance"`, `"random"`, `"date_added"`, `"views"`, `"favorites"`, `"toplist"`, `"hot"` |
| `wallhaven.order`       | `"desc"`                        | `"desc"` or `"asc"` |
| `wallhaven.ratio`       | `"16x9"`                        | `""` for any, `"monitor"`, `"landscape"`, `"portrait"`, or one of Wallhaven's ratios (`"21x9"`, `"32x9"`, …) |
| `wallhaven.at_least`    | `""`                            | The smallest size: `""`, `"monitor"`, or a size such as `"2560x1440"` |

The defaults are the plugin's: Anime on the Toplist, 16:9, SFW. A broken config
never stops rWalls: the defaults stand in and the status line says what was
wrong.

The API key is yours alone: it lives in this config file, outside the
repositories, as the plugin kept it in Noctalia's settings, and without one
rWalls searches as a guest. As the plugin did, rWalls asks Wallhaven for a
ratio and checks each result's size again, since Wallhaven's filter lets others
through; `"monitor"` asks for the standard ratio nearest the focused monitor's.
Sorting by relevance with no words skips Wallhaven's empty first page.

## How it is put together

| File | What it holds |
| ---- | ------------- |
| `src/main.rs` | The flags: the window, or `--set` with no window; one running copy per home, through `crates/resident`'s `popup` |
| `src/app.rs` | The window, drawn with GPUI: the two grids, the preview with its crop, the status line and hints; it owns all state |
| `src/worker.rs` | The two threads: one asks Hyprland, Noctalia and Wallhaven and lists the folder; the other fetches, previews, crops and sets |
| `src/wallhaven.rs` | Wallhaven's search: the address, the answer read into a page, the call |
| `src/thumbs.rs` | The thumbnail threads; their cache on disk is `crates/picture-cache`, shared with rLibrary's covers |
| `src/crop.rs` | Pure: the crop box, moved and sized as the plugin's, and the cut scaled to the monitor |
| `src/grid.rs` | Pure: tiles across, cursor moves, which thumbnails to fetch first and which to keep |
| `src/local.rs` | The wallpaper folder's pictures and those of the folders in it, newest first, and the round of folders |
| `src/monitor.rs` | The monitors, from Hyprland's `j/monitors` |
| `src/noctalia.rs` | `noctalia msg wallpaper-set` and `wallpaper-get`, with a time limit, and sweeping older fitted copies |
| `src/keys.rs` | Pure: what each key does in the grid and in the preview |
| `src/footer.rs` | Pure: which key hints the bottom row shows |
| `src/config.rs`, `src/paths.rs` | The config, and where it and the cache live, both through `crates/settings` |
| `src/testing.rs` | The tests' small server for pictures |

## Tests

```sh
cargo test -p rwalls
cargo clippy -p rwalls --all-targets -- -D warnings
```

wallhaven.cc is not needed: `crates/fake-server` answers the searches with
pages shaped like Wallhaven's documented JSON, and a small server in the tests
hands out pictures. A stand-in `noctalia` script in each test's folder logs
what it was asked. The tests cover the search's address (categories, purity
and the key, words, pages, the monitor's ratio and size), reading a page and
Wallhaven's refusals, the crop's arithmetic against the plugin's (the default
box, a smaller picture, clamping, moving and sizing by screen steps), the cut
scaled to the monitor on small made-up pictures, fetching, cropping, naming,
setting and sweeping older crops, thumbnails and their cache, the folder's
order, the monitors Hyprland reports, the keys and the hints.

The window runs under a headless sway, as rTasks' does, with Mesa's software
Vulkan (lavapipe) where there is no graphics card, `grim` for screenshots and
`wtype` for keys. Hyprland cannot run there, so a small stand-in answers
`j/monitors` on `$XDG_RUNTIME_DIR/hypr/<signature>/.socket.sock`; a local HTTP
server stands in for Wallhaven through `wallhaven.address`, and a `noctalia`
script on `PATH` for Noctalia.
