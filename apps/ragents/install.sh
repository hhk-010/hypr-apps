#!/bin/sh
# Builds rAgents and installs it for the current user: the program goes to
# ~/.local/lib/rAgents, and a link to it goes in ~/.local/bin (the path Claude
# Code's hooks name). Run it again after a change: the running copy is stopped,
# and the next hook starts the new build.
#
# --download installs the newest build from GitHub instead of building here.
#
# --uninstall stops the running copy and removes the program and the link, and
# leaves the config and the state file.
set -eu

name=rAgents
here="$(cd "$(dirname "$0")" && pwd)"
# Cargo builds every app in the workspace into the target folder at its root.
built="$here/../../target/release/$name"
install_folder="$HOME/.local/lib/$name"
program="$install_folder/$name"
link="$HOME/.local/bin/$name"
entry="${XDG_DATA_HOME:-$HOME/.local/share}/applications/$name.desktop"

if [ "${1:-}" = "--uninstall" ]; then
    [ -x "$program" ] && "$program" --stop >/dev/null 2>&1 || true
    rm -f "$entry" "$program"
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
    if ! "$cargo" build --release --manifest-path "$here/Cargo.toml"; then
        echo "The build failed, so the installed copy was left as it was." >&2
        exit 1
    fi
fi

# Written beside its place and renamed onto it, so a running copy keeps its file.
mkdir -p "$install_folder" "$(dirname "$link")"
cp "$built" "$program.new" && mv -f "$program.new" "$program"
ln -sfn "$program" "$link"
"$program" --stop >/dev/null 2>&1 || true

# The window rAgents had until December 2026, now rProjects', had an entry in the app menu.
rm -f "$entry"

for tool in tmux pw-play; do
    command -v "$tool" >/dev/null || echo "Note: $tool is not installed; rAgents uses it."
done
echo "Installed $program"
