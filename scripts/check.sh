#!/usr/bin/env bash
# The C-41 gate: the Rust boundary, the Swift modules, and the docs.
# The simulator job is CI-only and lives in .github/workflows/ci.yml.
set -euo pipefail
cd "$(dirname "$0")/.."

fast=false
if [[ ${1:-} == --fast ]]; then
    fast=true
fi

cargo fmt --check
cargo clippy --locked -p c41-engine -p C41-ffi -p C41-parity --all-targets -- -D warnings
cargo test --locked -p c41-engine -p C41-ffi -p C41-parity

python3 -m unittest discover -s reference/harness/tests -t reference/harness

if command -v swift-format >/dev/null 2>&1; then
    swift-format lint --strict --recursive Sources Tests UITests
elif command -v xcrun >/dev/null 2>&1 && xcrun --find swift-format >/dev/null 2>&1; then
    xcrun swift-format lint --strict --recursive Sources Tests UITests
elif command -v swift >/dev/null 2>&1 && swift format --help >/dev/null 2>&1; then
    swift format lint --strict --recursive Sources Tests UITests
else
    echo 'check: swift-format is not installed' >&2
    exit 1
fi

swift test

if ! $fast; then
    CARGO_TARGET_DIR="$PWD/target/engine" \
        cargo test --locked --manifest-path engine/Cargo.toml -p lightcraft-film
    CARGO_TARGET_DIR="$PWD/target/engine" \
        cargo build --locked --manifest-path engine/Cargo.toml -p lightcraft-cli
    ./scripts/parity.sh cli --cli "$PWD/target/engine/debug/lightcraft-cli"
    ./scripts/parity.sh cli --cli "$PWD/target/engine/debug/lightcraft-cli" \
        --actual "$PWD/target/parity/reference-a.png"
    ./scripts/parity.sh export --cli "$PWD/target/engine/debug/lightcraft-cli"
    ./scripts/parity.sh
    ./scripts/parity.sh dust
    ./scripts/docs.sh
fi

echo 'check: ok'
