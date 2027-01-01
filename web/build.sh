#!/bin/sh
# Build the app for the browser into web/dist, ready to serve. The server must send the headers in
# vercel.json: without them the browser refuses shared memory. Needs Rust's `rust-src` component,
# the wasm32-unknown-unknown target and the wasm-bindgen CLI of Cargo.lock's version.
set -eu
cd "$(dirname "$0")/.."

# The audio thread shares the window's memory, which needs the standard library built with atomics:
# still a nightly feature, so RUSTC_BOOTSTRAP turns it on in the stable compiler.
export RUSTC_BOOTSTRAP=1
export RUSTFLAGS="-Ctarget-feature=+atomics,+bulk-memory,+mutable-globals,+simd128 \
-Clink-arg=--shared-memory -Clink-arg=--import-memory -Clink-arg=--max-memory=1073741824 \
-Clink-arg=--export=__wasm_init_tls -Clink-arg=--export=__tls_size \
-Clink-arg=--export=__tls_align -Clink-arg=--export=__tls_base"
cargo build --release -p amp-app --target wasm32-unknown-unknown -Zbuild-std=std,panic_abort

rm -rf web/dist
wasm-bindgen --target web --no-typescript --out-dir web/dist --out-name amp \
  target/wasm32-unknown-unknown/release/amp-sim-app.wasm
cp web/*.html web/start.js web/login.js web/worklet.js web/polyfill.js web/latency.js web/click.js \
  site/icon.svg web/dist/
ls -l web/dist
