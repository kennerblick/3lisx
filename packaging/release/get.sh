#!/bin/sh
# Installs 3lisx @VERSION@ on Debian 13, Ubuntu 26.04 or newer (ADR-0035). Checks the package
# and who built it (ADR-0049), installs it and starts no service. With a terminal, it then opens the migration assistant,
# which asks before every change.
#   curl -fsSL https://github.com/kennerblick/3lisx/releases/download/v@VERSION@/get.sh | sudo sh
set -eu

version=@VERSION@
repo=kennerblick/3lisx
from=https://github.com/$repo/releases/download/v$version

step() {
    echo "+ $*"
    "$@"
}

fail() {
    echo "error: $*" >&2
    exit 1
}

[ "$(id -u)" = 0 ] || fail "run it as root, for example with sudo"
command -v apt-get > /dev/null || fail "only for Debian and Ubuntu, see docs/INSTALLATION.md"
command -v gh > /dev/null || fail "gh is missing, which checks who built the package: apt install gh"
case $(uname -m) in
    x86_64) arch=amd64 ;;
    aarch64) arch=arm64 ;;
    *) fail "there is no package for $(uname -m)" ;;
esac
package=3lisx_${version}_$arch.deb

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
step curl -fsSL --retry 3 -O "$from/$package" -O "$from/SHA256SUMS" \
    -O "$from/attestation.jsonl"
grep " $package\$" SHA256SUMS > checksum || fail "$package is missing in SHA256SUMS"
step sha256sum --check checksum
# Built by the release workflow of this repository, from the tag of this version. Needs no login.
step gh attestation verify "$package" --bundle attestation.jsonl --repo "$repo" \
    --signer-workflow "$repo/.github/workflows/release.yml" --source-ref "refs/tags/v$version"
step apt-get install --yes --quiet "./$package"
echo "3lisx $version is installed. No service was started."

if [ -t 1 ] && (: < /dev/tty) 2> /dev/null; then
    step 3lisx-migrate < /dev/tty
else
    echo "Next: sudo 3lisx-migrate"
fi
