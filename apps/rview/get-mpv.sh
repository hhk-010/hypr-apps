#!/bin/sh
# Checks that libmpv, the library rView plays videos with, is installed. The
# Linux twin of get-mpv.ps1, but it downloads nothing: libmpv comes with the
# system's mpv package, built against the system's FFmpeg and graphics
# drivers, which a downloaded copy could not match. Pictures need nothing
# from it.
#
# It says which package to install when libmpv is missing, and fails, so
# install.sh can warn that videos will not play.
set -eu

if ldconfig -p 2>/dev/null | grep -q 'libmpv\.so\.2 '; then
    echo "libmpv is installed"
    exit 0
fi

if command -v pacman >/dev/null; then
    hint="sudo pacman -S mpv"
elif command -v apt-get >/dev/null; then
    hint="sudo apt install libmpv2"
elif command -v dnf >/dev/null; then
    hint="sudo dnf install mpv-libs"
else
    hint="install your distribution's mpv package"
fi
echo "libmpv is not installed, so rView will show pictures but not play videos. To play them: $hint" >&2
exit 1
