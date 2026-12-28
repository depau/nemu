#!/usr/bin/env bash
# The native side of the web version, and its JavaScript, into the folder $1. See README.md.
set -euo pipefail
cd "$(dirname "$0")"
to=$(realpath -m "$1") root=$(realpath ../../..) target=wasm32-wasip1-threads
# The table grows with translated code. The memory is reserved, not used: a phone needs about 300 MB.
export CARGO_TARGET_WASM32_WASIP1_THREADS_RUSTFLAGS="-C link-arg=--export-table -C link-arg=--growable-table -C link-arg=--initial-memory=67108864 -C link-arg=--max-memory=2147483648"
cargo build --manifest-path "$root/Cargo.toml" --release --locked -p nemu-jni --target $target
mkdir -p "$to"
cp "${CARGO_TARGET_DIR:-$root/target}/$target/release/nemu_jni.wasm" "$to/nemu.wasm"
cp ./*.js ../../nemu-jit/js/nemu_jit.js "$to"
