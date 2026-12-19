#!/bin/bash
# Checks that the bills of materials list what the executable and the image contain.
# Usage: packaging/test/sbom.sh <directory with the files>
directory=$(realpath "$1")
cd "$(dirname "$0")"
. ./common.sh

# The version of a component, empty if it is missing.
version() {
    jq --raw-output --arg name "$2" \
        '[.components[] | select(.name == $name) | .version][0] // ""' "$directory/$1"
}

contains() {
    if [ -z "$(version "$1" "$2")" ]; then
        expect "$2 in $1" "listed" "missing"
    fi
    echo "ok: $2 in $1"
}

expect "format of the image" CycloneDX "$(jq --raw-output .bomFormat "$directory/3lisx-image.cdx.json")"
for crate in hyper rustls aws-lc-rs http-cache-semantics aws-lc-sys libsqlite3-sys; do
    contains 3lisx-image.cdx.json "$crate"
done
contains 3lisx-image.cdx.json libc6
# The release notes name the crates that contain libraries written in C.
notes=$(../release/notes.sh "$(sed -n 's/^## \([^ ]*\).*/\1/p' ../../CHANGELOG.md | head -n 1)" | tail -n 6)
for crate in aws-lc-sys libsqlite3-sys; do
    expect "$crate in the release notes" 1 "$(grep --count --fixed-strings "$crate" <<< "$notes")"
done
for part in cmake cc vite typescript; do
    contains 3lisx-build.cdx.json "$part"
done
expect "version of the GUI" "$(jq --raw-output .dependencies.react ../../web/package.json)" \
    "$(version 3lisx-gui.cdx.json react)"
