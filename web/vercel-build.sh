#!/bin/sh
# Vercel's build machine has no Rust: install what build.sh needs, then run it.
set -eu
export CARGO_HOME=/tmp/cargo RUSTUP_HOME=/tmp/rustup
export PATH="$CARGO_HOME/bin:$PATH"
curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal -c rust-src -t wasm32-unknown-unknown
version=$(sed -n '/^name = "wasm-bindgen"$/{n;s/version = "\(.*\)"/\1/p;}' ../Cargo.lock)
name="wasm-bindgen-$version-x86_64-unknown-linux-musl"
curl -sSfL "https://github.com/wasm-bindgen/wasm-bindgen/releases/download/$version/$name.tar.gz" |
  tar xz -C "$CARGO_HOME/bin" --strip-components 1 "$name/wasm-bindgen"
./build.sh
