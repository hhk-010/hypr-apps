#!/bin/sh
# Brings every installed app up to the newest build on GitHub, without building
# anything here: each app in ~/.local/lib whose program differs from the
# release's is installed again with its install.sh --download. An app that is
# not installed is left out, and one already up to date is not restarted.
#
# A copy built here differs from the release's too, so it is replaced.
set -eu

root="$(cd "$(dirname "$0")" && pwd)"
release="${HYPR_APPS_RELEASE:-https://github.com/hhk-010/hypr-apps/releases/download/latest}"

if ! sums="$(curl --fail --silent --show-error --location "$release/SHA256SUMS")"; then
    echo "The release's list of programs could not be downloaded from $release" >&2
    exit 1
fi

installed=
failed=
for script in "$root"/apps/*/install.sh; do
    name="$(sed -n 's/^name=//p' "$script")"
    program="$HOME/.local/lib/$name/$name"
    [ -x "$program" ] || continue
    installed=yes
    hash="$(echo "$sums" | awk -v name="$name" '$2 == name { print $1 }')"
    if [ -n "$hash" ] && echo "$hash  $program" | sha256sum --check --status; then
        echo "$name is up to date"
        continue
    fi
    "$script" --download || failed="$failed $name"
done

if [ -z "$installed" ]; then
    echo "No app is installed yet; install one with its install.sh --download, such as ./apps/rlauncher/install.sh --download"
fi
if [ -n "$failed" ]; then
    echo "Not updated:$failed" >&2
    exit 1
fi
