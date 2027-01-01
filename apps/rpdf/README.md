# rPDF

A small PDF viewer for Linux, driven by Vim keys. It shows the pages in one
column, a status line and a thin row of key hints under them, and nothing else:
no toolbar, no menus, and the table of contents only when `t` asks for it. It
draws pages with [PDFium](https://pdfium.googlesource.com/pdfium/), the PDF
engine in Chrome.

## Install

rPDF is a Rust program, so it needs [Rust](https://rustup.rs). From this folder:

```sh
./install.sh              # build it here
./install.sh --download   # or install the newest build from GitHub
```

The script builds the optimised program, downloads PDFium (see below), and
copies both to `~/.local/lib/rPDF`. It links the program into `~/.local/bin`, which most
distributions put on the `PATH`, and writes a desktop entry with its icon to
`~/.local/share/applications`, which puts rPDF in the app menu and in the
**Open with** list for PDFs. Run it again after a change to update the
installed copy; an open rPDF keeps running the old one.

- `xdg-mime default rPDF.desktop application/pdf` makes rPDF the app that
  opens PDFs with a double-click.
- `./install.sh --uninstall` removes the program, PDFium, the link, the icon and the
  desktop entry.

rPDF is a Wayland program, made for Hyprland: it draws no title bar
of its own, as Hyprland expects, and its window class is `rPDF`, for window
rules. It needs nothing beyond what a Hyprland desktop already has:

- `o` asks the [desktop portal](https://flatpak.github.io/xdg-desktop-portal/)
  for a file, so the picker is whichever one the portal is set up with:
  GTK's through xdg-desktop-portal-gtk, which Hyprland's wiki suggests
  installing beside xdg-desktop-portal-hyprland, or a terminal one such as yazi
  through xdg-desktop-portal-termfilechooser. Without a portal it uses zenity.
- If rPDF crashes, it says why in a notification, which the shell (Noctalia)
  shows, through `notify-send`; without it, in a zenity box. The message also
  goes to the terminal.

### Trying a build without installing it

```sh
./get-pdfium.sh                  # once
cargo run -- some.pdf
```

## PDFium

rPDF loads PDFium, `libpdfium.so`, while running. [get-pdfium.sh](get-pdfium.sh)
downloads a prebuilt copy from
[bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries) into
`pdfium/`, which git ignores. It is pinned to build 8125, the one the
`pdfium_8125` feature in [Cargo.toml](Cargo.toml) is written for, and the
download is checked against a known SHA-256 before it is used. To move to a
newer PDFium, change the build number and hash in the script and the feature in
`Cargo.toml` together.

The installed program loads the copy next to it. A development build loads the
one in `pdfium/`.

## Opening a file

- `rPDF some.pdf` from a terminal, or **Open with** in a file manager.
- Drop a PDF on the window.
- `o` opens the file dialog.

Each file opens in its own window. Opening the same file again in a window, or
pressing `R`, reloads it in place, which suits a PDF that another program
rewrites, such as LaTeX output. The file is read whole when it opens, so pages
not yet seen still show the version opened until the reload, rather than blank
paper.

## Keys

A number typed first repeats a key or names a page: `5j` scrolls five steps,
`12G` goes to page 12. The status line shows what has been typed so far.

| Keys                                       | Action                                         |
| ------------------------------------------ | ---------------------------------------------- |
| `j` `k` or `Down` `Up`                     | Scroll down or up                              |
| `h` `l` or `Left` `Right`                  | Scroll left or right, when zoomed in           |
| `Ctrl + d` `Ctrl + u`                      | Half a screen down or up                       |
| `Ctrl + f` `Ctrl + b`, `Page Down` `Page Up` | A screen down or up                          |
| `J` `K`, `Space` `b` (or `Shift + Space`)  | Next or previous page                          |
| `gg` or `Home`, `G` or `End`               | First or last page                             |
| `12G`, `12gg` or `:12` then `Enter`        | Page 12                                        |
| `+` or `=`, `-`                            | Zoom in, out                                   |
| `s`                                        | Fit the page width to the window               |
| `a`                                        | Fit the whole page in the window (the default) |
| `r`                                        | Turn the pages a quarter turn clockwise        |
| `i`                                        | Dark pages: colours inverted, for night reading |
| `/` then text then `Enter`                 | Search forwards                                |
| `?` then text then `Enter`                 | Search backwards                               |
| `n` `N`                                    | Next or previous match, the way the search went |
| `]]` `[[`                                  | Next or previous top-level heading, as chapters |
| `][` `[]`                                  | Next or previous heading of any level          |
| `3]]`                                      | Three top-level headings on                    |
| `t`                                        | Show or hide the table of contents             |
| `Esc`                                      | Clear the search and any message; after a count or a waiting `g` `[` `]`, only drop it |
| `R`                                        | Reload the file                                |
| `o`                                        | Open another file                              |
| `F11`                                      | Full screen                                    |
| `q` or `:q`                                | Quit                                           |

Search ignores case unless the text has a capital, like Vim's `smartcase`, and
an empty search repeats the last one. While typing after `/`, `?` or `:`,
`Backspace` deletes, `Ctrl + w` deletes the last word, `Ctrl + u` clears the
line, and `Esc` or `Backspace` on an empty line closes it.

### The table of contents

Most books and papers carry a table of contents, which PDF calls an outline.
`]]` puts the next top-level heading at the top of the window and `[[` goes
back; inside a chapter, `[[` first goes back to its start, as in Vim. `][` and
`[]` do the same through every heading, sections and subsections included.
Headings go by where they sit on the page, not by the outline's order, which
some programs write wrongly. The status line shows which heading the top of the
window is under, as `2 Methods · 2.1 Samples`.

`t` opens the table of contents on the left, unfolded down to where you are:

| Keys                              | Action                                        |
| --------------------------------- | --------------------------------------------- |
| `j` `k` or `Down` `Up`            | Next or previous heading in the list          |
| `Ctrl + d` `Ctrl + u`, `Page Down` `Page Up` | Half a panel, or a whole one, down or up |
| `gg` or `Home`, `G` or `End`      | First or last heading in the list             |
| `l` or `Right`                    | Show the headings under this one, then go in  |
| `h` or `Left`                     | Fold them away, then go out to the parent     |
| `Enter`                           | Go to the heading and close the panel         |
| `t`, `q` or `Esc`                 | Close the panel                               |

A click on a title goes there and a click on its triangle folds it. Page
numbers sit on the right; a heading that leads outside the document, such as a
web address, is greyed and goes nowhere. A PDF without an outline says so when
`t` or a bracket key is pressed.

### The mouse and the status line

The mouse works too: the wheel scrolls (with `Shift` sideways), `Ctrl` with the
wheel zooms around the pointer, and dragging moves the pages.

The status line shows the file and the heading you are under, or the search, on
the left, and on the right any count being typed, the page, the zoom (`width`
or `page` when it follows the window), the turn, and `dark`.

Under it, a thin row shows the keys that matter for what is on screen: moving,
headings and search while reading, the panel's keys while it is open, and how
to finish or cancel while typing after `/`, `?` or `:`. When the window is too
narrow for them all, the least used drop off the end.

## Tests

```sh
./get-pdfium.sh                              # once; the tests load PDFium
cargo test -p rpdf
cargo clippy -p rpdf --all-targets -- -D warnings
```

The tests write small PDFs with PDFium, then open, draw, turn and search them
through the same thread the window uses. PDFium cannot write a table of
contents, so the outline tests write their PDF by hand
(`document::tests::write_pdf_with_outline`). The keys, the page layout, the
search results and the moves between headings have tests of their own that
need no PDFium.

The real window has no test here. To check it, run it under a headless sway with
`grim` for pictures and `wtype` for keys.

## How it is put together

| File              | Job                                                         |
| ----------------- | ----------------------------------------------------------- |
| `src/main.rs`     | Command line and the window                                 |
| `src/app.rs`      | The window: state, drawing, keys and mouse, status line     |
| `src/document.rs` | The thread that holds the PDF: open, draw pages, search     |
| `src/layout.rs`   | Where each page sits at a zoom and turn                     |
| `src/keys.rs`     | What each Vim key does, and the line typed after `/`, `?` and `:` |
| `src/found.rs`    | Search results and which one is current                     |
| `src/outline.rs`  | The table of contents: moving between headings, the panel   |
| `src/footer.rs`   | Which key hints the row under the status line shows         |
| `get-pdfium.sh`   | Downloading the pinned PDFium                               |
| `icon.svg`        | The icon in the app menu and the launcher                   |
| `install.sh`      | Building, installing, updating and uninstalling             |

How keys are gathered into counts and presses, the status line and the row of
hints, the file dialog, the message shown if rPDF crashes, and opening the
window come from [crates/viewer](../../crates/viewer/), which rView shares, so
the two viewers look and answer keys alike.

PDFium does all its work on one thread, the document thread, so a heavy page
never holds up the window. The window asks it for pictures of the pages on
screen, at the size they are drawn in pixels, and then of the pages either side.
Until a page's picture arrives the page shows as blank paper, and a picture for
an old zoom is stretched to fit until the new one comes. Pictures more than a
few pages from the screen are let go, so a long document does not fill the
graphics memory.

rPDF keeps no files of its own: no config, no history, no log.
