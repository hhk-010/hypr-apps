#!/bin/sh
# Builds rShelf and installs it for the current user: the program goes to
# ~/.local/lib/rShelf, a link to it goes in ~/.local/bin, and a desktop entry
# puts rShelf in the app menu and the launcher. Run it again after a change to
# update the installed copy; an open rShelf keeps running the old one.
#
# --download installs the newest build from GitHub instead of building here.
#
# --uninstall removes the program, the link and the desktop entry, and leaves
# the config and the cached covers.
set -eu

name=rShelf
here="$(cd "$(dirname "$0")" && pwd)"
# Cargo builds every app in the workspace into the target folder at its root.
built="$here/../../target/release/$name"
install_folder="$HOME/.local/lib/$name"
program="$install_folder/$name"
link="$HOME/.local/bin/$name"
applications="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
entry="$applications/$name.desktop"

if [ "${1:-}" = "--uninstall" ]; then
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

# Written beside its place and renamed onto it, so a running rShelf keeps its file.
mkdir -p "$install_folder" "$(dirname "$link")" "$applications"
cp "$built" "$program.new" && mv -f "$program.new" "$program"
ln -sfn "$program" "$link"

# Quoted only when the path needs it: outside a desktop environment xdg-open
# takes Exec's first word as it stands. StartupWMClass is the window's app id.
case "$program" in
    *[!A-Za-z0-9/._+-]*) exec_program="\"$program\"" ;;
    *) exec_program="$program" ;;
esac
cat >"$entry" <<ENTRY
[Desktop Entry]
Type=Application
Name=$name
GenericName=Library
Comment=The vault's anime, books, games and movies, with Vim keys
Exec=$exec_program
Terminal=false
Categories=Office;
StartupWMClass=$name
ENTRY

if ! command -v bws >/dev/null; then
    echo "Note: bws (Bitwarden Secrets Manager's tool) is not installed; rShelf needs it to change anime on AniList."
fi
echo "Installed $program"
