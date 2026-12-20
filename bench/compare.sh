#!/bin/sh
# Compares builds of 3lisx with each other, see docs/PERFORMANCE.md. They take turns, and
# every second round in reverse, so that a processor that gets warm slows down all of them.
# Usage, from the root of the repository:
#   bench/compare.sh <directory for the results> <name>=<executable>[=<configuration>]...
set -eu

results=$1
shift
. bench/common.sh
duration=${DURATION:-15s}
rounds=${ROUNDS:-4}
connections=${CONNECTIONS:-64}

# Processor time of the server so far, in hundredths of a second.
processor_time() {
    awk '{ print $14 + $15 }' "/proc/$group/stat"
}

measure() {
    scenario=$1 url=$2
    shift 2
    before=$(processor_time)
    taskset -c "$load_cpus" oha -z "$duration" -c "$connections" --no-tui \
        --output-format json --cacert "$work/ca.pem" "$@" "$url" \
        > "$results/raw/$name-$scenario-$round.json"
    echo "$name-$scenario-$round $(($(processor_time) - before))" >> "$results/processor.txt"
}

prepare
mkdir -p "$results/raw" "$work/bin"
# About 100 KiB that can be compressed as well as a usual style sheet.
cat docs/*.md | head -c 102400 > "$work/www/static/text.css"
head -c 10485760 /dev/urandom > "$work/www/static/10m.bin"
backend=$(start backend "$backend_cpus")
group=
trap 'stop "$backend"; [ -z "$group" ] || stop "$group"' EXIT
wait_for http://127.0.0.1:9000/
PATH=$work/bin:$PATH
reverse=
for build in "$@"; do reverse="$build $reverse"; done
for round in $(seq "$rounds"); do
    order=$*
    [ $((round % 2)) = 1 ] || order=$reverse
    for build in $order; do
        name=${build%%=*} rest=${build#*=}
        executable=${rest%%=*}
        config=$servers/3lisx.toml
        [ "$executable" = "$rest" ] || config=${rest#*=}
        ln -sf "$executable" "$work/bin/3lisx"
        refuse_used_ports
        group=$(start 3lisx "$server_cpus")
        wait_for https://localhost:8443/proxy/1k
        measure static-http http://localhost:8080/static/1k.bin
        measure static-https https://localhost:8443/static/1k.bin
        measure proxy-http http://localhost:8080/proxy/1k
        measure proxy-https https://localhost:8443/proxy/1k
        measure proxy-https-new https://localhost:8443/proxy/1k --disable-keepalive
        measure text-br http://localhost:8080/static/text.css -H "Accept-Encoding: br"
        measure cached http://localhost:8080/cached/1k -H "Host: cached.localhost"
        measure large-https https://localhost:8443/static/10m.bin
        measure large-http2 https://localhost:8443/static/10m.bin --http2
        echo "$name $round $(awk '/^VmRSS/ { print $2 }' "/proc/$group/status")" \
            >> "$results/memory.txt"
        stop "$group"
        group=
    done
done
