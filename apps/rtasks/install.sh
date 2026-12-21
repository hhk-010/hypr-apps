#!/bin/sh
# Builds rTasks and installs it for the current user, the Linux twin of
# install.ps1: the program goes to ~/.local/lib/rTasks, a link to it goes in
# ~/.local/bin, and two desktop entries put rTasks and "New task" (rTasks
# --add) in the app menu and the launcher. Run it again after a change to
# update the installed copy.
#
# rTasks reads the Todoist token through Bitwarden's command line tool; the
# install says so when bw is missing, and installs rTasks all the same.
#
# --uninstall removes the program, the link and the desktop entries.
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
add_entry="$applications/$name-add.desktop"

# Removes only what the install put there, never a whole folder with other files in it.
if [ "${1:-}" = "--uninstall" ]; then
    rm -f "$entry" "$add_entry" "$program"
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
# written beside its place and then renamed onto it; an open rTasks keeps the old one.
mkdir -p "$install_folder" "$(dirname "$link")" "$applications"
cp "$built" "$program.new" && mv -f "$program.new" "$program"
ln -sfn "$program" "$link"

# StartupWMClass matches the app id each window is given, so the dock groups
# an open window under its entry.
cat >"$entry" <<ENTRY
[Desktop Entry]
Type=Application
Name=$name
GenericName=Tasks
Comment=Todoist's lists and tasks with Vim keys
Exec="$program"
Terminal=false
Categories=Office;ProjectManagement;
StartupWMClass=$name
ENTRY
cat >"$add_entry" <<ENTRY
[Desktop Entry]
Type=Application
Name=New task
Comment=Add a task to Todoist in Quick Add's words
Exec="$program" --add
Terminal=false
Categories=Office;ProjectManagement;
StartupWMClass=$name-add
ENTRY

echo "Installed $program"
if ! command -v bw >/dev/null; then
    echo "Bitwarden's command line tool (bw) was not found: rTasks reads the Todoist token with it." >&2
fi
