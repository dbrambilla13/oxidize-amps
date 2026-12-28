#!/usr/bin/env bash
# Assemble the macOS release zip from the built, signed bundles. Runs on macOS (ditto).
#
#   bash packaging/macos/package-release.sh "Oxidize Amps.vst3" "Oxidize Amps.app" Oxidize-Amps-macOS.zip
#
# The zip holds one folder, "Oxidize Amps": the two bundles, install.sh and "Install Oxidize Amps.command"
# (which runs `install.sh --bundles` on that folder: it installs both),
# README.txt, LICENSE.txt, THIRD-PARTY-NOTICES.txt and VERSION.
set -euo pipefail
vst3="${1:?usage: package-release.sh VST3 APP OUT.zip}"
app="${2:?usage: package-release.sh VST3 APP OUT.zip}"
out="${3:?usage: package-release.sh VST3 APP OUT.zip}"
root="$(cd "$(dirname "$0")/../.." && pwd)"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
dir="$tmp/Oxidize Amps"
mkdir -p "$dir"
ditto "$vst3" "$dir/Oxidize Amps.vst3"
ditto "$app" "$dir/Oxidize Amps.app"
cp "$root/packaging/macos/install.sh" "$dir/install.sh"
cp "$root/packaging/macos/README.txt" "$dir/"
cp "$root/LICENSE" "$dir/LICENSE.txt"
cp "$root/THIRD-PARTY-NOTICES" "$dir/THIRD-PARTY-NOTICES.txt"
bash "$root/packaging/version.sh" >"$dir/VERSION"

cat >"$dir/Install Oxidize Amps.command" <<'CMD'
#!/bin/bash
# Installs the plugin and the app next to this file.
here="$(cd "$(dirname "$0")" && pwd)"
bash "$here/install.sh" --bundles "$here" "$@"
status=$?
echo
read -n 1 -s -r -p "Press any key to close this window."
exit $status
CMD
chmod +x "$dir/Install Oxidize Amps.command" "$dir/install.sh"

rm -f "$out"
ditto -c -k --keepParent "$dir" "$out"
echo "$out"
