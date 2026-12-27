#!/bin/sh
# Downloads one app's program, such as rTasks, from the repo's GitHub release
# into target/download, for its install.sh --download. GitHub builds every app
# after each push to main (.github/workflows/release.yml) and keeps the newest
# build in the one release named "latest".
#
# The program is checked against the release's own list of hashes, so one cut
# short, or fetched while the release was being replaced, is never installed.
# When the release and this checkout are not the same code, it says so.
#
# HYPR_APPS_RELEASE names another place to download from, such as a fork's.
set -eu

name="$1"
root="$(cd "$(dirname "$0")" && pwd)"
release="${HYPR_APPS_RELEASE:-https://github.com/hhk-010/hypr-apps/releases/download/latest}"
folder="$root/target/download"

if [ "$(uname -m)" != x86_64 ]; then
    echo "The release has programs for x86_64 only. Run install.sh without --download to build $name here." >&2
    exit 1
fi

mkdir -p "$folder"
part="$(mktemp -d "$folder/.part.XXXXXX")"
trap 'rm -rf "$part"' EXIT
for file in SHA256SUMS COMMIT "$name"; do
    if ! curl --fail --silent --show-error --location --output "$part/$file" "$release/$file"; then
        echo "$file could not be downloaded from $release" >&2
        exit 1
    fi
done
hash="$(awk -v name="$name" '$2 == name { print $1 }' "$part/SHA256SUMS")"
if [ -z "$hash" ] || ! echo "$hash  $part/$name" | sha256sum --check --status; then
    echo "The $name download does not have the hash the release lists, so it was not used." >&2
    echo "The release may be being replaced right now; try again in a few minutes." >&2
    exit 1
fi

# Built for a current Arch: on an older system the program may ask for newer
# libraries than there are, and it is better to hear that before the installed
# copy is replaced.
chmod +x "$part/$name"
missing="$(ldd "$part/$name" 2>&1 | grep 'not found' || true)"
if [ -n "$missing" ]; then
    echo "$name from the release does not run on this system, so it was not used:" >&2
    echo "$missing" >&2
    echo "Update the system, or run install.sh without --download to build it here." >&2
    exit 1
fi
mv -f "$part/$name" "$folder/$name"

# Only the code that goes into the programs counts; a changed README or
# script does not make the release old.
commit="$(cat "$part/COMMIT")"
short="$(printf %.7s "$commit")"
if ! git -C "$root" rev-parse --git-dir >/dev/null 2>&1; then
    :
elif ! git -C "$root" cat-file -e "$commit^{commit}" 2>/dev/null; then
    echo "Note: the release was built from $short, which this checkout does not have; git pull brings it in."
elif ! git -C "$root" diff --quiet "$commit" -- apps crates Cargo.toml Cargo.lock ':!*.md' ':!*.sh'; then
    if git -C "$root" merge-base --is-ancestor "$commit" HEAD; then
        echo "Note: the release was built from $short, so it lacks the changes made here since."
    else
        echo "Note: the release was built from $short, which is not the code checked out here; git pull may bring it in."
    fi
fi
echo "Downloaded $name, built from $short"
