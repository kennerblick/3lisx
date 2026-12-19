#!/bin/bash
# Prints the section of CHANGELOG.md for a version and how to find out what is inside. Fails if
# there is no section, so that no release goes out without its notes.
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
cat << 'END'

### What is inside

The executable carries the list of its crates (`cargo auditable`), which scanners such as Grype,
Trivy and Syft read. Libraries written in C are part of some crates: AWS-LC of `aws-lc-sys` and
SQLite of `libsqlite3-sys`. If one of them has a vulnerability, look for the version of that crate
in the executable or in the attached `.cdx.json` files.
END
