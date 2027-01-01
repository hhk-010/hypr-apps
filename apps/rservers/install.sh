#!/bin/sh
# Builds rServers and installs it for the current user: the program goes to
# ~/.local/lib/rServers, a link to it goes in ~/.local/bin, and a desktop entry
# puts it in the app menu and the launcher. Run it again after a change to
# update the installed copy.
#
# --download installs the newest build from GitHub instead of building here.
#
# --uninstall stops the installed copy and removes the program, the link, the icon and
# the desktop entry.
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
icon="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps/$name.svg"
lock="${XDG_RUNTIME_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/$name}/$name.job.lock"

# Stops the installed copy if it runs, so the popup key starts the new one: a
# copy started as $link or as $program runs $program, and every other rServers
# (a development build) is left alone. A copy running a command holds $lock and
# is left to finish it, since stopping it would cut media-stack off half way.
stop_installed() {
    if [ -e "$lock" ] && command -v flock >/dev/null && ! flock -n "$lock" true 2>/dev/null; then
        echo "$name is running a command, so it was left running: close it once it ends to start the new one." >&2
        return
    fi
    for pid in $(pgrep -x "$name" 2>/dev/null); do
        case "$(readlink "/proc/$pid/exe" 2>/dev/null)" in
            "$program" | "$program (deleted)") kill "$pid" 2>/dev/null || true ;;
        esac
    done
}

# Removes only what the install put there, never a whole folder with other files in it.
if [ "${1:-}" = "--uninstall" ]; then
    stop_installed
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

# Copying over a running program would change the file under it, so it is
# written beside its place and then renamed onto it; the bar's --status
# running at that moment keeps the old one.
mkdir -p "$install_folder" "$(dirname "$link")" "$applications" "$(dirname "$icon")"
cp "$here/icon.svg" "$icon"
cp "$built" "$program.new" && mv -f "$program.new" "$program"
ln -sfn "$program" "$link"
stop_installed

# Quoted only when the path needs it: outside a desktop environment xdg-open
# takes Exec's first word as it stands. StartupWMClass matches the window's app
# id, so the dock groups an open window under its entry.
case "$program" in
    *[!A-Za-z0-9/._+-]*) exec_program="\"$program\"" ;;
    *) exec_program="$program" ;;
esac
cat >"$entry" <<ENTRY
[Desktop Entry]
Type=Application
Name=$name
GenericName=Servers
Comment=Tailscale, Jellyfin, Moonshine and the download stack, with their state
Exec=$exec_program
Icon=$name
Terminal=false
Categories=Network;System;Monitor;
StartupWMClass=$name
ENTRY

echo "Installed $program"
if [ ! -x "$HOME/.local/bin/media-stack" ]; then
    echo "media-stack was not found in ~/.local/bin: s, S, R and c run it (the dotfiles install it)." >&2
fi
