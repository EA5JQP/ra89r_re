#!/bin/sh
# Build the page: afterwards this directory can be served by any web server.
set -e
cd "$(dirname "$0")/.."
cargo build --release --target wasm32-unknown-unknown --lib
cp target/wasm32-unknown-unknown/release/ra89remu.wasm web/
