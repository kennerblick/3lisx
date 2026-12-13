#!/bin/bash
# Tests an image with as few rights as possible.
# Usage: packaging/test/container.sh <image>
cd "$(dirname "$0")"
. ./common.sh

image=$1
name=3lisx-test
site=$(mktemp -d)
config=$(mktemp -d)
create_site
cp config.toml "$config/config.toml"
chmod -R a+rX "$site" "$config"
trap '[ $? = 0 ] || docker logs "$name"; docker rm --force --volumes "$name" > /dev/null' EXIT

docker run --detach --name "$name" \
    --read-only --cap-drop ALL --security-opt no-new-privileges \
    --tmpfs /run/3lisx:uid=65532,mode=0700 \
    --volume "$config:/etc/3lisx:ro" --volume "$site:/srv/3lisx-test:ro" \
    --publish 127.0.0.1:8080:80 "$image"
eventually answers / 200 8080

expect "link leading outside" 404 "$(status /passwd 8080)"
process=$(docker inspect --format '{{.State.Pid}}' "$name")
expect "user" 65532 "$(stat --format %u "/proc/$process")"
if docker exec "$name" sh -c true 2> /dev/null; then
    expect "shell" missing present
fi

sed 's|path = "/"|path = "/new"|' config.toml > "$config/config.toml"
docker exec "$name" 3lisx reload
eventually answers / 404 8080

expect "history" 2 "$(docker exec "$name" 3lisx history | wc -l)"

docker stop "$name" > /dev/null
expect "end" 0 "$(docker inspect --format '{{.State.ExitCode}}' "$name")"
