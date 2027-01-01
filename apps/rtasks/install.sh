#!/bin/sh
# Builds rTasks and installs it for the current user: the program goes to ~/.local/lib/rTasks, a link to it goes in
# ~/.local/bin, and two desktop entries put rTasks and "New task" (rTasks
# --add) in the app menu and the launcher. Run it again after a change to
# update the installed copy.
#
# rTasks reads the Todoist token with bws, Bitwarden Secrets Manager's tool;
# the install says so when bws is missing, and installs rTasks all the same.
#
# --download installs the newest build from GitHub instead of building here.
#
# --uninstall stops the installed copy and removes the program, the link, the icon and
# the desktop entries.
set -eu

name=rTasks
here="$(cd "$(dirname "$0")" && pwd)"
# Cargo builds every app in the workspace into the target folder at its root.
built="$here/../../target/release/$name"
install_folder="$HOME/.local/lib/$name"
program="$install_folder/$name"
link="$HOME/.local/bin/$name"
applications="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
entry="$applications/$name.desktop"
icon="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps/$name.svg"
add_entry="$applications/$name-add.desktop"

# Stops the installed copy if it runs: a copy started as $link or as $program
# runs $program, and every other rTasks (a development build) is left alone.
stop_installed() {
    for pid in $(pgrep -x "$name" 2>/dev/null); do
        case "$(readlink "/proc/$pid/exe" 2>/dev/null)" in
            "$program" | "$program (deleted)") kill "$pid" 2>/dev/null || true ;;
        esac
    done
}

# Removes only what the install put there, never a whole folder with other files in it.
if [ "${1:-}" = "--uninstall" ]; then
    stop_installed
    rm -f "$entry" "$icon" "$add_entry" "$program"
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
# written beside its place and then renamed onto it.
mkdir -p "$install_folder" "$(dirname "$link")" "$applications" "$(dirname "$icon")"
cp "$here/icon.svg" "$icon"
cp "$built" "$program.new" && mv -f "$program.new" "$program"
ln -sfn "$program" "$link"

# The running copy keeps the old program and takes every later start, so it
# is stopped and the next start is the new one. It is told by the file it
# runs, which has just been replaced, so the kernel calls it deleted.
stop_installed

# Quoted only when the path needs it: outside a desktop environment xdg-open
# takes Exec's first word as it stands. StartupWMClass matches the app id each
# window is given, so the dock groups an open window under its entry.
case "$program" in
    *[!A-Za-z0-9/._+-]*) exec_program="\"$program\"" ;;
    *) exec_program="$program" ;;
esac
cat >"$entry" <<ENTRY
[Desktop Entry]
Type=Application
Name=$name
GenericName=Tasks
Comment=Todoist's lists and tasks with Vim keys
Exec=$exec_program
Icon=$name
Terminal=false
Categories=Office;ProjectManagement;
StartupWMClass=$name
ENTRY
cat >"$add_entry" <<ENTRY
[Desktop Entry]
Type=Application
Name=New task
Comment=Add a task to Todoist in Quick Add's words
Exec=$exec_program --add
Icon=$name
Terminal=false
Categories=Office;ProjectManagement;
StartupWMClass=$name-add
ENTRY

echo "Installed $program"
if ! command -v bws >/dev/null; then
    echo "bws (Bitwarden Secrets Manager's tool) was not found: rTasks reads the Todoist token with it." >&2
fi
