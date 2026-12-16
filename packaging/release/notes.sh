#!/bin/bash
# Prints the section of CHANGELOG.md for a version. Fails if there is none, so that no
# release goes out without its notes.
# Usage: packaging/release/notes.sh <version or Unreleased>
set -euo pipefail
cd "$(dirname "$0")/../.."

notes=$(awk -v title="## $1" '
    $0 == title || index($0, title " ") == 1 { found = 1; next }
    found && /^## / { exit }
    found
' CHANGELOG.md)
if [ -z "$(tr -d '[:space:]' <<< "$notes")" ]; then
    echo "CHANGELOG.md has no section \"## $1\"" >&2
    exit 1
fi
echo "$notes"
