#!/bin/sh
# Downloads PDFium, the library rPDF draws pages with, into ./pdfium. The Linux
# twin of get-pdfium.ps1: a development build and the tests load it from there,
# and install.sh copies it next to the installed program.
#
# The build is pinned to the one the pdfium-render version in Cargo.toml was
# written for (its `pdfium_8125` feature), and the download is checked against
# a known hash before anything in it is used. Running it again does nothing
# once that build is in place.
set -eu

build=8125
url="https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F$build/pdfium-linux-x64.tgz"
sha256=e1c3ce6e270cb5e0c20816b379ad9f2c1309972697c505f508de92bf5e7d6659
folder="$(cd "$(dirname "$0")" && pwd)/pdfium"
library="$folder/libpdfium.so"

if [ -f "$library" ] && grep -qx "BUILD=$build" "$folder/VERSION" 2>/dev/null; then
    echo "PDFium $build is already in $folder"
    exit 0
fi

download="$(mktemp -d)"
trap 'rm -rf "$download"' EXIT
archive="$download/pdfium-linux-x64.tgz"
curl --fail --silent --show-error --location --output "$archive" "$url"
if ! echo "$sha256  $archive" | sha256sum --check --status; then
    echo "The PDFium download does not have the expected hash, so it was not used." >&2
    exit 1
fi
tar -xzf "$archive" -C "$download" lib/libpdfium.so VERSION LICENSE
mkdir -p "$folder"
cp "$download/lib/libpdfium.so" "$download/VERSION" "$download/LICENSE" "$folder/"
echo "PDFium $build is now in $folder"
