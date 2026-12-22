# Management API

Shows, checks and activates configurations over HTTPS. This page explains the first steps.
[`openapi.json`](../crates/admin/src/openapi.json) describes every path, role, answer and
error. `GET /api/v1/openapi.json` returns the document that belongs to the installed
version, and many tools generate a client from it.

[Enable the API](INSTALLATION.md#management-api) first. The examples use `curl` and `jq`:

```console
read -rs TOKEN     # paste the token, it is not shown
api() {
  curl --silent --show-error --cacert management.pem \
    --header @<(echo "Authorization: Bearer $TOKEN") "$@"
}
URL=https://127.0.0.1:9443/api/v1
```

That way, the token appears neither in the history of the shell nor in the list of processes.

## Roles

Each role may do everything that the ones before it may do.

| Role | May |
| --- | --- |
| `read-only` | See the state, the configuration and its versions, check the text of a configuration |
| `operator` | Empty the cache, start [security checks](SECURITY.md#security-checks-for-users) of sites |
| `administrator` | Activate configurations, check them with their files and certificates, read the audit log |

An administrator can let the server deliver every file that it can read, also private keys. Give
this role only to people and programs that may do that
([ADR-0041](DECISIONS.md#adr-0041-only-administrators-activate)).

## Log in with a password

Programs use tokens. Browsers log in as a [user](COMMANDS.md#management-api) and get a
cookie. With `curl`, this looks as follows:

```console
ORIGIN="Origin: https://127.0.0.1:9443"
session() {
  curl --silent --show-error --cacert management.pem \
    --cookie cookies --cookie-jar cookies --header "$ORIGIN" "$@"
}
read -r NAME; read -rs PASSWORD
jq --null-input --arg name "$NAME" --arg password "$PASSWORD" '$ARGS.named' |
  session --data-binary @- $URL/session
```

```json
{"name":"kim","role":"administrator"}
```

Every request that changes something needs the header `Origin` with the address of the
management. Browsers add it by themselves. `DELETE /session` logs out.

`PUT /session/password` with `{"current": "…", "new": "…"}` changes the password and ends
all sessions of the user. It has at least 12 characters and at most 1000 bytes. With a second factor,
it also needs `"code"`.

`GET /sessions` lists where you are logged in, with the address, the start and the last use.
`DELETE /sessions/{id}` ends one of these sessions. A user has at most 20, a new one ends those that were not
used for the longest time.

After five failed attempts, the answer is 429 for 15 minutes. From the same machine, and for the same
user from anywhere, the answer takes longer instead, up to 30 seconds.

### Second factor

If the user has a second factor, the login also needs `"code"`. Without it, the answer is
401 with `"reason": "code-missing"`. A code from the app and a recovery code work once each.

| Request to `/session/second-factor` | Purpose |
| --- | --- |
| `GET` | Whether it is active and how many recovery codes are left |
| `POST` | Propose a secret, change nothing |
| `PUT` with `{"password": "…", "secret": "…", "code": "…"}` | Add it, end the other sessions and get the recovery codes |
| `POST …/remove` with `{"password": "…", "code": "…"}` | Remove it and end the other sessions |

## Change the configuration

Activating needs the role `administrator`. The other requests also work with `read-only`.

```console
api --dump-header headers --output config.toml $URL/config
BASE=$(grep -i '^etag:' headers | cut -d' ' -f2 | tr -d '\r')
```

Edit `config.toml`, then check it. This changes nothing on the server:

```console
api --data-binary @config.toml $URL/config/check
```

```json
{"files_checked":true,"problems":[],"valid":true}
```

`files_checked` is false without the role `administrator`. Then a missing file or an unsuitable
certificate is only found when an administrator checks or activates the configuration. Each
account gets 30 checks in a minute, further ones lead to status 429.

Activate it:

```console
api --request PUT --header "If-Match: $BASE" --data-binary @config.toml \
  "$URL/config?comment=New%20backend"
```

`If-Match` protects the changes of others. If somebody else has activated a configuration
in the meantime, the answer is 412 and nothing changes: read the configuration again and
repeat your change. The answer 409 means that somebody has edited the file on the server
without activating it.

## Change a single site

Sites with a `name` in the configuration can be read and changed on their own, as JSON with
the same names as in the file:

```toml
[[site]]
name = "shop"
hosts = ["shop.example.com"]
```

```console
api --dump-header headers $URL/sites/shop > shop.json
BASE=$(grep -i '^etag:' headers | cut -d' ' -f2 | tr -d '\r')
jq '.hosts += ["www.shop.example.com"]' shop.json |
  api --request PUT --header "If-Match: $BASE" --data-binary @- $URL/sites/shop
```

`PUT` replaces the whole site, or adds it if the name is new. `DELETE` removes it. Both
create a new version of the configuration, with the same checks. The rest of the file stays
as it is, including comments. `GET /sites` also lists sites without a name.

## Change several parts at once

A new site often needs a backend and a certificate as well. `POST /config/edit` shows the
configuration after such a change, together with the result of the check. It activates
nothing:

```console
cat > edit.json <<'END'
{
  "upstream": { "shop": { "servers": ["http://localhost:8080"] } },
  "certificate": { "shop": { "acme": true } },
  "site": {
    "shop": {
      "hosts": ["shop.example.com"],
      "listeners": ["https"],
      "certificate": "shop",
      "route": [{ "path": "/", "upstream": "shop" }]
    }
  }
}
END
api --dump-header headers --data-binary @edit.json $URL/config/edit > edited.json
jq '.valid, .problems' edited.json
jq --join-output .configuration edited.json > config.toml
```

`null` instead of a content removes a part. At most 100 parts change at once. Compare the result with the active configuration
and activate it as described [above](#change-the-configuration), with the `ETag` of this
answer as `BASE`.

`GET /listeners`, `/certificates`, `/upstreams` and `/logins` show which parts exist.

Read the `problems` even if `valid` is true. Among them are warnings about routes that would
lose their [login](ARCHITECTURE.md#login).

## Return to an earlier version

```console
api $URL/config/versions | jq --raw-output '.[] | [.time, .version[:12], .user, .comment] | @tsv'
api --request POST --header "If-Match: $BASE" $URL/config/versions/<version>/activate
```

The beginning of a version is enough. `BASE` must be the `ETag` of the active
configuration, so read it again after each change.

## See who changed what

Needs the role `administrator`:

```console
api $URL/audit
api "$URL/audit?before=<id>"
```

The first request returns the newest 100 entries. Use the `id` of the last one to get the
ones before.

## Errors

Every error is JSON as described in RFC 9457, with the type `application/problem+json`:

```json
{
  "title": "Unprocessable Entity",
  "status": 422,
  "detail": "the configuration has errors",
  "problems": [
    { "severity": "error", "at": "site[0].certificate", "message": "unknown certificate \"shop\"" }
  ]
}
```

Programs should decide by `status`. The texts are meant for people and may change.

## Compatibility

Below `/api/v1`, paths, fields and answers can be added but not removed or changed. Programs
should ignore fields that they do not know.
