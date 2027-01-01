#!/bin/sh
# Builds rView and installs it for the current user: the program goes to ~/.local/lib/rView, a link to it goes in
# ~/.local/bin, and a desktop entry puts rView in the app menu and in the
# "Open with" list for the pictures and videos it shows. Run it again after a
# change to update the installed copy.
#
# Videos play through the system's libmpv, which comes with its mpv package;
# without it rView still shows pictures, and the install says what to install.
#
# It does not make rView the default for any kind of file; `xdg-mime default
# rView.desktop image/png` does, one type at a time, or the file manager's
# "Open with" settings.
#
# --download installs the newest build from GitHub instead of building here.
#
# --uninstall removes the program, the link, the icon and the desktop entry.
set -eu

name=rView
here="$(cd "$(dirname "$0")" && pwd)"
# Cargo builds every app in the workspace into the target folder at its root.
built="$here/../../target/release/$name"
install_folder="$HOME/.local/lib/$name"
program="$install_folder/$name"
link="$HOME/.local/bin/$name"
applications="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
entry="$applications/$name.desktop"
icon="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps/$name.svg"
# The types of PICTURES and VIDEOS in src/folder.rs, which a test there checks.
# .avi and .mkv have two names each, since shared-mime-info renamed theirs and
# xdg-mime takes the old and the new for different types.
types="image/bmp;image/gif;image/x-icon;image/vnd.microsoft.icon;image/jpeg;image/png;image/x-portable-anymap;\
image/x-portable-bitmap;image/x-portable-graymap;image/x-portable-pixmap;image/qoi;image/x-tga;image/tiff;image/webp;\
image/avif;image/svg+xml;image/svg+xml-compressed;\
video/3gpp;video/vnd.avi;video/x-msvideo;video/x-flv;video/mp2t;video/x-m4v;video/matroska;video/x-matroska;video/quicktime;\
video/mp4;video/mpeg;video/ogg;video/webm;video/x-ms-wmv;"

# The menus read a cache of which programs open which types; refresh it when the
# tool that writes it is installed. Without it the desktop entry still works.
refresh_menus() {
    if command -v update-desktop-database >/dev/null; then
        update-desktop-database "$applications" || true
    fi
}

# Removes only what the install put there, never a whole folder with other files in it.
if [ "${1:-}" = "--uninstall" ]; then
    rm -f "$entry" "$icon" "$program"
    [ -L "$link" ] && rm -f "$link"
    rmdir "$install_folder" 2>/dev/null || true
    refresh_menus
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
# A missing libmpv only stops videos, so the install goes on after saying so.
"$here/get-mpv.sh" || true

# Copying over a running program would change the file under it, so it is
# written beside its place and then renamed onto it; an open rView keeps the old one.
mkdir -p "$install_folder" "$(dirname "$link")" "$applications" "$(dirname "$icon")"
cp "$here/icon.svg" "$icon"
cp "$built" "$program.new" && mv -f "$program.new" "$program"
ln -sfn "$program" "$link"

# The desktop entry quotes the program only when its path needs it. Outside a
# desktop environment that opens files itself, as under Hyprland, xdg-open takes
# the first word of Exec as it stands, finds no program named with the quotes,
# and gives the file to the browser instead.
case "$program" in
    *[!A-Za-z0-9/._+-]*) exec_program="\"$program\"" ;;
    *) exec_program="$program" ;;
esac

# StartupWMClass matches the app id the window is given, so the dock groups
# an open rView under this entry.
cat >"$entry" <<ENTRY
[Desktop Entry]
Type=Application
Name=$name
GenericName=Picture and Video Viewer
Comment=Picture and video viewer with Vim keys
Exec=$exec_program %f
Icon=$name
Terminal=false
MimeType=$types
Categories=Graphics;Viewer;
StartupWMClass=$name
ENTRY
refresh_menus

echo "Installed $program"
echo "To open a kind of file with it by default: xdg-mime default $name.desktop image/png"
