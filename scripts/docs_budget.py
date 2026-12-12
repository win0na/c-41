#!/usr/bin/env python3
"""Check the line and word budgets in docs/writing.md."""

from pathlib import Path
import sys

BUDGETS = {
    "README.md": (60, 350),
    "docs/architecture.md": (190, 1350),
    "docs/writing.md": (145, 1000),
}

failed = False
for name, (max_lines, max_words) in BUDGETS.items():
    path = Path(name)
    if not path.exists():
        print(f"docs: {name} is missing", file=sys.stderr)
        failed = True
        continue
    lines = len(path.read_text().splitlines())
    words = len(path.read_text().split())
    if lines > max_lines or words > max_words:
        print(
            f"docs: {name} is {lines} lines and {words} words;"
            f" the budget is {max_lines} and {max_words}",
            file=sys.stderr,
        )
        failed = True

sys.exit(1 if failed else 0)
