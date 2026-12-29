#!/usr/bin/env bash
# Write THIRD-PARTY-NOTICES (repository root): the licences of the crates in the shipped VST3
# and app, for macOS and Windows. Needs cargo-about (`cargo install --locked cargo-about --features cli`).
#   bash packaging/notices/generate.sh            # regenerate
#   bash packaging/notices/generate.sh --check    # fail if the committed file is out of date
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
out="$root/THIRD-PARTY-NOTICES"
tmp="$(mktemp)"
trap 'rm -f "$tmp"' EXIT
# Offline: licence texts come only from the crates' own files, so every machine writes the
# same notices. `cargo fetch` first brings the crates of every target.
cargo fetch --locked --manifest-path "$root/Cargo.toml" >/dev/null
cargo about generate --frozen -m "$root/Cargo.toml" -c "$root/about.toml" \
  --features amp-plugin/vst3 -o "$tmp" "$root/packaging/notices/notices.hbs"
# The VST3 interfaces the `vst3` crate is generated from: Steinberg's SDK, MIT since 3.8.
cat "$root/packaging/notices/steinberg-vst3.txt" >>"$tmp"
# The logo's font (amp-ui-egui/assets/lettering.ttf).
cat "$root/packaging/notices/archivo.txt" >>"$tmp"
if [ "${1:-}" = "--check" ]; then
  diff -q "$tmp" "$out" >/dev/null || {
    echo "THIRD-PARTY-NOTICES is out of date: run bash packaging/notices/generate.sh" >&2
    exit 1
  }
else
  cp "$tmp" "$out"
fi
