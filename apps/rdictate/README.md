# rDictate

Voice typing for Linux under Hyprland on Wayland: hold the push-to-talk key,
talk, let go, and what you said is typed into the focused window. It replaces
the dotfiles' `dictate` script (`pw-record`, `whisper-cli`, `wtype`), which
loaded Whisper's model again on every press. rDictate keeps a copy running
with the model in memory, so the text comes soon after the key is let go.

Everything happens on this PC: the sound is recorded with cpal, heard by
whisper.cpp (through whisper-rs) and typed through a Wayland virtual keyboard.
Nothing is sent anywhere.

## Install

From this folder:

```sh
./install.sh              # build it here
./install.sh --download   # or install the newest build from GitHub
```

It builds the release (whisper.cpp is built from source, so it needs `cmake`,
`clang`, `shaderc`, `vulkan-headers` and `spirv-headers`; the program itself
needs only `vulkan-icd-loader`, graphics card or not), copies `rDictate` to `~/.local/lib/rDictate`, links it as
`~/.local/bin/rDictate`, and runs `get-model.sh`, which downloads Whisper's
`base.en` model (148 MB) into `~/.local/share/whisper` and checks its hash. A
model the old script left there is used as it is. Run `install.sh` again after
a change: it stops the running copy, and the next press starts the new build.
`./install.sh --uninstall` takes the program away and leaves the config and
the model.

The key belongs to the dotfiles: Hyprland binds Right Alt to run
`rDictate --start` when it goes down and `rDictate --stop` when it comes up.
The microphone is PipeWire's default source, reached through ALSA
(`pipewire-alsa`).

## Flags

| Flag                | What it does                                                                     |
| ------------------- | -------------------------------------------------------------------------------- |
| `--start`           | Starts recording. Starts the running copy first if none runs.                    |
| `--stop`            | Stops recording, transcribes and types what was heard.                           |
| `--toggle`          | Starts, or stops if recording, for a key that is pressed rather than held.       |
| `--cancel`          | Stops recording and types nothing.                                               |
| `--serve`           | The running copy. The first `--start` starts it; a second one leaves at once.    |
| `--quit`            | Stops the running copy, once it has typed what it was given.                     |
| `--type TEXT`       | Types TEXT into the focused window as dictation would, to try the typing alone.  |
| `--transcribe FILE` | Prints what Whisper hears in a WAV file, to try a model or a prompt.             |

Presses take turns, through a lock beside the socket: a quick tap runs
`--start` and `--stop` together, and neither passes the other halfway. The lock
cannot order them, so a `--start` that arrives within 300 ms of a `--stop` that
found nothing recording is taken for that tap's own press, come in second, and
records nothing.

## What a press does

1. Down: recording starts at once, as 16 kHz mono if the device gives it, or
   as it likes and converted (averaged into one channel, brought down to
   16 kHz). If PipeWire then says the microphone is muted, the cue says so and
   the recording is dropped; asking first would clip the first word. Music
   and video that are playing are paused (MPRIS, through `busctl`) and play on
   when the recording ends, unless `pause_players` is off.
2. Up: a press under `shortest_seconds` is taken for an accident, and a
   recording that never gets louder than `quiet_peak` for silence (Whisper
   would hear "you" or "Thank you." in it). Neither is transcribed.
3. Whisper transcribes on a thread of its own, with beam search as
   `whisper-cli` does and the config's prompt, so the next recording can start
   at once. Its notes about the sound (`[BLANK_AUDIO]`, `(music)`) are dropped
   and the segments joined into one line.
4. The text is typed with a space after it, so the next dictation does not run
   into it.

A recording still going after `longest_seconds` has lost its key release and is
stopped, and nothing is typed: whoever pressed has most likely moved on, and
minutes of the room would land in whatever window has the focus by then. The
cue is Noctalia's OSD, the one pill in the middle of the screen
(`noctalia msg osd-show`): listening, transcribing, typed, or what went wrong;
on another shell it is a notification.

## The light that follows the voice

While recording, a soft light in the desktop's accent colour stands along the
bottom edge of the focused window, where the text will go, and takes the place
of the "Listening…" pill. Each word lifts it in the middle and runs out to both
sides, so the light shows the last half second, and a flat line while you talk
means the microphone hears nothing. The idea is Omarchy's. How loud you are is
measured against the room and your own loudest syllable lately, so a quiet voice
or microphone moves it too.

It takes no clicks and no keys, follows the window if it moves, and fades when
the key is let go. Drawing it takes the processor about 8% of one core while
you talk. With no window focused, or without Hyprland to ask, it stands at the
bottom of the screen; where the compositor has no layer shell (GNOME), or with
`cue.glow` off, the pill says "Listening…" instead.

## Typing and the bar's layout

A Wayland keyboard sends key numbers, not letters, so for each text rDictate
makes a keymap in which every character it needs has a key of its own, as
wtype does, and presses those keys. Any character can be typed, whatever the
real keyboard's layout.

wtype's keymap has no layout name, so Hyprland reports the layout as "none"
and Noctalia's bar showed "--" until the next switch; the dotfiles'
`noctalia-layout-resync` put it back. rDictate names its keymap after the real
keyboard's active layout (Hyprland's `devices` list), so the bar keeps showing
what it showed. That script is still needed for Noctalia's own paste keyboard,
which reports the first layout whatever the active one is.

## Config

`~/.config/rDictate/config.toml`, written on the first run from
[`config.default.toml`](config.default.toml), which explains each setting. The
running copy reads it again at the next press after it changes. A mistake in
it never stops rDictate: the defaults stand in, and the cue says what was
wrong.

| Setting                      | Default                                   |
| ---------------------------- | ----------------------------------------- |
| `model.file`                 | `~/.local/share/whisper/ggml-base.en.bin` |
| `model.gpu`                  | `false`: the processor does it            |
| `model.free_after_minutes`   | `10`, on the graphics card; `0` keeps it  |
| `model.threads`              | `0`, one for each real core               |
| `model.prompt`               | A sentence of medical terms               |
| `recording.shortest_seconds` | `0.4`                                     |
| `recording.quiet_peak`       | `0.01`                                    |
| `recording.longest_seconds`  | `300`                                     |
| `recording.pause_players`    | `true`                                    |
| `cue.show`                   | `true`; a problem shows either way        |
| `cue.glow`                   | `true`; needs `cue.show` too              |

The prompt is words Whisper should expect, which it then spells as written
there. Whisper reads only the last 224 or so tokens of it (about 150 words), so
it cannot hold a dictionary: the default is a sentence of terms from the
medical dictionary Neovim spells with (hunspell-en-med-glut), in its spelling.
Put the words it gets wrong there.

### On the graphics card

With `model.gpu = true` Whisper runs on the graphics card through Vulkan, which
makes a larger model quick enough. `large-v3-turbo` (1.6 GB) is the one to try:

```sh
cd ~/.local/share/whisper
curl -LO https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo.bin
```

```toml
[model]
file = "~/.local/share/whisper/ggml-large-v3-turbo.bin"
gpu = true
prompt = ""
```

On an RTX 4080 it takes about 0.2 s for 9 seconds of speech and 0.4 s for 21,
where `base.en` on the processor takes 0.7 s and 1 s. The default prompt was
written for `base.en`; turbo misspelt "cholecystectomy" with it and not without.
The very first start takes some seconds more, while the driver builds its
shaders. With no usable card Whisper falls back to the processor, where turbo
takes 7 s or more.

The running copy holds 1.6 GB of the card's memory. After `free_after_minutes`
without a dictation it lets go of that, for a game to use, and the next press
loads the model again while you talk, so only a short first sentence waits for
it. `rDictate --quit` frees it at once.

`RDICTATE_HOME` moves the config and the socket into one folder, so a
development copy has its own running copy and never takes the real one's
presses:

```sh
RDICTATE_HOME=/tmp/rdictate cargo run -p rdictate -- --toggle
```

## How it is put together

| File            | What it does                                                                   |
| --------------- | ------------------------------------------------------------------------------ |
| `main.rs`       | The flags, and presses taking turns                                            |
| `server.rs`     | The running copy: what each press does (`Dictation`), and the thread that transcribes and types (`work`) |
| `microphone.rs` | Recording with cpal, and asking `wpctl` whether the microphone is muted        |
| `players.rs`    | Pausing music and video while recording                                        |
| `audio.rs`      | Pure: one channel, 16 kHz, and whether a recording is a tap, silence or speech |
| `transcribe.rs` | Whisper, loaded once, on the processor or the graphics card                    |
| `text.rs`       | Pure: Whisper's text made fit to type                                          |
| `keymap.rs`     | Pure: a keymap with a key for each character, and the layout's name            |
| `keyboard.rs`   | The Wayland virtual keyboard that types                                        |
| `layout.rs`     | The real keyboard's active layout, from Hyprland                               |
| `cue.rs`        | Noctalia's OSD, or a notification                                              |
| `glow.rs`       | Pure: how loud the voice is, and the picture of its light                      |
| `overlay.rs`    | That picture on the focused window's bottom edge (wlr-layer-shell)             |
| `wav.rs`        | Reading a WAV file for `--transcribe`                                          |
| `config.rs`, `paths.rs` | The settings, and where the files are, both through `crates/settings` |

The socket is `$XDG_RUNTIME_DIR/rDictate.sock`, reached through
[crates/resident](../../crates/resident/), which rAgents uses too: a command
sends one word and nothing comes back, and a lock beside the socket keeps a
second copy from starting. The model loads on the transcribing thread as soon
as the copy starts, so a first press that starts the copy records at once and
only its typing waits.

## Tests

```sh
cargo test -p rdictate
cargo test -p rdictate -- --ignored   # a second from the real default microphone, and five of the light on the screen
```

The presses are tested with the microphone, Whisper and the typing replaced by
recorders. The typing was tried under a headless sway, into foot; the
recording through PipeWire with a virtual microphone fed by `pw-play`.
