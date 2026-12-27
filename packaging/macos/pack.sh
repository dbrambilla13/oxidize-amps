#!/usr/bin/env bash
# Pack the source of a commit into a zip that installs Oxidize Amps on a Mac with no GitHub
# account: unzip it and open "Install Oxidize Amps.command", which runs install.sh --source on the
# source inside. Runs on Linux or macOS, from anywhere in the repository.
#
#   bash packaging/macos/pack.sh [REV] [OUT_DIR]     # default: HEAD, the current directory
#
# The zip holds the tracked files of REV (no build output, no IRs) and a COMMIT file naming it.
set -euo pipefail

rev="${1:-HEAD}"
out="${2:-.}"
root="$(git rev-parse --show-toplevel)"
sha="$(git -C "$root" rev-parse --short "$rev")"
name="amp-sim-$sha"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
dir="$tmp/$name"
mkdir -p "$dir/source"
git -C "$root" archive --format=tar "$rev" | tar -x -C "$dir/source"
git -C "$root" log -1 --date=short --format='%h of %ad: %s' "$rev" >"$dir/source/COMMIT"

cat >"$dir/Install Oxidize Amps.command" <<'EOF'
#!/bin/bash
# Builds and installs Oxidize Amps from the source next to this file. No GitHub account needed.
here="$(cd "$(dirname "$0")" && pwd)"
bash "$here/source/packaging/macos/install.sh" --source "$here/source" "$@"
status=$?
echo
read -n 1 -s -r -p "Press any key to close this window."
exit $status
EOF
chmod +x "$dir/Install Oxidize Amps.command"

cat >"$dir/README.txt" <<EOF
Oxidize Amps, commit $(cat "$dir/source/COMMIT")

Double-click "Install Oxidize Amps.command": it builds and installs the VST3 plugin and the app.
The first time it installs Rust and takes a few minutes; later packages
rebuild only what changed.

If the Mac refuses to open it ("unidentified developer"), open the Terminal and type
bash followed by a space, drag in the file "Install Oxidize Amps.command" and press Return.
EOF

mkdir -p "$out"
(cd "$tmp" && zip -qrX "$name.zip" "$name")
mv "$tmp/$name.zip" "$out/"
echo "$(cd "$out" && pwd)/$name.zip"
