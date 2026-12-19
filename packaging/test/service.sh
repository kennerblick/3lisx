#!/bin/bash
# Installs the service and tests it. Only for machines that are thrown away.
# Usage: sudo packaging/test/service.sh
cd "$(dirname "$0")"
. ./common.sh

if [ "${CI:-}" != true ]; then
    echo "This changes the system and therefore only runs in CI."
    exit 1
fi
# Twice port 443 was taken on the runner by something else; this shows by what.
trap '[ $? = 0 ] || { journalctl --unit 3lisx --unit 3lisx-admin --no-pager --lines 50; ss -ltnp; }' EXIT

create_site
mkdir -p /srv/backend/app
echo "backend" > /srv/backend/app/index.html
python3 -m http.server 8081 --bind 127.0.0.1 --directory /srv/backend 2>/dev/null &
backend=$!

../install.sh
install --mode 644 config.toml /etc/3lisx/config.toml
systemctl start 3lisx
eventually answers / 200

expect "file" 200 "$(status /)"
expect "link leading outside" 404 "$(status /passwd)"
expect "backend with a name" 200 "$(status /app/)"

process=$(systemctl show --property MainPID --value 3lisx)
expect "user" elisx "$(stat --format %U "/proc/$process")"
expect "rights" 0000000000000400 "$(awk '/^CapEff/ {print $2}' "/proc/$process/status")"
expect "no way to more rights" 1 "$(awk '/^NoNewPrivs/ {print $2}' "/proc/$process/status")"
expect "no dump of the memory" "0 0" \
    "$(awk '/^Max core file size/ {print $5, $6}' "/proc/$process/limits")"
expect "directory of the socket" "elisx elisx-control 2750" \
    "$(stat --format '%U %G %a' /run/3lisx)"
expect "configuration" "elisx-admin elisx 750" "$(stat --format '%U %G %a' /etc/3lisx)"
if sudo -u nobody cat /etc/3lisx/config.toml > /dev/null; then
    expect "other users read the configuration" "an error" "success"
fi
for service in 3lisx 3lisx-admin; do
    for limit in MemoryMax TasksMax LimitNOFILE StartLimitBurst; do
        expect "$limit of $service" set "$(systemctl show --property $limit --value $service |
            grep --extended-regexp --quiet '^[0-9]+$' && echo set)"
    done
done
expect "control socket" "elisx elisx-control 660" \
    "$(stat --format '%U %G %a' /run/3lisx/control.sock)"
if sudo -u nobody 3lisx status; then
    expect "other users at the control socket" "an error" "success"
fi
if setpriv --reuid nobody --regid elisx-control --clear-groups 3lisx status; then
    expect "a member of the group at the control socket" "an error" "success"
fi
# Only whoever got as far as the socket is logged.
is_refused() { journalctl --unit 3lisx | grep "control socket refused" > /dev/null; }
eventually is_refused
echo "ok: the attempt is in the log"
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
3lisx rollback /etc/3lisx/config.toml "$first" "test"
eventually answers /app/ 200
expect "history" 3 "$(3lisx history | wc -l)"

log=/var/log/3lisx/access.log
{
    cat config.toml
    printf '[[log]]\nformat = "combined"\nfile = "%s"\n' $log
} > /etc/3lisx/config.toml
systemctl reload 3lisx
status "/?id=1" > /dev/null
eventually grep --quiet '^127.0.0.1 - - .* "GET /?id=1 HTTP/1.1" 200 ' $log
expect "log file" "elisx adm 640" "$(stat --format '%U %G %a' $log)"
logrotate --force /etc/logrotate.d/3lisx
logs_again() {
    status "/?id=2" > /dev/null
    grep --quiet "id=2" $log
}
eventually logs_again
expect "log file after logrotate" "0 1" "$(grep -c "id=1" $log) $(grep -c "id=1" $log.1)"

api=https://127.0.0.1:9443/api/v1
ask() {
    curl --silent --fail --cacert /var/lib/3lisx-admin/certificate.pem \
        --header "Authorization: Bearer $token" "$@"
}
token=$(sudo -u elisx-admin 3lisx token create test administrator 1)
systemctl start 3lisx-admin
eventually ask "$api/status"
ask --output /tmp/page.html https://127.0.0.1:9443/
expect "GUI" 1 "$(grep -c /app.js /tmp/page.html)"
base=$(ask --include "$api/config" | tr -d '\r' | sed -n 's/^etag: //p')
sed 's|path = "/app"|path = "/managed"|' config.toml |
    ask --request PUT --header "If-Match: $base" --data-binary @- "$api/config"
expect "change with the API" 404 "$(status /app/)"

process=$(systemctl show --property MainPID --value 3lisx-admin)
expect "user of the management" elisx-admin "$(stat --format %U "/proc/$process")"
expect "rights of the management" 0000000000000000 \
    "$(awk '/^CapEff/ {print $2}' "/proc/$process/status")"
expect "no dump of the memory of the management" "0 0" \
    "$(awk '/^Max core file size/ {print $5, $6}' "/proc/$process/limits")"
install -D --mode 640 --group elisx /dev/null /etc/3lisx/certs/key.pem
for private in /etc/3lisx/certs/key.pem /var/lib/3lisx/acme; do
    if sudo -u elisx-admin test -r "$private"; then
        expect "management reads $private" "an error" "success"
    fi
done
systemd-analyze security --no-pager --threshold 20 3lisx-admin.service > /dev/null
echo "ok: rating of the management by systemd"

../install.sh > /dev/null
expect "update keeps the configuration" 1 "$(grep -c '"/managed"' /etc/3lisx/config.toml)"
systemctl restart 3lisx
eventually answers / 200
expect "change with the API after a restart" 404 "$(status /app/)"

systemctl stop 3lisx 3lisx-admin
for service in 3lisx 3lisx-admin; do
    expect "end of $service" success "$(systemctl show --property Result --value $service)"
done
kill "$backend"
