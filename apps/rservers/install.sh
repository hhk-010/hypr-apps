#!/bin/sh
# Builds rServers and installs it for the current user: the program goes to
# ~/.local/lib/rServers, a link to it goes in ~/.local/bin, and a desktop entry
# puts it in the app menu and the launcher. Run it again after a change to
# update the installed copy.
#
# --uninstall removes the program, the link and the desktop entry.
set -eu

name=rServers
here="$(cd "$(dirname "$0")" && pwd)"
# Cargo builds every app in the workspace into the target folder at its root.
built="$here/../../target/release/$name"
install_folder="$HOME/.local/lib/$name"
program="$install_folder/$name"
link="$HOME/.local/bin/$name"
applications="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
entry="$applications/$name.desktop"

# Removes only what the install put there, never a whole folder with other files in it.
if [ "${1:-}" = "--uninstall" ]; then
    rm -f "$entry" "$program"
    [ -L "$link" ] && rm -f "$link"
    rmdir "$install_folder" 2>/dev/null || true
    echo "Removed $name."
    exit 0
fi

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

# Copying over a running program would change the file under it, so it is
# written beside its place and then renamed onto it; an open rServers, and the
# bar's --status running at that moment, keep the old one.
mkdir -p "$install_folder" "$(dirname "$link")" "$applications"
cp "$built" "$program.new" && mv -f "$program.new" "$program"
ln -sfn "$program" "$link"

# StartupWMClass matches the window's app id, so the dock groups an open
# window under its entry.
cat >"$entry" <<ENTRY
[Desktop Entry]
Type=Application
Name=$name
GenericName=Servers
Comment=Tailscale, Jellyfin, Sunshine and the download stack, with their state
Exec="$program"
Terminal=false
Categories=Network;System;Monitor;
StartupWMClass=$name
ENTRY

echo "Installed $program"
if [ ! -x "$HOME/.local/bin/media-stack" ]; then
    echo "media-stack was not found in ~/.local/bin: s, S, R and c run it (the dotfiles install it)." >&2
fi
