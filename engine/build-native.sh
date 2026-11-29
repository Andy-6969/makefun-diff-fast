#!/bin/sh
# Builds diff.node (Linux x86-64) from src/; pass --features prof for per-phase timings on stderr.
set -e
cd "$(dirname "$0")"
cargo build --release --target x86_64-unknown-linux-gnu "$@"
cp target/x86_64-unknown-linux-gnu/release/libdiffengine.so ../diff.node
