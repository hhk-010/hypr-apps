#!/bin/sh
# Builds rRemote and installs it for the current user: the program goes to
# ~/.local/lib/rRemote and a link to it in ~/.local/bin. Run it again after a
# change to update the installed copy. rremote.service, which runs it, belongs
# to the dotfiles; it is restarted here if it runs.
#
# --download installs the newest build from GitHub instead of building here.
#
# --uninstall stops the service and removes the program and the link.
set -eu

name=rRemote
unit=rremote.service
here="$(cd "$(dirname "$0")" && pwd)"
# Cargo builds every app in the workspace into the target folder at its root.
built="$here/../../target/release/$name"
install_folder="$HOME/.local/lib/$name"
program="$install_folder/$name"
link="$HOME/.local/bin/$name"

# Removes only what the install put there, never a whole folder with other files in it.
if [ "${1:-}" = "--uninstall" ]; then
    systemctl --user stop "$unit" 2>/dev/null || true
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
    if ! "$cargo" build --release --manifest-path "$here/Cargo.toml"; then
        echo "The build failed, so the installed copy was left as it was." >&2
        exit 1
    fi
fi

# Written beside its place and then renamed onto it, as copying over a running
# program would change the file under it.
mkdir -p "$install_folder" "$(dirname "$link")"
cp "$built" "$program.new" && mv -f "$program.new" "$program"
ln -sfn "$program" "$link"
systemctl --user try-restart "$unit" 2>/dev/null || true

echo "Installed $program"
