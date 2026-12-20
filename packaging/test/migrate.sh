#!/bin/bash
# Takes over a site of NGINX with the assistant. Expects 3lisx installed and a configuration
# of it in place, as service.sh leaves them. Only for machines that are thrown away.
# Usage: sudo packaging/test/migrate.sh
cd "$(dirname "$0")"
. ./common.sh

if [ "${CI:-}" != true ]; then
    echo "This changes the system and therefore only runs in CI."
    exit 1
fi

create_site
apt-get install --yes --quiet nginx > /dev/null
rm -f /etc/nginx/sites-enabled/default
cat > /etc/nginx/sites-enabled/test <<SITE
server {
    listen 8088;
    server_name test.example;
    root $site;
}
SITE
systemctl restart nginx
expect "NGINX serves" 200 "$(status / 8088)"

before=$(sha256sum /etc/3lisx/config.toml)
# Runners also have Apache; then the assistant asks for a number, and NGINX comes first.
listing=$(3lisx-migrate < /dev/null)
choice=$(grep -q '1) nginx.service' <<< "$listing" && echo 1 || true)
answer() {
    if [ -n "$choice" ]; then echo "$choice"; fi
    echo "$1"
}
answers=$(answer n | 3lisx-migrate)
echo "$answers"
expect "found" 1 "$(grep -c 'nginx.service: running.*/etc/nginx/nginx.conf' <<< "$answers")"
expect "no means no" 1 "$(grep -c 'Nothing was changed.' <<< "$answers")"
expect "nothing written without yes" missing "$(test -e /etc/3lisx/config.migrated.toml || echo missing)"

# The service and the management can write to these places. Root must not follow what they leave there.
echo untouched > /root/victim
ln -s /root/victim /etc/3lisx/config.migrated.toml
ln -s /root/victim /etc/3lisx/config.trial.toml
printf 'ssh.service disabled stopped\n/var/lib/3lisx/evil.service enabled running\n' \
    > /var/lib/3lisx/migration
chown elisx:elisx /var/lib/3lisx/migration

# The settings of the service that restrict it, without those that the trial has for itself.
restrictions=$(sed -n '/^\[Service\]/,/^\[Install\]/s/^\([A-Za-z]*\)=.*/\1/p' ../3lisx.service |
    grep -vE '^(Exec|Restart|ReadWritePaths$|RuntimeDirectory$|StateDirectory$|TimeoutStopSec)' |
    sort -u | paste -sd,)
restricted() { systemctl show "$1" --property "$restrictions" | sort; }

# Write, try next to NGINX only for this machine, look at the trial, end it with Enter.
try() {
    answer $'y\ny\nn'
    eventually systemctl is-active --quiet 3lisx-trial >&2
    eventually answers / 200 18088 >&2
    restricted 3lisx-trial > /root/trial.restrictions
    ss --tcp --listening --numeric --no-header 'sport = :18088' | awk '{print $4}' > /root/trial.address
    echo
}
answers=$(try | 3lisx-migrate)
echo "$answers"
expect "trial restricted like the service" "$(restricted 3lisx.service)" "$(cat /root/trial.restrictions)"
expect "trial restricted at all" 1 "$(grep -c '^ProtectSystem=strict$' /root/trial.restrictions)"
expect "trial only for this machine" 127.0.0.1:18088 "$(cat /root/trial.address)"
expect "planted links not followed" untouched "$(cat /root/victim)"
expect "planted link replaced" "regular file" "$(stat --format %F /etc/3lisx/config.migrated.toml)"
expect "record of the service ignored" 0 "$(grep -c 'took over' <<< "$answers" || true)"
rm /var/lib/3lisx/migration
expect "trial answers like NGINX" 1 "$(grep -c 'In the trial, 3lisx answers every host as nginx.service does' <<< "$answers")"
expect "trial ended" 1 "$(grep -c 'The trial has ended' <<< "$answers")"
expect "trial stopped" inactive "$(systemctl is-active 3lisx-trial || true)"
expect "trial removed" missing "$(test -e /etc/3lisx/config.trial.toml || test -e /var/lib/3lisx-trial || echo missing)"
expect "existing configuration untouched" "$before" "$(sha256sum /etc/3lisx/config.toml)"
expect "site taken over" yes "$(grep -q '"test.example"' /etc/3lisx/config.migrated.toml && echo yes)"
3lisx check /etc/3lisx/config.migrated.toml
expect "NGINX still serves" 200 "$(status / 8088)"

# The switch is offered only if the assistant writes the configuration of 3lisx itself.
systemctl disable --quiet --now 3lisx.service
mv /etc/3lisx/config.toml /etc/3lisx/config.before-test
rm /etc/3lisx/config.migrated.toml
state() { echo "$(systemctl is-enabled "$1") $(systemctl is-active "$1")"; }
nginx_before=$(state nginx.service)
ours_before=$(state 3lisx.service)

# A configuration that 3lisx would refuse must not become the one that the service uses.
install -m 600 /dev/null /root/broken.pem
cat > /etc/nginx/sites-enabled/broken <<SITE
server {
    listen 8089 ssl;
    server_name broken.example;
    root $site;
    ssl_certificate /root/broken.pem;
    ssl_certificate_key /root/broken.pem;
}
SITE
answers=$(answer y | 3lisx-migrate || true)
echo "$answers"
expect "broken certificate found" 1 "$(grep -c '3lisx would refuse this' <<< "$answers")"
expect "not used by the service" missing "$(test -e /etc/3lisx/config.toml || echo missing)"
expect "written to be corrected" yes "$(grep -q '"broken.example"' /etc/3lisx/config.migrated.toml && echo yes)"
rm /etc/nginx/sites-enabled/broken /etc/3lisx/config.migrated.toml

# Write, no trial, switch.
answers=$(answer $'y\nn\ny' | 3lisx-migrate)
echo "$answers"
expect "switched" 1 "$(grep -c 'answers every host as nginx.service did' <<< "$answers")"
expect "NGINX stopped and disabled" "disabled inactive" "$(state nginx.service)"
expect "3lisx started and enabled" "enabled active" "$(state 3lisx.service)"
expect "3lisx serves" 200 "$(status / 8088)"
expect "record only for root" "root 700 root 600" \
    "$(stat --format '%U %a' /var/lib/3lisx-migrate /var/lib/3lisx-migrate/record | paste -sd' ')"

# A forged record must not choose what root stops and starts.
record=/var/lib/3lisx-migrate/record
cp --preserve /var/lib/3lisx-migrate/record /root/record
refused() {
    if echo y | 3lisx-migrate; then
        echo "FAILED: $1 was used"
        exit 1
    fi
    expect "$1 changes nothing" "$services" "$(state ssh.service) $(state nginx.service) $(state 3lisx.service)"
}
services="$(state ssh.service) $(state nginx.service) $(state 3lisx.service)"
sed -i 's/^nginx.service.*/ssh.service disabled stopped/' $record
refused "a record of another service"
sed -i 's/^ssh.service.*/\/var\/lib\/3lisx\/evil.service enabled running/' $record
refused "a record with a path"
cp --preserve /root/record $record
chown elisx $record
refused "a record of another user"
rm $record
ln -s /root/record $record
refused "a link to a record"
rm $record
cp --preserve /root/record $record

answers=$(echo y | 3lisx-migrate)
echo "$answers"
expect "back" 1 "$(grep -c 'nginx.service is back as before' <<< "$answers")"
expect "NGINX as before" "$nginx_before" "$(state nginx.service)"
expect "3lisx as before" "$ours_before" "$(state 3lisx.service)"
expect "NGINX serves again" 200 "$(status / 8088)"
expect "nothing left to undo" 0 "$(echo n | 3lisx-migrate | grep -c 'took over')"
mv /etc/3lisx/config.before-test /etc/3lisx/config.toml
systemctl stop nginx
