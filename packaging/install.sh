#!/bin/sh
# Installs or updates 3lisx as a systemd service. Starts nothing and leaves the
# configuration alone.
# Usage: sudo packaging/install.sh [path of the program]
set -eu

here=$(dirname "$0")
program=${1:-"$here/../target/release/3lisx"}

"$program" --version
install -D --mode 755 "$program" /usr/local/bin/3lisx
install -D --mode 644 "$here/3lisx.sysusers" /etc/sysusers.d/3lisx.conf
systemd-sysusers /etc/sysusers.d/3lisx.conf
install --directory --mode 755 /etc/3lisx
install -D --mode 644 "$here/3lisx.service" /etc/systemd/system/3lisx.service
systemctl daemon-reload

echo "Installed. See docs/INSTALLATION.md for the next steps."
