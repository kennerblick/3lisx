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
listing=$(3lisx migrate < /dev/null)
choice=$(grep -q '1) nginx.service' <<< "$listing" && echo 1 || true)
answer() {
    if [ -n "$choice" ]; then echo "$choice"; fi
    echo "$1"
}
answers=$(answer n | 3lisx migrate)
echo "$answers"
expect "found" 1 "$(grep -c 'nginx.service: running.*/etc/nginx/nginx.conf' <<< "$answers")"
expect "no means no" 1 "$(grep -c 'Nothing was changed.' <<< "$answers")"
expect "nothing written without yes" missing "$(test -e /etc/3lisx/config.migrated.toml || echo missing)"

# Write, try next to NGINX, end the trial with Enter.
answers=$(answer $'y\ny\n' | 3lisx migrate)
echo "$answers"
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

# Write, no trial, switch.
answers=$(answer $'y\nn\ny' | 3lisx migrate)
echo "$answers"
expect "switched" 1 "$(grep -c 'answers every host as nginx.service did' <<< "$answers")"
expect "NGINX stopped and disabled" "disabled inactive" "$(state nginx.service)"
expect "3lisx started and enabled" "enabled active" "$(state 3lisx.service)"
expect "3lisx serves" 200 "$(status / 8088)"

answers=$(echo y | 3lisx migrate)
echo "$answers"
expect "back" 1 "$(grep -c 'nginx.service is back as before' <<< "$answers")"
expect "NGINX as before" "$nginx_before" "$(state nginx.service)"
expect "3lisx as before" "$ours_before" "$(state 3lisx.service)"
expect "NGINX serves again" 200 "$(status / 8088)"
expect "nothing left to undo" 0 "$(echo n | 3lisx migrate | grep -c 'took over')"
mv /etc/3lisx/config.before-test /etc/3lisx/config.toml
systemctl stop nginx
