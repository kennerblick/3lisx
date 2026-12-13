#!/bin/bash
# Installs the service and tests it. Only for machines that are thrown away.
# Usage: sudo packaging/test/service.sh
cd "$(dirname "$0")"
. ./common.sh

if [ "${CI:-}" != true ]; then
    echo "This changes the system and therefore only runs in CI."
    exit 1
fi
trap '[ $? = 0 ] || journalctl --unit 3lisx --no-pager --lines 50' EXIT

create_site
mkdir -p /srv/backend/app
echo "backend" > /srv/backend/app/index.html
python3 -m http.server 8081 --bind 127.0.0.1 --directory /srv/backend 2>/dev/null &
backend=$!

../install.sh
install --mode 640 --group elisx config.toml /etc/3lisx/config.toml
systemctl start 3lisx
eventually answers / 200

expect "file" 200 "$(status /)"
expect "link leading outside" 404 "$(status /passwd)"
expect "backend with a name" 200 "$(status /app/)"

process=$(systemctl show --property MainPID --value 3lisx)
expect "user" elisx "$(stat --format %U "/proc/$process")"
expect "rights" 0000000000000400 "$(awk '/^CapEff/ {print $2}' "/proc/$process/status")"
expect "no way to more rights" 1 "$(awk '/^NoNewPrivs/ {print $2}' "/proc/$process/status")"
expect "control socket" "elisx 600" "$(stat --format '%U %a' /run/3lisx/control.sock)"
if sudo -u nobody 3lisx status; then
    expect "other users at the control socket" "an error" "success"
fi
expect "storage" "elisx 700" "$(stat --format '%U %a' /var/lib/3lisx/acme)"
systemd-analyze security --no-pager --threshold 20 3lisx.service > /dev/null
echo "ok: rating of systemd"

echo "nonsense" >> /etc/3lisx/config.toml
if systemctl reload 3lisx; then
    expect "reload with a mistake" "an error" "success"
fi
sed 's|"0.0.0.0:80"|"0.0.0.0:8081"|' config.toml > /etc/3lisx/config.toml
if systemctl reload 3lisx; then
    expect "reload with an occupied port" "an error" "success"
fi
expect "still running after a mistake" 200 "$(status /)"

sed 's|path = "/app"|path = "/new"|' config.toml > /etc/3lisx/config.toml
systemctl reload 3lisx
eventually answers /app/ 404
expect "same process after a reload" "$process" \
    "$(systemctl show --property MainPID --value 3lisx)"

first=$(3lisx history | head -n 1 | awk '{print $2}')
3lisx history "$first" > /etc/3lisx/config.toml
systemctl reload 3lisx
eventually answers /app/ 200
expect "history" 3 "$(3lisx history | wc -l)"

../install.sh > /dev/null
expect "update keeps the configuration" 1 "$(grep -c '"/app"' /etc/3lisx/config.toml)"
systemctl restart 3lisx
eventually answers / 200

systemctl stop 3lisx
expect "end" success "$(systemctl show --property Result --value 3lisx)"
kill "$backend"
