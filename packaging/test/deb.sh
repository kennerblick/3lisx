#!/bin/bash
# Installs the Debian package, runs it, installs it again and removes it. Only for machines
# that are thrown away.
# Usage: sudo packaging/test/deb.sh <package>
package=$(realpath "$1")
cd "$(dirname "$0")"
. ./common.sh

if [ "${CI:-}" != true ]; then
    echo "This changes the system and therefore only runs in CI."
    exit 1
fi
trap '[ $? = 0 ] || { journalctl --unit 3lisx --no-pager --lines 50; ss -ltnp; }' EXIT

create_site
apt-get install --yes --quiet "$package" > /dev/null
expect "nothing started" inactive "$(systemctl is-active 3lisx || true)"
owner() { stat --format '%U %G %a' /etc/3lisx; }
expect "owner of the configuration" "elisx-admin elisx 750" "$(owner)"
install --mode 644 config.toml /etc/3lisx/config.toml
systemctl start 3lisx
eventually answers / 200
process=$(systemctl show --property MainPID --value 3lisx)
expect "user" elisx "$(stat --format %U "/proc/$process")"

# Ubuntu restarts it with needrestart, the package itself does not.
chown root:elisx-admin /etc/3lisx
chmod 775 /etc/3lisx
apt-get install --yes --quiet --reinstall "$package" > /dev/null
expect "an update closes the directory" "elisx-admin elisx 750" "$(owner)"
eventually answers / 200
expect "an update keeps the configuration" same \
    "$(cmp --silent config.toml /etc/3lisx/config.toml && echo same)"
chmod 755 /etc/3lisx
warned=$(apt-get install --yes --quiet --reinstall "$package" 2>&1 > /dev/null | grep --count "others may use /etc/3lisx" || true)
expect "open rights are named" 1 "$warned"
chmod 750 /etc/3lisx

apt-get remove --yes --quiet 3lisx > /dev/null
expect "stopped on removal" inactive "$(systemctl is-active 3lisx || true)"
expect "program removed" missing "$(test -e /usr/bin/3lisx || test -e /usr/bin/3lisx-migrate || echo missing)"
chmod 755 /etc/3lisx
expect "configuration kept" same "$(cmp --silent config.toml /etc/3lisx/config.toml && echo same)"
expect "history kept" yes "$(test -d /var/lib/3lisx && echo yes)"
