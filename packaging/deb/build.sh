#!/bin/bash
# Builds a Debian package from 3lisx and 3lisx-migrate, which lies next to it. It installs what packaging/install.sh installs,
# but below /usr, and starts nothing (ADR-0034).
# Usage: packaging/deb/build.sh <3lisx> <version> <amd64 or arm64> <output directory>
set -euo pipefail
program=$(realpath "$1")
version=$2
architecture=$3
output=$(realpath "$4")
here=$(realpath "$(dirname "$0")")
packaging=$(dirname "$here")

root=$(mktemp -d)
trap 'rm -r "$root"' EXIT
chmod 755 "$root"
install -D --mode 755 "$program" "$root/usr/bin/3lisx"
install -D --mode 755 "$(dirname "$program")/3lisx-migrate" "$root/usr/bin/3lisx-migrate"
for unit in 3lisx.service 3lisx-admin.service; do
    mkdir -p "$root/usr/lib/systemd/system"
    sed 's|/usr/local/bin/3lisx|/usr/bin/3lisx|' "$packaging/$unit" \
        > "$root/usr/lib/systemd/system/$unit"
done
install -D --mode 644 "$packaging/3lisx.sysusers" "$root/usr/lib/sysusers.d/3lisx.conf"
install -D --mode 644 "$packaging/3lisx.tmpfiles" "$root/usr/lib/tmpfiles.d/3lisx.conf"
install -D --mode 644 "$packaging/3lisx.logrotate" "$root/etc/logrotate.d/3lisx"
install -D --mode 644 "$packaging/../LICENSE" "$root/usr/share/doc/3lisx/copyright"

mkdir "$root/DEBIAN"
echo /etc/logrotate.d/3lisx > "$root/DEBIAN/conffiles"
install --mode 755 "$here/postinst" "$here/prerm" "$here/postrm" "$root/DEBIAN/"
cat > "$root/DEBIAN/control" <<CONTROL
Package: 3lisx
Version: $version
Architecture: $architecture
Maintainer: 3lisx project <https://github.com/kennerblick/3lisx/issues>
Depends: libc6 (>= 2.41), systemd
Section: httpd
Priority: optional
Homepage: https://github.com/kennerblick/3lisx
Description: web server and reverse proxy, secure by default
 TLS 1.3 with post-quantum key exchange, checked configurations with history and
 rollback, automatic certificates, an API and a GUI for management.
CONTROL

dpkg-deb --root-owner-group --build "$root" "$output/3lisx_${version}_$architecture.deb"
