#!/usr/bin/env bash
# Fails if any Rust source file is longer than MAX_LINES.
# Small files are easier for people and agents to read and change.
set -euo pipefail

MAX_LINES="${MAX_LINES:-400}"
status=0

while IFS= read -r file; do
    lines=$(wc -l < "$file")
    if (( lines > MAX_LINES )); then
        echo "$file has $lines lines (limit $MAX_LINES). Split it into smaller modules."
        status=1
    fi
done < <(git ls-files '*.rs')

exit "$status"
