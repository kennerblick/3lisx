#!/bin/bash
# Tests an image with as few rights as possible.
# Usage: packaging/test/container.sh <image>
cd "$(dirname "$0")"
. ./common.sh

image=$1
name=3lisx-test
admin=$name-admin
socket=$name-run
site=$(mktemp -d)
config=$(mktemp -d)
create_site
sed -e 's|127.0.0.1:9443|0.0.0.0:9443|' -e 's|127.0.0.1:443|0.0.0.0:443|' config.toml \
    > "$config/config.toml"
chmod -R a+rX "$site" "$config"
# The management replaces the file there.
chmod a+w "$config"
finish() {
    [ $? = 0 ] || for container in "$name" "$admin"; do docker logs "$container" || true; done
    docker rm --force --volumes "$name" "$admin" > /dev/null
    docker volume rm --force "$socket" > /dev/null
}
trap finish EXIT

start() {
    docker run --detach --read-only --cap-drop ALL --security-opt no-new-privileges \
        --ulimit core=0 --volume "$socket:/run/3lisx" "$@"
}
start --name "$name" \
    --volume "$config:/etc/3lisx:ro" --volume "$site:/srv/3lisx-test:ro" \
    --publish 127.0.0.1:8080:80 "$image"
eventually answers / 200 8080

expect "link leading outside" 404 "$(status /passwd 8080)"
process=$(docker inspect --format '{{.State.Pid}}' "$name")
expect "user" 65532 "$(stat --format %u "/proc/$process")"
if docker exec "$name" sh -c true 2> /dev/null; then
    expect "shell" missing present
fi

cp "$config/config.toml" "$config/first.toml"
sed 's|path = "/"|path = "/new"|' "$config/first.toml" > "$config/config.toml"
docker exec "$name" 3lisx reload
eventually answers / 404 8080

expect "history" 2 "$(docker exec "$name" 3lisx history | wc -l)"

start --name "$admin" --user 65533:65533 --volume "$config:/etc/3lisx" \
    --publish 127.0.0.1:9443:9443 \
    "$image" admin /etc/3lisx/config.toml
expect "volume for the state" 1 \
    "$(docker inspect --format '{{json .Mounts}}' "$admin" | grep -c /var/lib/3lisx-admin)"
token=$(docker exec "$admin" 3lisx token create test administrator 1)
api=https://127.0.0.1:9443/api/v1
ask() {
    curl --silent --fail --cacert "$config/management.pem" \
        --header "Authorization: Bearer $token" "$@"
}
base() {
    ask --include "$api/config" | tr -d '\r' | sed -n 's/^etag: //p'
}
certificate() {
    docker cp "$admin:/var/lib/3lisx-admin/certificate.pem" "$config/management.pem"
}
eventually certificate
eventually ask "$api/status"

ask --output "$config/page.html" https://127.0.0.1:9443/
expect "GUI" 1 "$(grep -c /app.js "$config/page.html")"

second=$(base)
ask --request PUT --header "If-Match: $second" --data-binary "@$config/first.toml" "$api/config"
expect "change with the API" 200 "$(status / 8080)"
expect "change in the file" "" "$(diff "$config/first.toml" "$config/config.toml")"
ask --request POST --header "If-Match: $(base)" \
    "$api/config/versions/$(tr -d '"' <<< "$second")/activate"
expect "return to a version" 404 "$(status / 8080)"
expect "history with the API" 4 "$(docker exec "$name" 3lisx history | wc -l)"

for container in "$name" "$admin"; do
    process=$(docker inspect --format '{{.State.Pid}}' "$container")
    expect "rights of $container" 0000000000000000 \
        "$(awk '/^CapEff/ {print $2}' "/proc/$process/status")"
done
expect "user of the management" 65533 "$(stat --format %u "/proc/$process")"
if docker exec --user 65534:65534 "$admin" 3lisx status; then
    expect "other users at the control socket" "an error" "success"
fi

docker stop "$name" "$admin" > /dev/null
for container in "$name" "$admin"; do
    expect "end of $container" 0 "$(docker inspect --format '{{.State.ExitCode}}' "$container")"
done
