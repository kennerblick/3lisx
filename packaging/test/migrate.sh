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

answer y | 3lisx migrate > /dev/null
expect "existing configuration untouched" "$before" "$(sha256sum /etc/3lisx/config.toml)"
expect "site taken over" yes "$(grep -q '"test.example"' /etc/3lisx/config.migrated.toml && echo yes)"
3lisx check /etc/3lisx/config.migrated.toml
expect "NGINX still serves" 200 "$(status / 8088)"
systemctl stop nginx
