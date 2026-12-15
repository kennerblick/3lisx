#!/bin/sh
# Compares 3lisx with NGINX, Apache, HAProxy, Caddy and Traefik, see docs/PERFORMANCE.md.
# Usage, from the root of the repository: bench/run.sh <directory for the results>
set -eu

results=$1
work=/tmp/3lisx-bench
servers=bench/servers
duration=${DURATION:-15s}
rounds=${ROUNDS:-3}
connections=${CONNECTIONS:-64}
# Each part gets its own cores, so they do not slow down each other.
server_cpus=0-1
backend_cpus=2-3
load_cpus=4-7

prepare() {
    rm -rf "$work"
    mkdir -p "$work/www/static" "$work/backend" "$work/logs" "$work/state" "$results/raw"
    head -c 1024 /dev/urandom > "$work/www/static/1k.bin"
    cp "$work/www/static/1k.bin" "$work/backend/1k.bin"
    openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 7 \
        -subj /CN=bench-authority -keyout "$work/ca-key.pem" -out "$work/ca.pem" 2> /dev/null
    printf "subjectAltName = DNS:localhost\nbasicConstraints = CA:FALSE\n" > "$work/server.ext"
    openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj /CN=localhost \
        -keyout "$work/key.pem" 2> /dev/null |
        openssl x509 -req -CA "$work/ca.pem" -CAkey "$work/ca-key.pem" -days 7 \
            -extfile "$work/server.ext" -out "$work/cert.pem" 2> /dev/null
    cat "$work/cert.pem" "$work/key.pem" > "$work/combined.pem"
}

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

command_of() {
    case $1 in
        3lisx) echo "3lisx run $servers/3lisx.toml" ;;
        nginx) echo "nginx -e stderr -g 'daemon off;' -c $PWD/$servers/nginx.conf" ;;
        apache) echo "apache2 -DFOREGROUND -f $PWD/$servers/apache.conf" ;;
        haproxy) echo "haproxy -f $servers/haproxy.cfg" ;;
        caddy) echo "caddy run --adapter caddyfile --config $servers/Caddyfile" ;;
        traefik) echo "traefik --configFile=$servers/traefik.yml" ;;
        backend) echo "nginx -e stderr -g 'daemon off;' -c $PWD/$servers/backend.conf" ;;
    esac
}

# Starts in its own process group, whose number is printed.
start() {
    name=$1 cpus=$2
    STATE_DIRECTORY=$work/state RUNTIME_DIRECTORY=$work/state \
        setsid taskset -c "$cpus" sh -c "exec $(command_of "$name")" \
        > "$work/logs/$name.log" 2>&1 &
    echo $!
}

stop() {
    /bin/kill -TERM -- "-$1" 2> /dev/null || return 0
    while /bin/kill -0 -- "-$1" 2> /dev/null; do sleep 0.2; done
}

wait_for() {
    for _ in $(seq 50); do
        curl -fso /dev/null --cacert "$work/ca.pem" "$1" && return 0
        sleep 0.2
    done
    echo "no answer from $1" >&2
    return 1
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
describe_system
backend=$(start backend "$backend_cpus")
group=
trap 'stop "$backend"; [ -z "$group" ] || stop "$group"' EXIT
wait_for http://127.0.0.1:9000/
for server in ${SERVERS:-3lisx nginx apache haproxy caddy traefik}; do
    if curl -so /dev/null http://localhost:8080/; then
        echo "port 8080 is still in use" >&2
        exit 1
    fi
    group=$(start "$server" "$server_cpus")
    wait_for https://localhost:8443/proxy/1k
    scenarios "$server"
    echo "$server $(memory "$group")" >> "$results/memory.txt"
    stop "$group"
    group=
done
