# Shared by run.sh and soak.sh. Paths are relative to the root of the repository.

work=/tmp/3lisx-bench
servers=bench/servers
# Each part gets its own cores, so they do not slow down each other.
server_cpus=0-1
backend_cpus=2-3
load_cpus=4-7

prepare() {
    rm -rf "$work"
    mkdir -p "$work/www/static" "$work/backend" "$work/logs" "$work/state"
    head -c 1024 /dev/urandom > "$work/www/static/1k.bin"
    cp "$work/www/static/1k.bin" "$work/backend/1k.bin"
    openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 7 \
        -subj /CN=bench-authority -keyout "$work/ca-key.pem" -out "$work/ca.pem" 2> /dev/null
    printf "subjectAltName = DNS:localhost\nbasicConstraints = CA:FALSE\n" > "$work/server.ext"
    issue_certificate
    cat "$work/cert.pem" "$work/key.pem" > "$work/combined.pem"
}

# A new key and certificate for localhost, signed by the authority of prepare.
issue_certificate() {
    openssl req -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj /CN=localhost \
        -keyout "$work/key.new" 2> /dev/null |
        openssl x509 -req -CA "$work/ca.pem" -CAkey "$work/ca-key.pem" -days 7 \
            -extfile "$work/server.ext" -out "$work/cert.new" 2> /dev/null
    mv "$work/key.new" "$work/key.pem"
    mv "$work/cert.new" "$work/cert.pem"
}

command_of() {
    case $1 in
        3lisx) echo "3lisx run ${config:-$servers/3lisx.toml}" ;;
        nginx) echo "nginx -e stderr -g 'daemon off;' -c $PWD/$servers/nginx.conf" ;;
        apache) echo "apache2 -DFOREGROUND -f $PWD/$servers/apache.conf" ;;
        haproxy) echo "haproxy -f $servers/haproxy.cfg" ;;
        caddy) echo "caddy run --adapter caddyfile --config $servers/Caddyfile" ;;
        traefik) echo "traefik --configFile=$servers/traefik.yml" ;;
        backend) echo "nginx -e stderr -g 'daemon off;' -c $PWD/$servers/backend.conf" ;;
    esac
}

# Starts in its own process group, whose number is printed. The log of each request goes
# to /dev/null, errors to the log directory.
start() {
    name=$1 cpus=$2
    STATE_DIRECTORY=$work/state RUNTIME_DIRECTORY=$work/state \
        setsid taskset -c "$cpus" sh -c "exec $(command_of "$name")" \
        > /dev/null 2> "$work/logs/$name.log" &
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

refuse_used_ports() {
    if curl -so /dev/null http://localhost:8080/; then
        echo "port 8080 is still in use" >&2
        exit 1
    fi
}
