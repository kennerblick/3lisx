#!/bin/bash
# Writes the bills of materials (ADR-0033): what the image contains, what the GUI in it contains,
# and all that takes part in building them, such as compilers of JavaScript and build scripts.
# Usage: packaging/release/sbom.sh <syft> <image> <output directory>
set -euo pipefail
syft=$(realpath "$1")
image=$2
output=$(realpath "$3")
cd "$(dirname "$0")/../.."

"$syft" "docker:$image" --output "cyclonedx-json=$output/3lisx-image.cdx.json"
(cd web && npm ci >&2 && npm sbom --omit dev --sbom-format cyclonedx) \
    > "$output/3lisx-gui.cdx.json"
locked=$(mktemp -d)
trap 'rm -r "$locked"' EXIT
cp Cargo.lock web/package-lock.json "$locked/"
SYFT_JAVASCRIPT_INCLUDE_DEV_DEPENDENCIES=true \
    "$syft" "dir:$locked" --source-name 3lisx-build \
    --output "cyclonedx-json=$output/3lisx-build.cdx.json"
