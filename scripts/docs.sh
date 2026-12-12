#!/usr/bin/env bash
# The docs gate: line and word budgets, then Vale at error level.
set -euo pipefail
cd "$(dirname "$0")/.."

python3 scripts/docs_budget.py

if ! command -v vale >/dev/null 2>&1; then
    echo 'docs: vale is not installed' >&2
    exit 1
fi
vale --minAlertLevel=error README.md docs/*.md
