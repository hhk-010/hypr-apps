# rMatrix

The falling characters of The Matrix in a terminal. It replaces `cmatrix`, whose
packaged build cannot show the Japanese characters and paints a grey background
under Noctalia's theme.

- The film's characters: half-width katakana, digits and a few signs. Or only
  numbers, letters, zeros and ones, or characters of your own.
- Each drop starts with a bright character and fades out behind it.
- The colours are the terminal's own, asked for at the start and every few
  seconds, so the rain follows a new theme while it runs. The background is
  never painted: a see-through terminal stays see-through.

## Keys

| Key | What it does |
| --- | --- |
| `j` / `k` | Slower / faster, 1 to 10 |
| `h` / `l` | Fewer / more drops, 1 to 10 |
| `c` | The next characters: film, numbers, letters, binary, custom |
| `Space` | Pause |
| `?` | The keys, at the bottom of the screen |
| `q`, `Esc`, `Ctrl + C` | Quit |

The arrow keys do what `h` `j` `k` `l` do.

## Install

```sh
./install.sh              # build it here
./install.sh --download   # or install the newest build from GitHub
```

It copies `rMatrix` to `~/.local/lib/rMatrix` and links it into `~/.local/bin`.
`./install.sh --uninstall` removes both.

The terminal needs 24-bit colour and a font with half-width katakana, such as
Noto Sans CJK (`noto-fonts-cjk`). A terminal that does not say what its colours
are gets the film's green on black.

## Config

`~/.config/rMatrix/config.toml`, written from `config.default.toml` on the first
run and read at each start. The keys never write to it. A mistake in it is named
at the bottom of the screen, and the default stands in.

| Option | Default | What it does |
| --- | --- | --- |
| `rain.speed` | `5` | 1 to 10: from 4 rows a second to 49, 12 at 5. Each column falls at a pace of its own around that. |
| `rain.density` | `5` | 1 to 10: how much of the screen is lit, from about 9% to 90%. |
| `rain.characters` | `"film"` | `film`, `numbers`, `letters`, `binary` or `custom`. |
| `rain.custom` | `""` | The characters of `custom`. Those two cells wide, such as kanji and emoji, are left out. While it is empty, `c` passes over it. |
| `look.colour` | `""` | The rain's colour, such as `"#00ff41"`, the film's green. Empty: the terminal's green (colour 2). |
| `look.first` | `""` | The first character of each drop. Empty: the terminal's text colour. |

`RMATRIX_HOME` moves the config, so a development copy never touches the real one.

## How it works

| File | What it holds |
| --- | --- |
| `src/main.rs` | The flags, and the loop: 30 pictures a second, with the keys in between |
| `src/rain.rs` | The drops and the characters, and the picture they make; pure |
| `src/screen.rs` | What to send for a picture: only the cells that changed, shade by shade; pure |
| `src/colours.rs` | The terminal's colours, the config's, and the shades of a tail |
| `src/input.rs` | Bytes from the terminal into keys and answers about its colours |
| `src/keys.rs` | What each key does |
| `src/characters.rs` | The sets of characters |
| `src/terminal.rs` | Taking the terminal over, and putting it back after a key, a signal or a crash |
| `src/config.rs`, `src/paths.rs` | The config and where it is, through `crates/settings` |

## Testing

`cargo test -p rmatrix`. `tests/program.rs` runs the program in a pseudo-terminal
of its own, answers its questions as a real terminal would, and checks that the
terminal is as it was after `q`, a kill and an `Esc`.
