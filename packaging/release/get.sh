#!/bin/sh
# Installs 3lisx @VERSION@ on Debian 13, Ubuntu 26.04 or newer (ADR-0035). Checks the package,
# installs it and starts no service. With a terminal, it then opens the migration assistant,
# which asks before every change.
#   curl -fsSL https://github.com/kennerblick/3lisx/releases/download/v@VERSION@/get.sh | sudo sh
set -eu

version=@VERSION@
repo=kennerblick/3lisx
from=${ELISX_FROM:-https://github.com/$repo/releases/download/v$version}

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
case $(uname -m) in
    x86_64) arch=amd64 ;;
    aarch64) arch=arm64 ;;
    *) fail "there is no package for $(uname -m)" ;;
esac
package=3lisx_${version}_$arch.deb

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
step curl -fsSL --retry 3 -O "$from/$package" -O "$from/SHA256SUMS"
grep " $package\$" SHA256SUMS > checksum || fail "$package is missing in SHA256SUMS"
step sha256sum --check checksum
if command -v gh > /dev/null && gh auth status > /dev/null 2>&1; then
    step gh attestation verify "$package" --repo "$repo"
else
    echo "The attestation is not checked, because gh is missing or not logged in."
fi
step apt-get install --yes --quiet "./$package"
echo "3lisx $version is installed. No service was started."

if [ -t 1 ] && (: < /dev/tty) 2> /dev/null; then
    step 3lisx-migrate < /dev/tty
else
    echo "Next: sudo 3lisx-migrate"
fi
