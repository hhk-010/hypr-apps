#!/bin/sh
# Builds rPDF and installs it for the current user: the program and PDFium go
# to ~/.local/lib/rPDF, a link to the program goes in ~/.local/bin, and a desktop entry puts rPDF in the app menu
# and in the "Open with" list for PDFs. Run it again after a change to update
# the installed copy.
#
# It does not make rPDF the default for PDFs; `xdg-mime default rPDF.desktop
# application/pdf` does, or the file manager's "Open with" settings.
#
# --download installs the newest build from GitHub instead of building here.
#
# --uninstall removes the program, PDFium, the link, the icon and the desktop entry.
set -eu

name=rPDF
here="$(cd "$(dirname "$0")" && pwd)"
# Cargo builds every app in the workspace into the target folder at its root.
built="$here/../../target/release/$name"
install_folder="$HOME/.local/lib/$name"
program="$install_folder/$name"
link="$HOME/.local/bin/$name"
applications="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
entry="$applications/$name.desktop"
icon="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps/$name.svg"

# The menus read a cache of which programs open which types; refresh it when the
# tool that writes it is installed. Without it the desktop entry still works.
refresh_menus() {
    if command -v update-desktop-database >/dev/null; then
        update-desktop-database "$applications" || true
    fi
}

# Removes only what the install put there, never a whole folder with other files in it.
if [ "${1:-}" = "--uninstall" ]; then
    rm -f "$entry" "$icon" "$program" "$install_folder/libpdfium.so"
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
"$here/get-pdfium.sh"

# Copying over a running program would change the file under it, so each file is
# written beside its place and then renamed onto it; an open rPDF keeps the old one.
mkdir -p "$install_folder" "$(dirname "$link")" "$applications" "$(dirname "$icon")"
cp "$here/icon.svg" "$icon"
cp "$built" "$program.new" && mv -f "$program.new" "$program"
cp "$here/pdfium/libpdfium.so" "$install_folder/libpdfium.so.new"
mv -f "$install_folder/libpdfium.so.new" "$install_folder/libpdfium.so"
# rPDF looks for PDFium beside the program it was started as, and Linux reports
# that through the link's target, so the link finds it too.
ln -sfn "$program" "$link"

# The desktop entry quotes the program only when its path needs it. Outside a
# desktop environment that opens files itself, as under Hyprland, xdg-open takes
# the first word of Exec as it stands, finds no program named with the quotes,
# and gives the file to the browser instead.
case "$program" in
    *[!A-Za-z0-9/._+-]*) exec_program="\"$program\"" ;;
    *) exec_program="$program" ;;
esac

# StartupWMClass matches the app id main.rs gives the window, so the dock groups
# an open rPDF under this entry.
cat >"$entry" <<ENTRY
[Desktop Entry]
Type=Application
Name=$name
GenericName=PDF Viewer
Comment=PDF viewer with Vim keys
Exec=$exec_program %f
Icon=$name
Terminal=false
MimeType=application/pdf;
Categories=Office;Viewer;
StartupWMClass=$name
ENTRY
refresh_menus

echo "Installed $program"
echo "To open PDFs with it by default: xdg-mime default $name.desktop application/pdf"
