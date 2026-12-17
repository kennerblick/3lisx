#!/bin/sh
# Compares 3lisx with NGINX, Apache, HAProxy, Caddy and Traefik, see docs/PERFORMANCE.md.
# Usage, from the root of the repository: bench/run.sh <directory for the results>
set -eu

results=$1
. bench/common.sh
duration=${DURATION:-15s}
rounds=${ROUNDS:-3}
connections=${CONNECTIONS:-64}

describe_system() {
    {
        date -u +%Y-%m-%dT%H:%MZ
        uname -sr
        lscpu | grep -E "^(Model name|CPU\(s\)|Thread)"
        free -m | grep "^Mem"
        3lisx --version
        nginx -v 2>&1
        apache2 -v | head -n 1
        haproxy -v | head -n 1
        caddy version
        traefik version | head -n 1
        oha --version
        openssl version
    } > "$results/system.txt"
}

# Resident memory of all processes of a group, in KiB.
memory() {
    ps -o rss= -g "$1" | awk '{ sum += $1 } END { print sum }'
}

measure() {
    server=$1 scenario=$2 url=$3
    shift 3
    for round in $(seq "$rounds"); do
        taskset -c "$load_cpus" oha -z "$duration" -c "$connections" --no-tui \
            --output-format json --cacert "$work/ca.pem" "$@" "$url" \
            > "$results/raw/$server-$scenario-$round.json"
    done
}

scenarios() {
    server=$1 http=http://localhost:8080 https=https://localhost:8443
    case $server in
        haproxy | traefik) ;;
        *)
            measure "$server" static-http "$http/static/1k.bin"
            measure "$server" static-https "$https/static/1k.bin"
            ;;
    esac
    measure "$server" proxy-http "$http/proxy/1k"
    measure "$server" proxy-https "$https/proxy/1k"
    measure "$server" proxy-https-new "$https/proxy/1k" --disable-keepalive
}

prepare
mkdir -p "$results/raw"
describe_system
backend=$(start backend "$backend_cpus")
group=
trap 'stop "$backend"; [ -z "$group" ] || stop "$group"' EXIT
wait_for http://127.0.0.1:9000/
for server in ${SERVERS:-3lisx nginx apache haproxy caddy traefik}; do
    refuse_used_ports
    group=$(start "$server" "$server_cpus")
    wait_for https://localhost:8443/proxy/1k
    scenarios "$server"
    echo "$server $(memory "$group")" >> "$results/memory.txt"
    stop "$group"
    group=
done
