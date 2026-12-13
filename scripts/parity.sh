#!/usr/bin/env bash
# The parity harness: compare C-41's engine boundary with the vendored reference.
set -euo pipefail
cd "$(dirname "$0")/.."
exec cargo run --quiet --locked -p C41-parity -- "$@"
