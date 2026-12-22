#!/bin/sh
# How long a visitor with an open connection waits while others start TLS handshakes without
# end, see docs/PERFORMANCE.md.
# Usage, from the root of the repository: bench/handshakes.sh <results> <name>=<3lisx> ...
set -eu

results=$1
shift
. bench/common.sh
config=$work/handshakes.toml
visitor_cpus=2-3

# Percentiles in milliseconds, then requests per second.
summary() {
    python3 -c 'import json, sys
r = json.load(open(sys.argv[1]))
p = r["latencyPercentiles"]
print(*(round(p[k] * 1000, 2) for k in ("p50", "p99", "p99.9")), round(r["summary"]["requestsPerSec"]), sep=",")' "$1"
}

visit() {
    taskset -c "$visitor_cpus" oha -z 10s -c 1 -q 100 --no-tui --output-format json \
        http://localhost:8080/static/1k.bin > "$work/visitor.json"
}

prepare
sed 's/^\[limits\]/&\nconnections_per_client = 5000/' "$servers/3lisx.toml" > "$config"
echo "build,round,flood,p50_ms,p99_ms,p999_ms,requests_per_second" > "$results"
group=
trap '[ -z "$group" ] || stop "$group"' EXIT
for round in 1 2 3; do
    for build; do
        refuse_used_ports
        mkdir -p "$work/bin"
        ln -sf "${build#*=}" "$work/bin/3lisx"
        group=$(PATH=$work/bin:$PATH start 3lisx "$server_cpus")
        wait_for https://localhost:8443/static/1k.bin
        visit
        echo "${build%%=*},$round,none,$(summary "$work/visitor.json")" | tee -a "$results"
        taskset -c "$load_cpus" oha -z 14s -c 1000 --disable-keepalive --no-tui \
            --output-format json --cacert "$work/ca.pem" https://localhost:8443/static/1k.bin \
            > "$work/flood.json" &
        flood=$!
        sleep 2
        visit
        wait "$flood"
        echo "${build%%=*},$round,1000 clients,$(summary "$work/visitor.json")" | tee -a "$results"
        echo "${build%%=*},$round,handshakes,$(summary "$work/flood.json")" | tee -a "$results"
        stop "$group"
        group=
    done
done
