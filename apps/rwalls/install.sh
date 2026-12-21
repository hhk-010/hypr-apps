#!/bin/sh
# Builds rWalls and installs it for the current user: the program goes to
# ~/.local/lib/rWalls, a link to it goes in ~/.local/bin, and a desktop entry
# puts rWalls in the app menu and the launcher. Run it again after a change to
# update the installed copy; an open rWalls keeps running the old one.
#
# rWalls sets the wallpaper through Noctalia's command line and finds the
# focused monitor through Hyprland; the install says so when noctalia is
# missing, and installs rWalls all the same.
#
# --uninstall removes the program, the link and the desktop entry, and leaves
# the config and the cached thumbnails.
set -eu

name=rWalls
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

# Written beside its place and renamed onto it, so a running rWalls keeps its file.
mkdir -p "$install_folder" "$(dirname "$link")" "$applications"
cp "$built" "$program.new" && mv -f "$program.new" "$program"
ln -sfn "$program" "$link"

# StartupWMClass matches the window's app id, so the dock groups an open
# window under its entry.
cat >"$entry" <<ENTRY
[Desktop Entry]
Type=Application
Name=$name
GenericName=Wallpapers
Comment=Pick a wallpaper from the folder or Wallhaven, cropped to the monitor
Exec="$program"
Terminal=false
Categories=Graphics;Viewer;
Keywords=wallpaper;background;wallhaven;
StartupWMClass=$name
ENTRY

echo "Installed $program"
if ! command -v noctalia >/dev/null; then
    echo "Noctalia's command line (noctalia) was not found: rWalls sets the wallpaper with it." >&2
fi
