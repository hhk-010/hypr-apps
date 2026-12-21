#!/bin/sh
# Downloads Whisper's speech model, base.en from whisper.cpp (148 MB), to
# where config.toml looks for it by default, ~/.local/share/whisper. That is
# where the dotfiles' old dictate script kept it, so one already there is used
# as it is.
#
# The download is checked against a known hash before it is put in place.
# Running it again does nothing once the model is there. A different model
# (tiny.en is faster, small.en hears more) goes wherever config.toml's
# [model] file says.
set -eu

url=https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin
sha256=a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002
model="${XDG_DATA_HOME:-$HOME/.local/share}/whisper/ggml-base.en.bin"

if [ -f "$model" ]; then
    echo "The speech model is already in $model"
    exit 0
fi

mkdir -p "$(dirname "$model")"
part="$model.part"
trap 'rm -f "$part"' EXIT
curl --fail --location --progress-bar --output "$part" "$url"
if ! echo "$sha256  $part" | sha256sum --check --status; then
    echo "The model download does not have the expected hash, so it was not used." >&2
    exit 1
fi
mv "$part" "$model"
echo "The speech model is now in $model"
