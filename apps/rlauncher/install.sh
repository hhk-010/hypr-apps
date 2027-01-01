#!/bin/sh
# Builds rLauncher and installs it for the current user: the program goes to ~/.local/lib/rLauncher, a link to it in
# ~/.local/bin, a desktop entry lists it in the app menu, and it is started in
# the background. Noctalia's template for its colours goes beside the program. Run it again after a change to update the installed copy.
#
# rLauncher is made for Hyprland: it binds its hotkeys there itself while it
# runs. Starting it at sign-in is up to the config's start_at_login (see the
# README).
#
# --download installs the newest build from GitHub instead of building here.
#
# --uninstall stops rLauncher and removes the program, the link, the desktop
# entry and the autostart entry. The config and the clipboard history are kept.
set -eu

name=rLauncher
here="$(cd "$(dirname "$0")" && pwd)"
# Cargo builds every app in the workspace into the target folder at its root.
built="$here/../../target/release/$name"
install_folder="$HOME/.local/lib/$name"
program="$install_folder/$name"
link="$HOME/.local/bin/$name"
applications="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
entry="$applications/$name.desktop"
icon="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps/$name.svg"
autostart="${XDG_CONFIG_HOME:-$HOME/.config}/autostart/$name.desktop"
template="$install_folder/noctalia-template.toml"

# Asks the running copy to quit, as the Quit command does, and waits for it.
stop_running_copy() {
    [ -x "$program" ] || return 0
    "$program" --quit || true
    for _ in 1 2 3 4 5 6 7 8 9 10; do
        pgrep -x "$name" >/dev/null || return 0
        sleep 1
    done
}

# Removes only what the install put there, never a whole folder with other files in it.
if [ "${1:-}" = "--uninstall" ]; then
    stop_running_copy
    rm -f "$entry" "$icon" "$program" "$autostart" "$template"
    [ -L "$link" ] && rm -f "$link"
    rmdir "$install_folder" 2>/dev/null || true
    echo "Removed $name. Its config and clipboard history are kept."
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

# The program is written beside its place and then renamed onto it, so a copy
# still running keeps the old file until it quits.
stop_running_copy
mkdir -p "$install_folder" "$(dirname "$link")" "$applications" "$(dirname "$icon")"
cp "$here/icon.svg" "$icon"
cp "$built" "$program.new" && mv -f "$program.new" "$program"
ln -sfn "$program" "$link"
cp "$here/noctalia/rlauncher.toml" "$template"

# The desktop entry quotes the program only when its path needs it. Outside a
# desktop environment that opens files itself, as under Hyprland, xdg-open takes
# the first word of Exec as it stands, finds no program named with the quotes,
# and gives the file to the browser instead.
case "$program" in
    *[!A-Za-z0-9/._+-]*) exec_program="\"$program\"" ;;
    *) exec_program="$program" ;;
esac

# StartupWMClass matches the window's app id, which the window rules match too.
cat >"$entry" <<ENTRY
[Desktop Entry]
Type=Application
Name=$name
Comment=Keyboard launcher for apps, files and clipboard history
Exec=$exec_program
Icon=$name
Terminal=false
Categories=Utility;
StartupWMClass=$name
ENTRY

# Started by Hyprland while it runs, so the copy, and the list and hand keyword
# commands it runs itself, get the session's environment rather than this
# terminal's: a Python venv or tmux's variables would otherwise reach them until
# the next sign-in.
started=
case "$program" in
    *[\'\"\\]*) ;;
    *)
        if [ -n "${HYPRLAND_INSTANCE_SIGNATURE:-}" ] && command -v hyprctl >/dev/null 2>&1 &&
            [ "$(hyprctl dispatch "hl.dsp.exec_cmd('\"$program\" --background')" 2>/dev/null)" = ok ]; then
            started=yes
        fi
        ;;
esac
if [ -z "$started" ]; then
    # In a session of its own, so closing this terminal does not stop it.
    setsid "$program" --background >/dev/null 2>&1 < /dev/null &
fi
echo "Installed and started $program"
