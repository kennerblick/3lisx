#!/bin/bash
# Protects a site with a real Authelia, logs in and tries to get around it. Needs curl,
# openssl, python3 and the free ports 18080, 18443 and 19091, but no rights.
# Usage: packaging/test/login.sh <3lisx> <authelia>
server=$(realpath "$1")
authelia=$(realpath "$2")
cd "$(dirname "$0")"
. ./common.sh

work=$(mktemp -d)
trap 'result=$?
    [ $result = 0 ] || tail -n 30 "$work"/*.log
    kill $(jobs -p) 2>/dev/null || true
    wait
    rm -r "$work"
    exit $result' EXIT
cd "$work"

openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-384 -nodes -days 2 \
    -subj /CN=test.example -addext "subjectAltName=DNS:*.test.example" \
    -addext basicConstraints=critical,CA:FALSE -out chain.pem -keyout key.pem 2>/dev/null
chmod 600 key.pem

# Sends back the headers that it gets.
cat > backend.py <<'BACKEND'
from http.server import BaseHTTPRequestHandler, HTTPServer

class Echo(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(str(self.headers).encode())

HTTPServer(("127.0.0.1", 18080), Echo).serve_forever()
BACKEND
python3 backend.py 2> backend.log &

password=$(openssl rand -hex 16)
digest=$("$authelia" crypto hash generate argon2 --password "$password" | sed 's/^Digest: //')
cat > users.yml <<USERS
users:
  kim:
    displayname: Kim
    password: '$digest'
    email: kim@test.example
    groups: [staff]
USERS
cat > authelia.yml <<CONFIG
server:
  address: tcp://127.0.0.1:19091/
identity_validation:
  reset_password:
    jwt_secret: $(openssl rand -hex 32)
authentication_backend:
  file:
    path: $work/users.yml
access_control:
  default_policy: deny
  rules:
    - domain: app.test.example
      resources: ['^/forbidden']
      policy: deny
    - domain: app.test.example
      policy: one_factor
session:
  secret: $(openssl rand -hex 32)
  cookies:
    - domain: test.example
      authelia_url: https://auth.test.example:18443
storage:
  encryption_key: $(openssl rand -hex 32)
  local:
    path: $work/authelia.db
notifier:
  filesystem:
    filename: $work/mails
ntp:
  disable_startup_check: true
CONFIG
"$authelia" --config authelia.yml > authelia.log 2>&1 &
login=$!

cat > config.toml <<CONFIG
version = 1

[[listener]]
name = "https"
address = "127.0.0.1:18443"
protocol = "https"

[[certificate]]
name = "test"
chain = "$work/chain.pem"
key = "$work/key.pem"

[[upstream]]
name = "authelia"
servers = ["http://127.0.0.1:19091"]

[[upstream]]
name = "app"
servers = ["http://127.0.0.1:18080"]

[[login]]
name = "authelia"
upstream = "authelia"
path = "/api/authz/auth-request"
headers = ["Remote-User", "Remote-Groups", "Remote-Name", "Remote-Email"]
redirect = "https://auth.test.example:18443/?rd={url}"

# Authelia has another address for the same question, which answers with a redirect.
[[login]]
name = "forward"
upstream = "authelia"
path = "/api/authz/forward-auth"
redirect = "https://auth.test.example:18443/"

[[site]]
hosts = ["auth.test.example"]
listeners = ["https"]
certificate = "test"

[[site.route]]
path = "/"
upstream = "authelia"

[[site]]
hosts = ["app.test.example"]
listeners = ["https"]
certificate = "test"
login = "authelia"

[[site.route]]
path = "/"
upstream = "app"

[[site.route]]
path = "/public"
public = true
upstream = "app"

[[site.route]]
path = "/forward"
login = "forward"
upstream = "app"
CONFIG
"$server" check config.toml
STATE_DIRECTORY=$work RUNTIME_DIRECTORY=$work "$server" run config.toml > 3lisx.log &

ask() {
    curl --silent --max-time 10 --cacert chain.pem --cookie cookies --cookie-jar cookies \
        --resolve "*:18443:127.0.0.1" --header "Accept: text/html" "$@"
}
code() { ask --output /dev/null --write-out '%{http_code}' "$@" || true; }
app=https://app.test.example:18443
auth=https://auth.test.example:18443
is_ready() { [ "$(code "$auth/api/health")" = 200 ]; }
eventually is_ready

target=$(ask --output /dev/null --write-out '%{http_code} %{redirect_url}' "$app/x?a=b")
expect "redirect to the login" "303 $auth/?rd=https%3A%2F%2Fapp.test.example%3A18443%2Fx%3Fa%3Db" "$target"
expect "redirect from the other address" 303 "$(code "$app/forward")"
expect "public route" 200 "$(code "$app/public")"
expect "forged name on a public route" 0 \
    "$(ask --header "Remote-User: root" --header "Remote_User: root" "$app/public" | grep -c root || true)"
for path in /public/../x /public%2f..%2fx "/public;/../x" /public%252f..%252fx; do
    expect "way out of the public route, $path" 400 "$(code --path-as-is "$app$path")"
done

firstfactor() {
    code --header "Content-Type: application/json" \
        --data "{\"username\":\"kim\",\"password\":\"$1\",\"keepMeLoggedIn\":false}" \
        "$auth/api/firstfactor"
}
expect "wrong password" 401 "$(firstfactor wrong)"
expect "still locked out" 303 "$(code "$app/")"
expect "right password" 200 "$(firstfactor "$password")"

page=$(ask --header "Remote-User: root" --header "Remote_Groups: root" "$app/")
expect "name for the backend" "remote-user: kim" "$(grep -i '^remote.user' <<< "$page" | tr -d '\r')"
expect "groups for the backend" "remote-groups: staff" "$(grep -i '^remote.groups' <<< "$page" | tr -d '\r')"
expect "nothing forged" 0 "$(grep -c root <<< "$page" || true)"
expect "the other address" 200 "$(code "$app/forward")"
for path in /forbidden //forbidden /%66orbidden "/forbidden?a=b"; do
    expect "what Authelia forbids, $path" 403 "$(code --path-as-is "$app$path")"
done

kill "$login"
is_gone() { [ "$(code "$app/")" = 502 ]; }
eventually is_gone
echo "ok: nobody passes without Authelia"
expect "public route without Authelia" 200 "$(code "$app/public")"
