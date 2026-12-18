#!/bin/bash
# Installs the package with get.sh from a folder instead of a release, and checks that a
# changed package is refused. Only for machines that are thrown away.
# Usage: sudo packaging/test/get.sh <folder with the package> <version>
folder=$(realpath "$1")
version=$2
cd "$(dirname "$0")"
. ./common.sh

if [ "${CI:-}" != true ]; then
    echo "This changes the system and therefore only runs in CI."
    exit 1
fi

release=$(mktemp -d)
cp "$folder"/3lisx_*.deb "$release/"
(cd "$release" && sha256sum 3lisx_*.deb > SHA256SUMS)
sed "s/@VERSION@/$version/g" ../release/get.sh > "$release/get.sh"
export ELISX_FROM="file://$release"

output=$(sh "$release/get.sh" < /dev/null)
echo "$output"
expect "steps shown" 1 "$(grep -c '^+ sha256sum --check checksum' <<< "$output")"
expect "installed" "3lisx $version" "$(3lisx --version)"
expect "nothing started" inactive "$(systemctl is-active 3lisx || true)"
expect "assistant named" 1 "$(grep -c 'Next: sudo 3lisx-migrate' <<< "$output")"

apt-get remove --yes --quiet 3lisx > /dev/null
echo changed >> "$(echo "$release"/3lisx_*.deb)"
expect "changed package refused" refused "$(sh "$release/get.sh" > /dev/null 2>&1 || echo refused)"
expect "nothing installed" missing "$(test -e /usr/bin/3lisx || echo missing)"
rm -r "$release"
