#!/usr/bin/env bash
# The c41 gate. The Swift, simulator, and docs gates join when those targets
# exist; this covers the engine boundary and the parity harness.
set -euo pipefail
cd "$(dirname "$0")/.."

fast=false
if [[ ${1:-} == --fast ]]; then
    fast=true
fi

cargo fmt --check
cargo clippy --locked -p c41-ffi -p c41-parity --all-targets -- -D warnings
cargo test --locked -p c41-ffi -p c41-parity

if ! $fast; then
    CARGO_TARGET_DIR="$PWD/target/engine" \
        cargo test --locked --manifest-path engine/Cargo.toml -p lightcraft-film
    ./scripts/parity.sh
fi

echo 'check: ok'
