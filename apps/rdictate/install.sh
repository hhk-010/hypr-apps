#!/bin/sh
# Builds rDictate and installs it for the current user: the program goes to
# ~/.local/lib/rDictate and a link to it in ~/.local/bin (the path the
# push-to-talk binds name), and get-model.sh fetches the speech model if it is
# missing. Run it again after a change: the running copy is stopped, and the
# next press starts the new build.
#
# --download installs the newest build from GitHub instead of building here.
#
# --uninstall stops the running copy and removes the program and the link,
# and leaves the config and the model.
set -eu

name=rDictate
here="$(cd "$(dirname "$0")" && pwd)"
# Cargo builds every app in the workspace into the target folder at its root.
built="$here/../../target/release/$name"
install_folder="$HOME/.local/lib/$name"
program="$install_folder/$name"
link="$HOME/.local/bin/$name"

if [ "${1:-}" = "--uninstall" ]; then
    [ -x "$program" ] && "$program" --quit >/dev/null 2>&1 || true
    rm -f "$program"
    [ -L "$link" ] && rm -f "$link"
    rmdir "$install_folder" 2>/dev/null || true
    echo "Removed $name."
    exit 0
fi

if [ "${1:-}" = "--download" ]; then
    built="$here/../../target/download/$name"
    if ! "$here/../../get-release.sh" "$name"; then
        echo "The download failed, so the installed copy was left as it was." >&2
        exit 1
    fi
else
    # A terminal opened before Rust was installed does not have cargo on its PATH.
    cargo=$(command -v cargo || echo "$HOME/.cargo/bin/cargo")
    if [ ! -x "$cargo" ]; then
        echo "cargo was not found. Install Rust from https://rustup.rs and run this again." >&2
        exit 1
    fi
    # whisper.cpp is built from source with the program.
    for tool in cmake clang; do
        if ! command -v "$tool" >/dev/null; then
            echo "$tool was not found; building whisper.cpp needs it (pacman -S cmake clang)." >&2
            exit 1
        fi
    done
    if ! command -v glslc >/dev/null || [ ! -e /usr/include/vulkan/vulkan.h ] || [ ! -d /usr/include/spirv ]; then
        echo "whisper.cpp's part for the graphics card needs more to build:" >&2
        echo "pacman -S --needed shaderc vulkan-headers spirv-headers vulkan-icd-loader" >&2
        exit 1
    fi
    if ! "$cargo" build --release --manifest-path "$here/Cargo.toml"; then
        echo "The build failed, so the installed copy was left as it was." >&2
        exit 1
    fi
fi

# Written beside its place and renamed onto it, so a running copy keeps its file.
mkdir -p "$install_folder" "$(dirname "$link")"
cp "$built" "$program.new" && mv -f "$program.new" "$program"
ln -sfn "$program" "$link"
"$program" --quit >/dev/null 2>&1 || true

"$here/get-model.sh" || echo "Note: without the speech model rDictate records but cannot transcribe."
command -v wpctl >/dev/null || echo "Note: wpctl is not installed; rDictate asks it whether the microphone is muted."
echo "Installed $program"
