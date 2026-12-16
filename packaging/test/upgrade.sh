#!/bin/bash
# Fills an older build with data, updates it to a newer one, then restores a copy of its
# directories on a machine without 3lisx. Only for machines that are thrown away.
# Usage: sudo packaging/test/upgrade.sh <older program> <newer program>
old=$(realpath "$1")
new=$(realpath "$2")
cd "$(dirname "$0")"
. ./common.sh

if [ "${CI:-}" != true ]; then
    echo "This changes the system and therefore only runs in CI."
    exit 1
fi
trap '[ $? = 0 ] || { journalctl --unit 3lisx --unit 3lisx-admin --no-pager --lines 50; ss -ltnp; }' EXIT

create_site
mkdir -p /srv/backend/app
echo "backend" > /srv/backend/app/index.html
python3 -m http.server 8081 --bind 127.0.0.1 --directory /srv/backend 2>/dev/null &
backend=$!

api=https://127.0.0.1:9443/api/v1
ask() {
    curl --silent --fail --cacert /var/lib/3lisx-admin/certificate.pem \
        --header "Authorization: Bearer $token" "$@"
}

# Everything that the steps before have created.
everything_is_there() {
    eventually answers / 200
    expect "$1: configuration" 404 "$(status /app/)"
    expect "$1: history" 2 "$(3lisx history | wc -l)"
    expect "$1: users" "kim  operator" "$(sudo -u elisx-admin 3lisx user list)"
    eventually ask "$api/status"
    expect "$1: audit log" 1 "$(ask "$api/audit" | grep -c '"who":"test"')"
}

../install.sh "$old" > /dev/null
install --mode 644 config.toml /etc/3lisx/config.toml
systemctl start 3lisx
eventually answers / 200
sudo -u elisx-admin 3lisx user create kim operator > /dev/null
token=$(sudo -u elisx-admin 3lisx token create test administrator 1)
systemctl start 3lisx-admin
eventually ask "$api/status"
base=$(ask --include "$api/config" | tr -d '\r' | sed -n 's/^etag: //p')
sed 's|path = "/app"|path = "/new"|' config.toml |
    ask --request PUT --header "If-Match: $base" --data-binary @- "$api/config" > /dev/null
everything_is_there "older version"

../install.sh "$new" > /dev/null
systemctl restart 3lisx
systemctl try-restart 3lisx-admin
expect "newer program" same "$(cmp --silent "$new" /usr/local/bin/3lisx && echo same)"
everything_is_there "after the update"

# The backup of docs/INSTALLATION.md.
systemctl stop 3lisx 3lisx-admin
tar --create --file /tmp/3lisx-backup.tar /etc/3lisx /var/lib/3lisx /var/lib/3lisx-admin

# A new machine: nothing of 3lisx is left, and its users get other numbers.
systemctl disable --quiet 3lisx 3lisx-admin
rm -r /etc/3lisx /var/lib/3lisx /var/lib/3lisx-admin /usr/local/bin/3lisx
userdel elisx
userdel elisx-admin
groupdel elisx-control
useradd --system --no-create-home occupies-a-number

../install.sh "$new" > /dev/null
tar --extract --file /tmp/3lisx-backup.tar --directory /
systemctl start 3lisx 3lisx-admin
everything_is_there "after the restore"
expect "owner after the restore" elisx "$(stat --format %U /var/lib/3lisx/acme)"

systemctl stop 3lisx 3lisx-admin
kill "$backend"
