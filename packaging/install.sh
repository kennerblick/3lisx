#!/bin/sh
# Installs or updates 3lisx and its management as systemd services. Starts nothing and leaves the
# configuration alone.
# Usage: sudo packaging/install.sh [path of the program]
set -eu

here=$(dirname "$0")
program=${1:-"$here/../target/release/3lisx"}

# Does it run here at all? Not as root, because nothing of it needs to.
new=/usr/local/bin/.3lisx.new
trap 'rm -f "$new"' EXIT
install -D --mode 755 "$program" "$new"
setpriv --reuid 65534 --regid 65534 --clear-groups --no-new-privs "$new" --version
mv "$new" /usr/local/bin/3lisx
# The server works without it.
migrate=$(dirname "$program")/3lisx-migrate
if [ -e "$migrate" ]; then
    install -D --mode 755 "$migrate" /usr/local/bin/3lisx-migrate
fi
install -D --mode 644 "$here/3lisx.sysusers" /etc/sysusers.d/3lisx.conf
systemd-sysusers /etc/sysusers.d/3lisx.conf
install -D --mode 644 "$here/3lisx.tmpfiles" /etc/tmpfiles.d/3lisx.conf
systemd-tmpfiles --create /etc/tmpfiles.d/3lisx.conf
install -D --mode 644 "$here/3lisx.logrotate" /etc/logrotate.d/3lisx
# The management replaces the configuration in it, the server reads it. Nobody else.
install --directory --mode 750 --owner elisx-admin --group elisx /etc/3lisx
install -D --mode 644 "$here/3lisx.service" /etc/systemd/system/3lisx.service
install -D --mode 644 "$here/3lisx-admin.service" /etc/systemd/system/3lisx-admin.service
systemctl daemon-reload

echo "Installed. See docs/INSTALLATION.md for the next steps."
