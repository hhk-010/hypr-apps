#!/bin/sh
# Builds rLibrary and installs it for the current user: the program goes to
# ~/.local/lib/rLibrary, a link to it goes in ~/.local/bin, and a desktop entry
# puts rLibrary in the app menu and the launcher. Run it again after a change to
# update the installed copy; an open rLibrary keeps running the old one.
#
# --download installs the newest build from GitHub instead of building here.
#
# --uninstall removes the program, the link, the icon and the desktop entry, and leaves
# the config and the cached covers.
set -eu

name=rLibrary
here="$(cd "$(dirname "$0")" && pwd)"
# Cargo builds every app in the workspace into the target folder at its root.
built="$here/../../target/release/$name"
install_folder="$HOME/.local/lib/$name"
program="$install_folder/$name"
link="$HOME/.local/bin/$name"
applications="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
entry="$applications/$name.desktop"
icon="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps/$name.svg"

if [ "${1:-}" = "--uninstall" ]; then
    rm -f "$entry" "$icon" "$program"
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

# Written beside its place and renamed onto it, so a running rLibrary keeps its file.
mkdir -p "$install_folder" "$(dirname "$link")" "$applications" "$(dirname "$icon")"
cp "$here/icon.svg" "$icon"
cp "$built" "$program.new" && mv -f "$program.new" "$program"
ln -sfn "$program" "$link"

# Quoted only when the path needs it: outside a desktop environment xdg-open
# takes Exec's first word as it stands. StartupWMClass is the window's app id.
case "$program" in
    *[!A-Za-z0-9/._+-]*) exec_program="\"$program\"" ;;
    *) exec_program="$program" ;;
esac
# It was called rShelf until December 2026: take its config and covers over, and remove the old program.
old=rShelf
new_config="${XDG_CONFIG_HOME:-$HOME/.config}/$name"
old_config="${XDG_CONFIG_HOME:-$HOME/.config}/$old"
if [ -f "$old_config/config.toml" ] && [ ! -e "$new_config" ]; then
    mkdir -p "$new_config"
    sed "s/$old/$name/g" "$old_config/config.toml" >"$new_config/config.toml"
    rm -f "$old_config/config.toml"
    rmdir "$old_config" 2>/dev/null || true
fi
new_cache="${XDG_CACHE_HOME:-$HOME/.cache}/$name"
old_cache="${XDG_CACHE_HOME:-$HOME/.cache}/$old"
[ -d "$old_cache" ] && [ ! -e "$new_cache" ] && mv "$old_cache" "$new_cache"
rm -f "$applications/$old.desktop" "$HOME/.local/lib/$old/$old"
[ -L "$HOME/.local/bin/$old" ] && rm -f "$HOME/.local/bin/$old"
rmdir "$HOME/.local/lib/$old" 2>/dev/null || true

cat >"$entry" <<ENTRY
[Desktop Entry]
Type=Application
Name=$name
GenericName=Library
Comment=The vault's anime, manga, books, games, movies and series, with Vim keys
Exec=$exec_program
Icon=$name
Terminal=false
Categories=Office;
StartupWMClass=$name
ENTRY

if ! command -v bws >/dev/null; then
    echo "Note: bws (Bitwarden Secrets Manager's tool) is not installed; rLibrary needs it to change anime and manga on AniList."
fi
echo "Installed $program"
