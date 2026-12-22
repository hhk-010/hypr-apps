# rView

A small viewer for pictures and videos on Windows and Linux, driven by the
same Vim keys as [rPDF](../rpdf/). It shows one file at a time, a status line
and a thin row of key hints under it, and nothing else: no toolbar, no menus,
no thumbnails. `n` and `p` step through the other pictures and videos in the
same folder. Pictures are decoded by the [image](https://crates.io/crates/image)
crate and SVGs drawn by [resvg](https://crates.io/crates/resvg); videos are
played by [libmpv](https://mpv.io), the library inside mpv.

## Install

rView is a Rust program, so it needs [Rust](https://rustup.rs).

### Windows

From this folder:

```powershell
.\install.ps1
```

The script builds the optimised program, downloads libmpv (see below), and
copies both to `%LOCALAPPDATA%\Programs\rView`. It adds a Start Menu shortcut
and puts rView in Explorer's **Open with** list for every kind of picture and
video it shows. Run it again after a change to update the installed copy; close
rView first, since an open copy locks its program file.

- Windows lets only you choose the default app for a file type. To open a kind
  of file in rView with a double-click, right-click one, choose **Open with >
  Choose another app**, pick rView and tick **Always**.
- `.\install.ps1 -Uninstall` removes the program, libmpv, the shortcut and the
  **Open with** entries.

### Linux

From this folder:

```sh
./install.sh
```

The script builds the optimised program and copies it to `~/.local/lib/rView`.
It links the program into `~/.local/bin`, which most distributions put on the
`PATH`, and writes a desktop entry to `~/.local/share/applications`, which puts
rView in the app menu and in the **Open with** list for pictures and videos.
Run it again after a change to update the installed copy; an open rView keeps
running the old one.

- `xdg-mime default rView.desktop image/png` makes rView the app that opens
  PNGs with a double-click; name each type you want, such as `image/jpeg` or
  `video/mp4`.
- `./install.sh --uninstall` removes the program, the link and the desktop
  entry.

On Linux rView is a Wayland program, made for Hyprland, like rPDF: it draws no
title bar of its own and its window class is `rView`, for window rules. Videos
play through the system's libmpv, which comes with mpv (`pacman -S mpv` on
Arch); without it rView still shows pictures, and the install says what to
install. AVIF pictures are decoded by the system's dav1d library, which mpv's
FFmpeg already needs; building rView on Linux needs it too (`pacman -S dav1d`,
or `libdav1d-dev` on Debian and Ubuntu). The file dialog and crash
notification work as in rPDF.

### Trying a build without installing it

```powershell
.\get-mpv.ps1                    # once on Windows; on Linux, install mpv
cargo run -- some.jpg
```

## libmpv

rView loads libmpv while running, as rPDF loads PDFium, so building needs no
libmpv and a missing one only stops videos.

- **Windows:** [get-mpv.ps1](get-mpv.ps1) downloads one pinned build of
  [shinchiro's libmpv](https://github.com/shinchiro/mpv-winbuild-cmake), the
  one mpv's site points to for Windows, from its SourceForge mirror into
  `mpv\`, which git ignores. It checks the download against a known SHA-256
  before using it. The archive is 7-Zip: Windows' own `tar` unpacks it, or
  [7-Zip](https://7-zip.org) if `tar` cannot. To move to a newer build, change
  `$Build` and `$Sha256` together. The installed program loads the copy next to
  it; a development build loads the one in `mpv\`.
- **Linux:** libmpv comes from the system's mpv package, built against the
  system's FFmpeg and graphics drivers, which a downloaded copy could not
  match. [get-mpv.sh](get-mpv.sh) downloads nothing; it checks that
  `libmpv.so.2` is installed and names the package when it is not.

## Opening a file

- `rView some.jpg` from a terminal or a shortcut, or **Open with** in the file
  manager. `rView some/folder` opens the folder's first file.
- Drop a file on the window.
- `o` opens the file dialog.

rView then steps through every picture and video in that folder, sorted the
way a person sorts names, so `photo 2` comes before `photo 10`. A file opened
on purpose is shown whatever its extension, played by mpv if it is not a
picture rView knows.

| Kind     | Extensions                                                                        |
| -------- | --------------------------------------------------------------------------------- |
| Pictures | avif bmp gif ico jfif jpe jpeg jpg pbm pgm png pnm ppm qoi svg svgz tga tif tiff webp |
| Videos   | 3gp avi flv m2ts m4v mkv mov mp4 mpeg mpg mts ogv ts webm wmv                     |

Photos are turned the way the camera says they were held. An animated GIF or
WebP shows its first frame. A picture larger than the graphics card can hold is
shrunk to fit it; the status line still gives its own size.

An SVG has no pixels of its own, only the size it asks for, so rView draws it
again whenever the zoom or the window changes and it stays sharp however close
you look. Text in it uses the system's fonts. AVIF, SVG and SVGZ open on Linux
only; on Windows they are left to other programs.

## Keys

A number typed first repeats a key or names a file: `3n` goes three files on,
`12G` goes to the twelfth. The status line shows what has been typed so far.
Each file opens fitted and upright.

### Everywhere

| Keys                                         | Action                                  |
| -------------------------------------------- | --------------------------------------- |
| `n` `p`, `J` `K`, `Page Down` `Page Up`      | Next or previous file in the folder     |
| `gg` or `Home`, `G` or `End`                 | First or last file                      |
| `12G`, `12gg` or `:12` then `Enter`          | File 12                                 |
| `r`                                          | Turn a quarter turn clockwise           |
| `R`                                          | Reload the file and read the folder again |
| `o`                                          | Open another file                       |
| `f` or `F11`                                 | Full screen                             |
| `Esc`                                        | Clear any message; after a count or `g`, only drop it |
| `q` or `:q`                                  | Quit                                    |

### Pictures

| Keys                       | Action                                                      |
| -------------------------- | ----------------------------------------------------------- |
| `h` `j` `k` `l` or arrows  | Move the picture, when it is larger than the window         |
| `+` or `=`, `-`            | Zoom in, out                                                |
| `a`                        | Fit the whole picture, but never larger than its own pixels |
| `s`                        | Fill the window's width                                     |
| `z`                        | The picture's own pixels, one to one with the screen's      |
| `Space`, `Shift + Space`   | Next or previous file                                       |

### Videos

| Keys                       | Action                                         |
| -------------------------- | ---------------------------------------------- |
| `Space`                    | Play or pause                                  |
| `h` `l` or `Left` `Right`  | Five seconds back or on                        |
| `H` `L`                    | A minute back or on                            |
| `j` `k` or `Down` `Up`     | Volume down or up                              |
| `m`                        | Mute                                           |
| `v`                        | Next subtitle track, then off                  |
| `,` `.`                    | A frame back or on                             |

A video starts playing when it is reached and stays on its last frame at the
end. Each one starts upright and playing; the volume and mute carry over.
Subtitle files beside a video are found when their name starts with the
video's.

### The mouse and the status line

Over a picture the wheel zooms around the pointer (`Ctrl` with the wheel, or a
pinch, too) and dragging moves it. A click on a video plays or pauses it. A
double click goes full screen.

The status line shows the file's name, or a message, on the left; on the right
any count being typed, which file of how many, and then for a picture its size,
the zoom (`fit` or `width` when it follows the window) and the turn, or for a
video whether it is paused, where it is, the volume and its size. Under it, a
thin row shows the keys that matter for what is on screen; when the window is
too narrow for them all, the least used drop off the end.

## Tests

```powershell
.\get-mpv.ps1                                # once on Windows; the video tests load libmpv
cargo test -p rview
cargo clippy -p rview --all-targets -- -D warnings
```

The tests write their own pictures with the `image` crate and their own SVGs,
and decode them, directly and through the loader thread. AVIF is the
exception: nothing in Rust writes one without building an encoder, so
`tests/pictures/two-colours.avif` is a 329-byte file made with ffmpeg. The video tests have mpv make its own
test pattern (`av://lavfi:testsrc`), load it with no window or sound, and check
its state, pausing, muting and a broken file; they fail with "the video tests
need libmpv" when it is missing. The folder order, the zoom, move and turn
maths, the keys and the key hints have tests of their own.

## How it is put together

| File                  | Job                                                          |
| --------------------- | ------------------------------------------------------------ |
| `src/main.rs`         | Command line and the window                                  |
| `src/app.rs`          | The window: state, drawing, keys and mouse, status line      |
| `src/folder.rs`       | The files to step through: which kinds, and in what order    |
| `src/view.rs`         | Where a picture sits: zoom, turn, and how far it has moved   |
| `src/keys.rs`         | What each Vim key does, and the line typed after `:`         |
| `src/footer.rs`       | Which key hints the row under the status line shows          |
| `src/picture.rs`      | Decoding a picture, turned upright and shrunk if need be; drawing an SVG at a size |
| `src/loader.rs`       | The thread that decodes pictures                             |
| `src/video.rs`        | Playing a video with libmpv and drawing its frames           |
| `src/video/mpv.rs`    | The part of libmpv's C interface rView uses, loaded at run time |
| `src/video/linux.rs`, `src/video/win32.rs` | libmpv's name and OpenGL's functions on each system |
| `get-mpv.ps1`, `get-mpv.sh` | Downloading libmpv on Windows; checking for it on Linux |
| `install.ps1`, `install.sh` | Building, installing, updating and uninstalling        |

Pictures are decoded on a thread of their own, so a large photo never holds up
the window. The window asks for the picture on screen first and then the next
and previous ones, so `n` and `p` usually find them ready; a newer list
replaces the old one between pictures, so a quick run of `n` decodes only where
it stops. Pictures further away are let go, to free the graphics card.

An SVG is drawn first at its own size. When the zoom or the window would show
it more than a twentieth larger or smaller than it was drawn, the window asks
the loader to draw it again at the size on screen, ahead of any picture still
waiting; until that comes it scales the old drawing.

mpv decodes, keeps time and plays the sound on threads of its own. Through its
render interface it draws each frame into a picture rView owns on the graphics
card, which the window copies into the view as it paints; mpv wakes the window
for each new frame, so a paused video costs nothing.

How keys are gathered into counts and presses, the status line and the row of
hints, the file dialog, the crash message and opening the window come from
[crates/viewer](../../crates/viewer/), shared with rPDF.

rView keeps no files of its own: no config, no history, no log.
