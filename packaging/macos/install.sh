#!/usr/bin/env bash
# Install (or update) Oxidize Amps on a Mac: the VST3 plugin, the standalone app and four free
# cabinet IRs. By default it builds them here from the source of `main` (macOS minutes on
# GitHub Actions count ten times on a private repository, so we do not spend them); `--ci`
# takes the latest green build of the "macOS VST3" workflow instead; `--source DIR` builds a
# copy of the source that is already on this Mac, with no GitHub at all. `--release` installs
# the latest published version (GitHub Releases) and `--bundles DIR` the built plugin and app
# in DIR: neither compiles anything nor needs `gh`.
#
# Building from GitHub and `--ci` go through the GitHub CLI (`gh`), signed in. Usage:
#
#   bash install.sh                    # build main here: plugin, app and IRs
#   bash install.sh --branch NAME      # build a branch (a pull request) to try it first
#   bash install.sh --ci               # download main's build from GitHub Actions
#   bash install.sh --source DIR       # build the source in DIR (a package from pack.sh)
#   bash install.sh --release          # download and install the latest released version
#   bash install.sh --bundles DIR      # install Oxidize Amps.vst3 and Oxidize Amps.app found in DIR
#   bash install.sh --no-app           # also --no-vst3, --no-irs
#
# The release zip (Oxidize-Amps-macOS.zip) holds this script and an "Install Oxidize Amps.command" that
# runs it with `--bundles` on the folder it is in.
#
# A package made by `packaging/macos/pack.sh` holds the source and an "Install Oxidize Amps.command"
# that runs this script with `--source`: no GitHub account is needed. Its builds share one
# target directory in ~/Library/Caches/amp-sim/target, so a newer package rebuilds only what
# changed.
#
# Or straight from GitHub, without downloading this file first (once gh is signed in):
#
#   bash <(gh api -H 'Accept: application/vnd.github.raw' repos/dbrambilla13/oxidize-amps/contents/packaging/macos/install.sh)
#
# The first build installs Rust (rustup) and takes a few minutes; later ones only rebuild what
# changed. The source is kept in ~/Library/Caches/amp-sim/src. With --ci: build artifacts are
# kept 30 days; if the last run is older, run the "macOS VST3" workflow on GitHub first.
set -euo pipefail

REPO="dbrambilla13/oxidize-amps"
WORKFLOW="macos.yml"
VST3_DIR="$HOME/Library/Audio/Plug-Ins/VST3"
IR_DIR="$HOME/Music/Oxidize Amps/IR"
# The project's old name: its bundles are removed and its IR folder moved on install.
OLD="Amp Sim"

SRC="$HOME/Library/Caches/amp-sim/src"

want_vst3=1 want_app=1 want_irs=1 from_ci=0 branch=main source_dir="" bundles_dir="" from_release=0
while [ $# -gt 0 ]; do
  case "$1" in
    --no-vst3) want_vst3=0 ;;
    --no-app) want_app=0 ;;
    --no-irs) want_irs=0 ;;
    --ci) from_ci=1 ;;
    --source)
      [ $# -ge 2 ] || { echo "--source needs the source folder" >&2; exit 2; }
      source_dir="$2"
      shift
      ;;
    --bundles)
      [ $# -ge 2 ] || { echo "--bundles needs the folder with plugin and app" >&2; exit 2; }
      bundles_dir="$2"
      shift
      ;;
    --release) from_release=1 ;;
    --branch)
      [ $# -ge 2 ] || { echo "--branch needs the branch name" >&2; exit 2; }
      branch="$2"
      shift
      ;;
    -h | --help) echo "Options: --branch NAME, --ci, --source DIR, --release, --bundles DIR, --no-vst3, --no-app, --no-irs"; exit 0 ;;
    *) echo "Unknown option: $1 (see --help)" >&2; exit 2 ;;
  esac
  shift
done
[ "$from_ci" = 0 ] || [ "$branch" = main ] || { echo "--ci takes only builds of main" >&2; exit 2; }
if [ -n "$source_dir" ]; then
  [ "$from_ci" = 0 ] && [ "$branch" = main ] || { echo "--source does not go with --ci or --branch" >&2; exit 2; }
  [ -f "$source_dir/Cargo.toml" ] || { echo "$source_dir does not hold the Oxidize Amps source" >&2; exit 2; }
  source_dir="$(cd "$source_dir" && pwd)"
fi
if [ -n "$bundles_dir" ] || [ "$from_release" = 1 ]; then
  [ "$from_ci" = 0 ] && [ "$branch" = main ] && [ -z "$source_dir" ] \
    || { echo "--release and --bundles do not go with --ci, --branch or --source" >&2; exit 2; }
  [ -z "$bundles_dir" ] || [ "$from_release" = 0 ] || { echo "--release or --bundles, not both" >&2; exit 2; }
fi
if [ -n "$bundles_dir" ]; then
  [ -d "$bundles_dir" ] || { echo "Folder not found: $bundles_dir" >&2; exit 2; }
  bundles_dir="$(cd "$bundles_dir" && pwd)"
fi

say() { printf '\n\033[1m%s\033[0m\n' "$*"; }
fail() { printf '\n\033[31m%s\033[0m\n' "$*" >&2; exit 1; }

[ "$(uname -s)" = Darwin ] || fail "This script is for macOS."

# --- GitHub CLI (not with --source, --release or --bundles, nor for the IRs alone) ---------
needs_gh() {
  [ -z "$source_dir" ] && [ -z "$bundles_dir" ] && [ "$from_release" = 0 ] \
    && { [ "$want_vst3" = 1 ] || [ "$want_app" = 1 ]; }
}
if needs_gh && ! command -v gh >/dev/null; then
  if command -v brew >/dev/null; then
    say "Installing the GitHub CLI (gh) with Homebrew…"
    brew install gh
  else
    fail "The GitHub CLI (gh) is needed. Download the macOS installer from https://cli.github.com, install it and run this script again."
  fi
fi
if needs_gh && ! gh auth status >/dev/null 2>&1; then
  say "Sign in to GitHub (the browser opens):"
  gh auth login --hostname github.com --git-protocol https --web
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# Let macOS run a bundle: drop the quarantine flag and, if the build's ad-hoc signature does
# not verify here, sign it again on this Mac (Apple Silicon refuses unsigned code).
authorize() {
  xattr -dr com.apple.quarantine "$1" 2>/dev/null || true
  if ! codesign --verify --deep "$1" 2>/dev/null; then
    codesign --force --deep --sign - "$1" || fail "Cannot sign $1."
  fi
}

# Each source puts the bundles in $work/vst3/Oxidize Amps.vst3 and $work/app/Oxidize Amps.app.
if [ "$from_release" = 1 ] && { [ "$want_vst3" = 1 ] || [ "$want_app" = 1 ]; }; then
  # --- Download the latest release: public, no gh --------------------------------------------
  say "Downloading the latest published version…"
  # shortcut: falls back to the zip of the old name while the latest release predates the
  # rename; drop the fallback once a release named Oxidize Amps is the latest.
  curl -fsSL -o "$work/release.zip" "https://github.com/$REPO/releases/latest/download/Oxidize-Amps-macOS.zip" \
    || curl -fsSL -o "$work/release.zip" "https://github.com/$REPO/releases/latest/download/Amp-Sim-macOS.zip" \
    || fail "Download failed: https://github.com/$REPO/releases/latest"
  ditto -x -k "$work/release.zip" "$work/release"
  bundles_dir="$work/release/Oxidize Amps"
  [ -d "$bundles_dir" ] || bundles_dir="$work/release/$OLD"
  # Releases up to 0.3.0-beta.4 name the file VERSIONE.
  for v in VERSION VERSIONE; do [ ! -f "$bundles_dir/$v" ] || echo "Version $(cat "$bundles_dir/$v")"; done
fi

if [ "$want_vst3" = 1 ] || [ "$want_app" = 1 ]; then
  if [ -n "$bundles_dir" ]; then
    # --- Built bundles already here (a release) ----------------------------------------------
    # A release from before the rename holds the bundles under the old name.
    bundle() { if [ -d "$bundles_dir/Oxidize Amps.$1" ]; then echo "$bundles_dir/Oxidize Amps.$1"; else echo "$bundles_dir/$OLD.$1"; fi; }
    if [ "$want_vst3" = 1 ]; then
      [ -d "$(bundle vst3)" ] || fail "No Oxidize Amps.vst3 in $bundles_dir"
      mkdir -p "$work/vst3"
      ditto "$(bundle vst3)" "$work/vst3/Oxidize Amps.vst3"
    fi
    if [ "$want_app" = 1 ]; then
      [ -d "$(bundle app)" ] || fail "No Oxidize Amps.app in $bundles_dir"
      mkdir -p "$work/app"
      ditto "$(bundle app)" "$work/app/Oxidize Amps.app"
    fi
  elif [ "$from_ci" = 1 ]; then
    # --- Download from GitHub Actions --------------------------------------------------------
    say "Looking for the latest green build of main…"
    run_id="$(gh run list -R "$REPO" --workflow "$WORKFLOW" --branch main --status success \
      --limit 1 --json databaseId --jq '.[0].databaseId')"
    [ -n "$run_id" ] && [ "$run_id" != null ] || fail "No green build of main found."
    echo "Build $run_id: https://github.com/$REPO/actions/runs/$run_id"
    # Download one artifact of the run and unpack the zip inside it into $work/<dir>.
    fetch() {
      gh run download "$run_id" -R "$REPO" -n "$1" -D "$work/$1.dl" \
        || fail "Cannot download $1: it may have expired (30 days). Run the \"macOS VST3\" workflow on GitHub again and retry."
      mkdir -p "$work/$2"
      ditto -x -k "$work/$1.dl/$1.zip" "$work/$2"
    }
    [ "$want_vst3" = 0 ] || fetch Oxidize-Amps-VST3-macOS vst3
    [ "$want_app" = 0 ] || fetch Oxidize-Amps-App-macOS app
  else
    # --- Build on this Mac -------------------------------------------------------------------
    if ! xcode-select -p >/dev/null 2>&1; then
      xcode-select --install || true
      fail "Xcode's command line tools are needed: install them from the window that opened, then run this script again."
    fi
    if ! command -v cargo >/dev/null && [ -x "$HOME/.cargo/bin/cargo" ]; then
      export PATH="$HOME/.cargo/bin:$PATH"
    fi
    if ! command -v cargo >/dev/null; then
      say "Installing Rust (rustup, once only)…"
      curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal
      export PATH="$HOME/.cargo/bin:$PATH"
    fi
    if [ -n "$source_dir" ]; then
      src="$source_dir"
      export CARGO_TARGET_DIR="$HOME/Library/Caches/amp-sim/target"
      target="$CARGO_TARGET_DIR"
      say "Building the source in $src"
      [ ! -f "$src/COMMIT" ] || echo "Commit $(cat "$src/COMMIT")"
      # The shared target compares file times: an archive older than the last build looks unchanged.
      find "$src" \( -name target -o -name .git \) -prune -o -type f -exec touch {} +
    else
      src="$SRC"
      target="$SRC/target"
      # git signs in through gh, without touching the global git configuration.
      git_gh() { git -c credential.helper= -c 'credential.helper=!gh auth git-credential' "$@"; }
      if [ ! -d "$SRC/.git" ]; then
        say "Downloading the source…"
        mkdir -p "$(dirname "$SRC")"
        git_gh clone -q "https://github.com/$REPO.git" "$SRC"
      fi
      say "Updating the source to branch $branch…"
      git_gh -C "$SRC" fetch -q origin "$branch" || fail "Branch $branch not found on GitHub."
      git -C "$SRC" checkout -q --force --detach FETCH_HEAD
      git -C "$SRC" log -1 --format='Commit %h: %s'
    fi
    if [ "$want_vst3" = 1 ]; then
      say "Building the VST3 plugin (a few minutes the first time)…"
      (cd "$src" && cargo xtask bundle amp-plugin --release --features vst3)
      mkdir -p "$work/vst3"
      ditto "$target/bundled/Oxidize Amps.vst3" "$work/vst3/Oxidize Amps.vst3"
      codesign --force --deep --sign - "$work/vst3/Oxidize Amps.vst3"
    fi
    if [ "$want_app" = 1 ]; then
      say "Building the app…"
      (cd "$src" && cargo build --release -p amp-app)
      mkdir -p "$work/app/Oxidize Amps.app/Contents/MacOS"
      cp "$src/packaging/macos/Info.plist" "$work/app/Oxidize Amps.app/Contents/Info.plist"
      cp "$target/release/amp-sim-app" "$work/app/Oxidize Amps.app/Contents/MacOS/amp-sim-app"
      bash "$src/packaging/macos/icon.sh" "$src" "$work/app/Oxidize Amps.app"
      codesign --force --deep --sign - "$work/app/Oxidize Amps.app"
    fi
  fi
fi

if [ "$want_vst3" = 1 ]; then
  say "Installing the VST3 plugin…"
  mkdir -p "$VST3_DIR"
  # Same plugin id as the old name's bundle: two copies would clash in the host.
  rm -rf "$VST3_DIR/Oxidize Amps.vst3" "$VST3_DIR/$OLD.vst3"
  ditto "$work/vst3/Oxidize Amps.vst3" "$VST3_DIR/Oxidize Amps.vst3"
  authorize "$VST3_DIR/Oxidize Amps.vst3"
  echo "→ $VST3_DIR/Oxidize Amps.vst3 (in Reaper: Settings › Plug-ins › VST › Re-scan)"
fi

if [ "$want_app" = 1 ]; then
  say "Installing the app…"
  apps="/Applications"
  [ -w "$apps" ] || { apps="$HOME/Applications"; mkdir -p "$apps"; }
  pkill -x amp-sim-app 2>/dev/null || true
  rm -rf "$apps/Oxidize Amps.app" "$apps/$OLD.app"
  ditto "$work/app/Oxidize Amps.app" "$apps/Oxidize Amps.app"
  authorize "$apps/Oxidize Amps.app"
  echo "→ $apps/Oxidize Amps.app"
fi

# --- Cabinet IRs --------------------------------------------------------------------------
# Free downloads that may not be redistributed, so they are fetched from a public copy and
# checked against known hashes, never bundled. Saved under names that say style and cabinet.
# The IRs of the old name's folder move to the new one, once.
if [ -d "$HOME/Music/$OLD" ] && [ ! -e "$HOME/Music/Oxidize Amps" ]; then
  mv "$HOME/Music/$OLD" "$HOME/Music/Oxidize Amps"
  echo "→ IRs moved to $HOME/Music/Oxidize Amps"
fi
if [ "$want_irs" = 1 ]; then
  say "Downloading the cabinet IRs into ${IR_DIR}…"
  mkdir -p "$IR_DIR"
  base="https://media.githubusercontent.com/media/fnpngn/IR/master"
  while IFS='|' read -r file path sum; do
    if [ -f "$IR_DIR/$file" ]; then
      echo "already there: $file"
      continue
    fi
    curl -fsSL -o "$work/ir.wav" "$base/$path" || fail "Download failed: $file"
    echo "$sum  $work/ir.wav" | shasum -a 256 -c --quiet - || fail "File differs from the expected one: $file"
    mv "$work/ir.wav" "$IR_DIR/$file"
    echo "→ $file"
  done <<'EOF'
Chime - Vox AC30.wav|DYNAX/2%20Speaker/DY%20VX%20AC30C%20C.wav|8ffc13138c09beda7531d9cd147d00293baf8d1eeede699eecdf1ebb177f9acf
Clean - Fender Twin Reverb.wav|DYNAX/2%20Speaker/DY%20Fend%20Twin%20Rev%20A.wav|934456486bbb613e9a448c2d99d325e79cb466f25f21954d04b2ee63165af43d
Crunch - Marshall 1960AHW.wav|DYNAX/4%20Speaker/DY%20Mars%20412%201960AHW%20A.wav|b123210664df66b815429cbbf8d0c3846c1d08f8014b3634a699e84444aef820
Lead - 4x12 V30.wav|0Miscellaneous/SMG_UK_V30%2057_dc.wav|0c4a7f4444c387db36a2c6f8461692abb4caf2bd15aca54ad67c65d8bada13a0
EOF
fi

say "Done."
if [ "$want_app" = 1 ]; then
  echo "Open Oxidize Amps from Applications. The first time, allow microphone access."
fi
