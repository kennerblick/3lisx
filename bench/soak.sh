#!/bin/sh
# Keeps 3lisx under steady load for hours while its configuration and certificate change,
# see docs/TESTING.md. Usage, from the root of the repository: bench/soak.sh <directory>
set -eu

results=$1
. bench/common.sh
minutes=${MINUTES:-240}
interval=${INTERVAL:-60}
change_every=${CHANGE_EVERY:-5}
rate=${RATE:-2000}
config=$work/3lisx.toml

# Two configurations that differ by one route, used in turn.
write_configurations() {
    cp "$servers/3lisx.toml" "$work/first.toml"
    cp "$servers/3lisx.toml" "$work/second.toml"
    printf '\n[[site.route]]\npath = "/other"\nupstream = "backend"\n' >> "$work/second.toml"
    cp "$work/first.toml" "$config"
}

change() {
    case $(( $1 / change_every % 2 )) in
        0) cp "$work/first.toml" "$config" ;;
        1) cp "$work/second.toml" "$config" ;;
    esac
    issue_certificate
    if RUNTIME_DIRECTORY=$work/state 3lisx reload > /dev/null 2>&1; then
        echo "$1 changed" >> "$results/changes.log"
    else
        echo "$1 reload failed" >> "$results/changes.log"
    fi
}

# Requests per second, p99 in milliseconds and failed requests of one oha result.
summarize() {
    python3 -c '
import json, sys
d = json.load(open(sys.argv[1]))
answered = sum(d["statusCodeDistribution"].values())
ok = d["statusCodeDistribution"].get("200", 0)
errors = sum(n for e, n in d["errorDistribution"].items() if e != "aborted due to deadline")
rate = d["summary"]["requestsPerSec"]
p99 = d["latencyPercentiles"]["p99"] * 1000
print("%.0f,%.1f,%d" % (rate, p99, answered - ok + errors))
' "$1"
}

# Resident memory in KiB, open files and threads of a process.
usage() {
    memory=$(awk '/^VmRSS/ { print $2 }' "/proc/$1/status")
    threads=$(awk '/^Threads/ { print $2 }' "/proc/$1/status")
    echo "$memory,$(ls "/proc/$1/fd" | wc -l),$threads"
}

prepare
write_configurations
mkdir -p "$results"
refuse_used_ports
backend=$(start backend "$backend_cpus")
server=
trap 'stop "$backend"; [ -z "$server" ] || stop "$server"' EXIT
wait_for http://127.0.0.1:9000/
server=$(start 3lisx "$server_cpus")
wait_for https://localhost:8443/proxy/1k

end=$(( $(date +%s) + minutes * 60 ))
round=0
echo "round,path,requests_per_second,p99_ms,failed,memory_kib,open_files,threads" \
    > "$results/soak.csv"
while [ "$(date +%s)" -lt "$end" ]; do
    round=$((round + 1))
    case $((round % 2)) in
        0) path=/static/1k.bin ;;
        1) path=/proxy/1k ;;
    esac
    # Changes happen in the middle of a round, under load.
    if [ $((round % change_every)) = 0 ]; then
        (sleep $((interval / 2)) && change "$round") &
    fi
    taskset -c "$load_cpus" oha -z "${interval}s" -q "$rate" -c 32 --no-tui \
        --output-format json --cacert "$work/ca.pem" "https://localhost:8443$path" \
        > "$work/round.json"
    wait
    echo "$round,$path,$(summarize "$work/round.json"),$(usage "$server")" >> "$results/soak.csv"
done
cp "$work/logs/3lisx.log" "$results/errors.log"
