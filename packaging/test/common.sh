# Shared by the tests of the service and the container.
set -euo pipefail

site=/srv/3lisx-test

# Files that are served, and a link to one that must not be.
create_site() {
    mkdir -p "$site"
    echo "it works" > "$site/index.html"
    ln -sf /etc/passwd "$site/passwd"
    chmod -R a+rX "$site"
}

# The status of a path, on port 80 or the given one.
status() {
    curl --silent --output /dev/null --write-out '%{http_code}' --max-time 10 \
        --header "Host: test.example" "http://127.0.0.1:${2:-80}$1" || true
}

expect() {
    if [ "$2" != "$3" ]; then
        echo "FAILED: $1: expected $2, got $3"
        exit 1
    fi
    echo "ok: $1"
}

# Repeats a command for up to ten seconds until it succeeds.
eventually() {
    for _ in $(seq 50); do
        if "$@"; then return; fi
        sleep 0.2
    done
    echo "FAILED: $*"
    exit 1
}

answers() {
    [ "$(status "$1" "${3:-80}")" = "$2" ]
}
