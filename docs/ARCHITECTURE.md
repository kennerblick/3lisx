# Architecture

This describes the target. Today the core process can check a configuration, serve
it, replace it without interruption, forward requests and answer on the control socket.
The management process can show, check and activate configurations. The reasons behind the choices are in [DECISIONS.md](DECISIONS.md).

## Overview

```mermaid
flowchart LR
    client[Clients] -->|HTTP, HTTPS| core
    core -->|HTTP, HTTPS| backend[Backends]
    admin[Browser, API clients] -->|HTTPS, separate address| mgmt
    cli[CLI] --> sock
    mgmt --> sock[Unix socket]
    sock --> core
    subgraph host[Server]
        core[Core process<br>3lisx run]
        mgmt[Management process<br>3lisx admin]
        core --- files[(Configuration versions,<br>certificates)]
        mgmt --- db[(SQLite: users, sessions,<br>tokens, audit log)]
    end
```

**Core process.** Accepts connections, terminates TLS, routes requests, checks
backends, obtains certificates. It runs without the management process and has
no database.

**Management process.** Serves the REST API and the GUI. It runs as a different
system user, cannot read private keys and is never part of request handling. If
it crashes or is compromised, traffic keeps flowing and keys stay protected.

**Unix socket.** The only way into the core: status, check, reload, activate. The core
validates every configuration itself and does not trust its callers. File permissions
decide who may connect. See [Control socket](#control-socket).

Both processes come from the same executable. `3lisx-migrate` is a second one: a tool for
administrators that moves websites from other web servers. The server contains none of its code.

## Modules

| Area | Location | Status |
| --- | --- | --- |
| Configuration model and validation | `crates/config` | exists |
| Command line | `crates/cli` | exists, see [`COMMANDS.md`](COMMANDS.md) |
| TLS policy and certificate checks | `crates/tls` | exists |
| HTTP server, proxy, routing, backends | `crates/proxy` | forwarding, WebSocket, failover, static files, redirects and metrics exist |
| Automatic certificates (ACME) | `crates/certs` | exists |
| Control socket, client side | `crates/control` | exists |
| Management API, users, audit log | `crates/admin` | status, configuration, sites, users and tokens exist |
| Web GUI (TypeScript, React) | `web/` | login, state, sites, certificates, history, password and second factor exist |
| Security checks | `crates/scan` | exists |
| Importers | `crates/import` | NGINX, Traefik, Caddy, Apache and HAProxy, see [`MIGRATION.md`](MIGRATION.md) |
| Survey of a running website | `crates/survey` | exists, part of `3lisx-migrate` ([ADR-0035](DECISIONS.md#adr-0035-moving-to-3lisx)) |
| Migration assistant with switch and undo | `crates/migrate` | `3lisx-migrate`, exists, systemd only |
| Installer for one line | `packaging/release/get.sh` | exists, Debian and Ubuntu, from the first release |

A crate is created together with its first working code, not in advance.
Dependencies point one way: everything may use `config`, `config` uses none of
the others. `certs` uses `proxy` to answer challenges, not the other way round. Metrics belong to the module that produces them.

Repository layout:

```text
crates/      Rust workspace, one directory per module
docs/        documentation
fuzz/        fuzz targets, separate because they need nightly Rust
examples/    configurations that tests verify
.github/     CI
packaging/   systemd unit, Dockerfile and their tests
web/         GUI
```

## Data model

The configuration is a TOML file with a schema version. The types are in
[`crates/config/src/model.rs`](../crates/config/src/model.rs), a full example is
[`examples/reverse-proxy.toml`](../examples/reverse-proxy.toml).

```mermaid
erDiagram
    SITE }|--|{ LISTENER : "is served on"
    SITE }o--o| CERTIFICATE : uses
    SITE ||--|{ ROUTE : has
    ROUTE }o--o| UPSTREAM : "forwards to"
    ROUTE }o--o| LOGIN : "is protected by"
    LOGIN }o--|| UPSTREAM : asks
    UPSTREAM ||--|{ SERVER : contains
```

| Object | Meaning |
| --- | --- |
| Listener | Address, protocol and TLS profile |
| Health | Optional address of the health endpoint |
| Limits | Connections per client, for all sites together |
| ACME | Certificate authority for automatic certificates and the agreement to its terms |
| Certificate | Paths of the certificate chain and private key, or `acme = true` |
| Upstream | A named group of backend servers with an optional check |
| Login | A server that decides whether a request [may pass](#login) |
| Site | Host names on one or more listeners. An optional unique `name` lets the [API](#api) address it, an optional `limit` slows down [greedy clients](#limits), `max_body_mib` is the size of the largest upload, `compress_backend` [compresses answers of backends](#compressed-answers-of-backends), `cache` [keeps them](#cache), `headers` change its [responses](#headers-for-browsers), `log_query = false` keeps queries out of the [logs](#logs) |
| Log | Where requests are [logged](#logs), and in which format |
| Route | Path prefix, optionally for [a single path or an ending](#single-paths-and-endings), also for [scripts](#php), with exactly one action: `upstream`, `root` or `redirect`. An optional `login` [protects](#login) it |

Rules for requests:

- Exact host names win over wildcards. `*.example.com` covers one label, as in
  certificates.
- There is no implicit default site. A request for an unknown host gets status
  421 and reveals no other site. The same happens if the host differs from the TLS
  server name.
- The requested host must be a plain name or IP address with an optional port.
  Anything else, or two different hosts, is refused with status 400.
- A port in the host must be the one of the listener or the usual one, 443 for HTTPS and 80 for
  HTTP, otherwise the request gets status 421. Backends get the usual one without its number
  ([ADR-0051](DECISIONS.md#adr-0051-port-in-the-host)). A proxy in front of 3lisx that listens on an
  unusual port itself has to pass on the name without it, for NGINX with `proxy_set_header Host $host;`.
- The longest path prefix wins, and only whole segments match: `/app` matches
  `/app/x` but not `/apple`. The order in the file does not matter.
- Routes are compared with the decoded path without repeated slashes, the backend
  receives the original. Paths with `..` segments are refused with status 400.
- Some backends take an encoded slash (`%2f`), a backslash (`\`, `%5c`) or a semicolon (`;`,
  `%3b`) for a separator, or decode a path twice (`%252f`). They could find another route than
  3lisx, so routes with an `upstream` refuse such paths with status 400, also for WebSocket
  ([ADR-0036](DECISIONS.md#adr-0036-login)). Queries may contain all of this.
- A redirect is temporary (status 307), so that browsers do not keep a mistake.
  `{host}` and `{uri}` in its target stand for the requested host and the path
  with query.
- The servers of an upstream are used in turn, [failed ones are skipped](#failed-backends).
- HTTPS backends need TLS 1.3 and a certificate that the system trusts.
- IPv6 listeners are bound IPv6-only. `[::]:443` and `0.0.0.0:443` are two
  listeners.

### Single paths and endings

```toml
[[site.route]]
path = "/"
root = "/var/www/example.com"

[[site.route]]         # every PHP script
path = "/"
ending = ".php"
upstream = "scripts"

[[site.route]]         # except for this one
path = "/old/index.php"
exact = true
redirect = "https://example.com/new/"
```

- `exact = true` means only this path. `/old/index.php/x` and `/old/index.php/` belong to
  another route.
- `ending = ".php"` means all paths at or below `path` in which a segment ends like this, in
  upper or lower case. `/a.php/b` belongs to it, because PHP would run `/a.php`. If a path has
  several endings with a route, the first one counts.
- The longest `path` wins. With the same `path`, `exact` wins over `ending`, and `ending`
  over a route without either. An ending for `/` therefore never leads around the login of
  `/admin/`. The check warns about paths that an ending does not reach for this reason. If it
  should, add a route with this path and the ending.

The reasons are in [ADR-0038](DECISIONS.md#adr-0038-exact-paths-and-endings-in-routes).

### PHP

```toml
[[upstream]]
name = "php"
servers = ["fastcgi:///run/php/php8.4-fpm.sock"]   # or "fastcgi://127.0.0.1:9000"

[[site.route]]
path = "/"
root = "/var/www/html"
index = ["index.html", "index.php"]                # default: ["index.html"]

[[site.route]]
path = "/"
ending = ".php"
upstream = "php"
script_root = "/var/www/html"
```

- 3lisx and PHP must see the scripts under the same path, also in containers.
- The service needs the right to use the socket. In the pool of php-fpm, set
  `listen.acl_users = www-data,elisx`. Keep `listen.owner` and `listen.group`, which are
  ignored then, for the case that you remove it. Do not add the user `elisx` to the group
  `www-data`, that would give it more than the socket.
- A socket in a directory where everybody can create files, such as `/tmp`, is only used if its server was
  started by root or the user of 3lisx. Otherwise another user could have put it there.
- With `fastcgi://host:port`, everybody who reaches the port can run code in PHP, and nothing is
  encrypted. Only use it for addresses of this machine or a network of containers.
- Only a regular file below `script_root` runs, and only if the path ends with it. For
  `/a.php/b` (`PATH_INFO`) and `/picture.jpg/x.php`, the answer is 404 without asking PHP. Links
  work as for [static files](#static-files).
- `index` lists the files that stand for a directory. A program in this list needs a route that
  runs it, with the same login. If a directory has no such route, the answer is 404.
- Uploads need a `Content-Length`, otherwise the answer is 411. Browsers always send it.
- Error messages of PHP appear in the log as `script message`, at most 1 KiB for each request. A script
  that sends more than 16 MiB of them is ended, with status 502 if the answer has not begun.
- Broken answers give status 502, also if PHP stops a script. Each request uses a connection of
  its own. The limits for time are those of other [backends](#limits).
- Not possible are `PATH_INFO`, own parameters (`fastcgi_param`), checks of the servers, and a
  script that answers for all missing files, as WordPress needs it for readable addresses.

The reasons are in [ADR-0039](DECISIONS.md#adr-0039-fastcgi).

### Compressed answers of backends

```toml
[[site]]
compress_backend = true
```

Text answers of backends are then compressed with Brotli or gzip while they arrive, if the
browser accepts it ([ADR-0031](DECISIONS.md#adr-0031-compression)). Not compressed are
answers with another status than 200, parts, answers that are compressed already, smaller
than 1 KiB, marked with `Cache-Control: no-transform`, and events (`text/event-stream`). Answers
for one visitor are not compressed either: with `private`, `no-store` or `Set-Cookie`, or behind a
[login](#login). An `ETag` becomes weak, because the bytes differ. The compressed data is sent when the
backend pauses, at most every 100 ms, so a page that is built while it is sent still arrives early
([ADR-0057](DECISIONS.md#adr-0057-limits-for-processors-and-operators)).

It is off by default: an answer that contains a secret, such as a token, together with text
that a visitor sent, can reveal the secret through its compressed size (BREACH). Only switch
it on if the backend protects its secrets, for example with a new token for each answer.

### Cache

```toml
[[site]]
cache = true
```

Answers of backends are then kept in memory and given again while they are fresh
([ADR-0032](DECISIONS.md#adr-0032-cache)). The backend decides with its headers, by the
rules of a shared cache:

- Kept are answers to `GET` with `Cache-Control: max-age`, `s-maxage` or `Expires`, up to
  1 MiB. Not kept are answers with `private`, `no-store`, `no-cache`, `Set-Cookie`, or a
  `Vary` other than `Accept-Encoding`.
- Requests with `Authorization`, `Cookie`, `Range`, `Upgrade` or a body always go to the backend
  and are not kept. A request with `Cache-Control: no-cache` goes to the backend too.
- `HEAD` is answered from a kept `GET`. A kept answer has an `Age` header.
- All sites share 64 MiB, which includes the headers. When it is full, those answers go first that
  nobody has asked for the longest ([ADR-0044](DECISIONS.md#adr-0044-memory-and-order-of-the-cache)).
- When many visitors ask for the same page at once, one request goes to the backend. The others wait
  for its answer, but no longer than 2 seconds.
- A reload, every other new configuration and `3lisx cache clear` empty it.
- Requests with more than 8 KiB of address and `Accept-Encoding` do not use it.

Check the backend before: a personal page with `Cache-Control: max-age=60` and without
`private` would reach other visitors. The log shows `"cache": "hit"` or `"miss"`.

### Login

3lisx can ask another server for every request whether it may pass
([ADR-0036](DECISIONS.md#adr-0036-login)). A complete example for Authelia is
[`examples/login.toml`](../examples/login.toml):

```toml
[[login]]
name = "authelia"
upstream = "authelia"
path = "/api/authz/auth-request"
timeout_seconds = 5  # the default, at most 30
headers = ["Remote-User", "Remote-Groups", "Remote-Name", "Remote-Email"]
redirect = "https://auth.example.com/?rd={url}"

[[site.route]]
path = "/statistics"
login = "authelia"
upstream = "app"
```

`login` in a route protects this route. `login` in a `[[site]]` protects all routes that have
none of their own, and `public = true` opens a single one of them.

3lisx sends the login server a `GET` request with the headers of the visitor, but without the
body. It adds `X-Forwarded-Method`, `-Proto`, `-Host`, `-Uri` and `-For` as well as
`X-Original-Method`, `-URI` and `-URL`. Path and query have the same bytes as in the request to
the backend.

| Answer of the login server | What happens |
| --- | --- |
| 200 to 299 | The request passes. The backend gets the `headers` from the answer |
| 401, or a redirect | Not logged in: status 303 to `redirect`, where `{url}` is the requested address. Without `redirect`, status 401 |
| 403 | Status 403 |
| Anything else, or no connection | Status 502 |
| None within `timeout_seconds` | Status 503 |

- Nothing else of the answer is used. Its body, cookies and redirects do not reach visitors.
- Files, redirects and WebSocket are protected as well. An open WebSocket connection stays open
  after a logout.
- What clients send in the `headers` of any login is removed on every site, because a backend
  may be reachable through several. So are the [usual ones](#headers-for-backends), also without a
  login. `headers` cannot contain headers of the request itself, such as `Authorization`,
  `Content-Type` and `Set-Cookie`.
- Answers of protected routes are never kept in the [cache](#cache) and always get
  `Cache-Control: private`. `public` and `s-maxage` are removed, also if the site sets them.
- A path that differs from a protected one only in its spelling gets status 400 if its own route
  does not ask the same login: `/Admin`, `/admin./x`, `/admin%20/x`, or with another character that looks
  like a slash. Some backends read all of them as `/admin`
  ([ADR-0055](DECISIONS.md#adr-0055-what-backends-could-misread)). The check refuses two routes that
  only differ like this and have different logins.
- The questions do not count for the `limit` of a site, but for `max_requests` of the upstream
  with the login server ([Limits](#limits)). The wait counts for `timeout_seconds`.
- The check refuses a login on `http` listeners.

The login only helps if nobody can reach the backend without 3lisx: let it listen on
`127.0.0.1` or an internal network. The backend sees all cookies, also the one of the login.
Authelia must not be reachable by others who could send it `X-Forwarded-For`.

Set up the `[[login]]` in the configuration file. The GUI can choose it for sites and routes.
Both the GUI and the API warn before a route becomes open that needed a login until now, and
before an open route leads to a target that always needed one.

### Headers for backends

The backend receives the original `Host`, without the number of the usual port. `X-Forwarded-For`, `-Host` and `-Proto` are
set by 3lisx, and so is `X-Real-IP` with the same address as `X-Forwarded-For`. Values sent by
the client are dropped, with or without a login in the configuration:

- all other `X-Forwarded-*`, `Forwarded`, and addresses such as `X-Client-IP`, `True-Client-IP` and
  `CF-Connecting-IP`
- headers in which some backends look for another path or host: `X-Original-*`, `X-Rewrite-*`, `X-Host`
- names of users and certificates: `Remote-*`, `X-Remote-*`, `X-Auth-Request-*`, `X-Auth-User*`,
  `X-Authenticated-*`, `X-WebAuth-*`, `X-Authentik-*`, `X-SSL-Client-*`, `X-Client-Cert*` and those of some
  cloud services

Other spellings such as `Remote_User` and `Remote.User` count as the same. The complete list is in
[headers.rs](../crates/proxy/src/headers.rs). Scripts get no headers with other characters than letters,
digits and `-` in their names. If a backend knows users by another header, name it in the `headers` of a
login or let the backend ignore it. Fields after a body (trailers) do not reach backends.

If 3lisx runs behind another proxy, backends
therefore see the address of that proxy; trusted proxies will become configurable.

### Headers for browsers

A site can set headers in its responses
([ADR-0023](DECISIONS.md#adr-0023-headers-in-responses)):

```toml
[site.headers]
Strict-Transport-Security = "max-age=31536000"
X-Frame-Options = "DENY"
Server = ""
```

A value replaces the header of the backend, an empty one removes it. This applies to all
responses of the site, also to files, redirects and errors, but not to requests without a
known site and answers for certificate authorities. Headers that control the connection
or the length, and `Date`, are refused by the check.

Without an entry, 3lisx adds no security headers. Browsers remember
`Strict-Transport-Security` and refuse to open the site without HTTPS until `max-age` has
passed. Removing the entry does not change that, a value of `max-age=0` does after the
next visit. Try it with a short time first.

### Static files

```toml
[[site.route]]
path = "/static"
root = "/var/www/example.com"
```

- The whole requested path is appended to `root`, as in NGINX and Caddy. Here,
  `/static/a.css` is the file `/var/www/example.com/static/a.css`.
- A path that ends with `/` returns the `index.html` of the directory, or what `index` names.
  There is no listing. A directory without the slash is redirected.
- Only `GET` and `HEAD` are allowed, also for a single part of a file. Browsers can ask
  whether their copy is still current (`ETag`, `Last-Modified`).
- Names that begin with a dot are not served, for example `.git` or `.env`. The only
  exception is `/.well-known`.
- Symbolic links work if they are relative and stay below `root`. All others give status
  404. The operating system checks this while opening the file, so a link cannot be
  exchanged in between.
- A link gives no file another name: if it leads to a hidden file or the source code of a program, the
  answer is 404 as well. Directories at the top of `root` that begin with two dots are the exception, because
  Kubernetes delivers a ConfigMap through such links. A login belongs to the requested path, not to
  the file behind a link.
- Hard links cannot be told from the original. Whoever can create them below `root` can publish every file
  of the same file system that they may link to. Linux only allows it for own files or those they can read
  and write (`fs.protected_hardlinks = 1`, the default of the usual distributions).
- `root` itself may be a link and is opened for every request. A new release can therefore
  be activated by replacing the link, without a reload.
- Clients get status 404 for missing and forbidden files alike. The log contains the
  reason.
- Text files from 1 KiB to 4 MiB are sent compressed with Brotli or gzip, whichever the
  browser prefers ([ADR-0031](DECISIONS.md#adr-0031-compression)). A copy such as `a.css.br`
  or `a.css.gz` next to the file is sent instead, also for larger files, unless it is older
  than the file. Requests for a part of a file get it uncompressed.
- Each file is compressed once and kept in memory, up to 32 MiB for all, until it changes. While
  many files have to be compressed at once, some visitors get the original.

- The source code of programs is never delivered. Files get status 404 if a part of their name
  after a dot is `php` with or without a number, `phtml`, `pht`, `phar` or `phps`, for
  example `config.php~` and `config.php.bak`. The same applies to every `ending` that has a
  route without `root` in the site. With `ending = ".js"`, this includes `app.js.map`.
- It also applies to the ending of a single script (`exact` with `script_root`), and to the scripts of other
  sites if `root` and their `script_root` contain each other. A script `/app/run.py` means that no `.py` file
  of these directories is delivered. The check warns about this, and about scripts without an ending, which
  cannot be protected like this.

Everything else below `root` is public, including backups such as `settings.ini~`.

### Failed backends

- If no connection to a server is possible, the request goes to the next one, and the
  failed server is skipped for 10 seconds. Then a single request finds out whether it
  works again.
- Once there was a connection, a request is never sent to another server, whatever its
  method: it may already have had an effect. Requests that are on their way when a server
  fails therefore get status 502.
- If all servers have failed, they are tried anyway. An attempt is better than a certain
  error, and a server that returns is used at once.
- Error responses and slow answers do not count as failures, because they may concern a
  single request only. An optional check finds servers that accept connections but do not
  work:

```toml
[upstream.check]
path = "/health"
status = 200           # default
interval_seconds = 10  # default
```

A check is a `GET` request to every server with the address of the server as `Host`.
A server that does not answer with this status within 5 seconds is skipped until a check
succeeds. Every check uses a connection of its own and reads at most 64 KiB of the answer.
Changes are logged as `backend failed` and `backend works again`, with
the server and the reason. A reload starts with all servers in use.

### WebSocket

Works with every route to an `upstream` and needs no setting.

- The connection is only opened after the backend has agreed. Other protocols are never
  passed on.
- Messages are passed on unread.
- The backend has to check the `Origin` header. Otherwise, other websites can use the
  login of a visitor. 3lisx passes the header on unchanged.
- A connection without messages ends after 10 minutes. Most applications send a ping more
  often than that.
- A reload does not interrupt connections, they stay with their backend. They end at once when 3lisx
  stops or their address is closed, because they have no natural end to wait for. They also end
  when their site or route is gone, or when the route, its login or its upstream has changed.
- An open connection counts for the limit per client.
- The log has one line for the start of a connection, with status 101.

Browsers open WebSocket connections over HTTP/1.1. HTTP/2 also has a way (RFC 8441) that
3lisx does not offer.

### Automatic certificates

An example is [`automatic-certificate.toml`](../examples/automatic-certificate.toml),
the reasons are in [ADR-0011 to ADR-0013](DECISIONS.md#adr-0011-acme-library).

- A certificate is requested when none is stored, or when the stored one has expired, does not
  cover all hosts of its sites or does not fit the TLS profile. Until then, TLS handshakes for
  hosts without a usable certificate are refused
  ([ADR-0042](DECISIONS.md#adr-0042-certificates-in-force)).
- A new certificate only replaces the old one if it is valid now, covers all hosts and names no
  others, fits its key and the TLS profile, and its chain is in order and leads to a root of the
  authority. Otherwise, that counts as a failure.
- The roots are those of the system, or only those in the PEM file `roots` of `[acme]`, for the
  staging environment of Let's Encrypt, Pebble or an internal CA
  ([ADR-0058](DECISIONS.md#adr-0058-whom-automatic-certificates-must-come-from)). Others must not
  be able to change this file.
- It is renewed at the time that the authority suggests. Without a suggestion, after two
  thirds of its lifetime. In any case, before the last tenth of it. After a renewal in the first
  half of the lifetime, the next one waits for at least a third of the new lifetime.
- After a failure, the next attempt follows in 10 minutes, then at growing intervals of
  up to 6 hours. The current certificate stays in use. A reload starts an attempt at
  once. It does not interrupt an order that is running, unless the hosts, the TLS profile or the
  authority have changed.
- A new certificate is activated with the configuration in force, even if the file has
  been edited since. Edits still need a reload.
- The log contains `certificate obtained`, `certificates activated` and
  `certificate failed` with the reason. `advice failed` means that the authority could not be asked
  whether to renew early; the usual time still counts, and 3lisx asks again within 6 hours.
- The authority must reach this server on port 80 for every host. Other ways are not supported
  ([ADR-0043](DECISIONS.md#adr-0043-no-tls-alpn-01-for-now)).

Everything is stored below `/var/lib/3lisx/acme`, or the directory set as `storage`.
Directories and files must belong to the user that runs 3lisx, must not be links, and other users
must not have access. Otherwise, 3lisx refuses the configuration.

### Health endpoint

Off unless configured:

```toml
[health]
address = "127.0.0.1:9090"
```

`GET /health` on this address answers with status 200 and `ok` while the process
accepts connections. It stops answering as soon as a shutdown begins. It says
nothing about sites, backends or the version, and is not logged. Public listeners
treat `/health` like any other path. An address that other machines can reach is
allowed, because container platforms need it, but leads to a warning.

### Metrics

Off unless configured, because they contain the names of sites and backends:

```toml
[health]
address = "127.0.0.1:9090"
metrics = true
```

`GET /metrics` on this address returns the figures in the format of Prometheus:

| Metric | Labels | Meaning |
| --- | --- | --- |
| `elisx_requests_total` | listener, site, upstream, status | Finished requests; status is `2xx` to `5xx`, or `none` if the client left before |
| `elisx_request_duration_seconds` | listener, site | Histogram of the time until the response was sent completely |
| `elisx_response_body_bytes_total` | listener, site | Sent bodies |
| `elisx_cache_lookups_total` | listener, site, result | Requests on sites with a cache; result is `hit` or `miss` |
| `elisx_connections` | | Open connections |
| `elisx_connections_refused_total` | | Connections of clients that had too many |
| `elisx_limited_total` | limit | What another [limit](#limits) has ended, see the table there |
| `elisx_tls_handshakes_total` | version, group | Finished TLS handshakes. Groups with `MLKEM` in their name are protected against later decryption |
| `elisx_log_lines_lost_total` | | Lines that could not be written, or for which too many were waiting |
| `elisx_backend_up` | upstream, server | 1 if the server is used, 0 if it is skipped |
| `elisx_certificate_expiry_timestamp_seconds` | certificate | End of validity in Unix time |

- `site` is the first host of a site in the configuration. Requests for unknown hosts have
  an empty `site`. Clients can therefore never create new labels.
- Without a check, a failed backend stays at 0 until a request has reached it again.
- A missing certificate has no value. Alarms should also cover that case. An expired one that is
  not used keeps its value.
- Figures survive a reload and begin at 0 after a restart.

Useful alarms: `elisx_backend_up == 0`, and less than 14 days left of a certificate:
`elisx_certificate_expiry_timestamp_seconds - time() < 14 * 86400`.

### Logs

Without any setting, 3lisx writes JSON to its standard output, which systemd keeps in the
journal. Other programs may need files or other formats
([ADR-0037](DECISIONS.md#adr-0037-logs)):

```toml
[[log]]                                  # everything, for fail2ban
format = "combined"
file = "/var/log/3lisx/access.log"

[[log]]                                  # only one site
format = "combined"
file = "/var/log/3lisx/shop.access.log"
hosts = ["shop.example.com"]

[[log]]
format = "errors"
file = "/var/log/3lisx/error.log"
```

| Format | Content |
| --- | --- |
| `json` (default) | Every request with all fields, and failed TLS handshakes |
| `combined` | Every request, in the format of NGINX and Apache with that name |
| `errors` | Requests above a [limit](#limits) and failed TLS handshakes, like in the `error.log` of NGINX |

- Without `file`, a log goes to the standard output. Messages about 3lisx itself, such as the
  result of a reload, always go there as JSON.
- As soon as there is a `[[log]]`, requests only go where these entries say.
- `hosts` contains hosts as in the sites. Requests for unknown hosts and failed handshakes are
  only in logs without `hosts`.
- A file ends with `.log`, its directory exists, and no route delivers it to visitors. The
  service may write to `/var/log/3lisx`, where members of the group `adm` can read the files.
- A log must be a regular file of the user of the service, not a link or a pipe. Otherwise, the
  configuration is refused, or the old file stays in use after `SIGUSR1`. Rights beyond `640` are
  taken away when the file is opened.
- [`3lisx.logrotate`](../packaging/3lisx.logrotate) keeps 14 days. After files were renamed,
  `SIGUSR1` opens them again. `SIGHUP` and `3lisx reload` do so as well, but also activate the
  configuration file.

A request in JSON, with the fields that are always there first:

| Field | Meaning |
| --- | --- |
| `time`, `duration_ms` | Beginning in UTC, and milliseconds until the end |
| `client`, `listener`, `protocol` | Address of the connection, listener and HTTP version |
| `method`, `host`, `path` | What was asked for. The path may contain `%`, as it was sent |
| `upstream`, `status` | Who answered, and how. Empty if the client left before |
| `bytes`, `complete` | Size of the body, and whether the client got all of it |
| `query`, `referer`, `user_agent` | If the client sent them |
| `tls`, `group` | Version and key exchange of a connection with TLS, such as `X25519MLKEM768` |
| `cache` | `hit` or `miss` on sites with a [cache](#cache) |
| `error` | Why 3lisx refused the request or could not answer it, such as `unknown host`, `too many requests from this client` or `login: not logged in` |

A failed handshake has `"event":"tls handshake failed"` with `client`, `listener` and the reason
in `detail`. `combined` writes status 499 if the client left before there was an answer, and
`combined` and `errors` use the time zone of the system.

**Secrets and personal data.** Queries show attacks, but can contain secrets. Values of
parameters are replaced by `***` if their name contains `token`, `bearer`, `refresh`, `csrf`,
`xsrf`, `nonce`, `private_key`, `privatekey`, `secret`, `passw`, `signature`, `apikey`, `api_key`,
`credential`, `sessi` or `samlresponse`, or is `assertion`, `auth`, `code`, `jwt`, `key`, `otp`,
`pass`, `pwd`, `sid`, `sig`, `state` or `ticket`. Names count as backends read them, so `%74oken`
is `token`. This also applies to the referring page and to an address inside of a parameter, encoded
once. Secrets with other names, and those in paths, such as `/reset/<token>`, are logged: no list of
names can find them. Leave out the queries of such a site with `log_query = false`, and keep the
logs short. `log_query = false` in a site leaves out every query. Addresses, browsers and
pages are personal data, so keep logs only as long as you need them.

**No waiting.** Lines are written by a thread of their own. If the disk or the reader of the
standard output is too slow, up to 16 MiB wait for each output, and 64 MiB for all of them together. Further lines are lost, counted in
`elisx_log_lines_lost_total` and mentioned in the standard output once a minute at most. Longer
texts are cut off and end with `...`: path and query after 4096 bytes, other headers after 1024.
Requests that are not HTTP at all end the connection without a line.

### Limits

| Limit | Value |
| --- | --- |
| Connections, all listeners together | 10,000; further clients wait |
| Connections per client | 200, configurable; further ones are closed at once |
| TLS handshakes per client | 20 per second after a burst of 100, configurable; further connections are closed at once |
| Requests at a time, all clients together | 5,000, configurable; further ones get status 503 |
| Requests at a time per client | 100, configurable; further ones get status 429 |
| Requests at a time per upstream | 64, configurable; one client gets at most half of them |
| Requests that wait for an upstream | 128 for at most 10 seconds, configurable; further ones get status 503 |
| Requests per second, client and site or route | Off, configurable; further ones get status 429 |
| Speed of a client | 500 bytes per second on average, configurable for each site and route |
| Request body that is forwarded | 100 MiB, configurable for each site; larger ones get status 413 |
| Request header | 64 KiB, 100 fields, 30 seconds |
| Requests at a time per HTTP/2 connection | 32; clients keep further ones until then |
| TLS handshake | 10 seconds; computed by at most half of the processors at a time, the others wait |
| Connecting to a backend | 5 seconds |
| Silence of a backend before its response | 60 seconds, including attempts with other servers |
| Answer to a backend check | 5 seconds |
| Answer of a login server | 5 seconds, configurable; then status 503 |
| Connection without any progress | 75 seconds; within the answer of a backend up to a day, configurable for each route |
| WebSocket connection without any message | 10 minutes |
| Running requests after a stop signal | 30 seconds |

The reasons for the values are in [ADR-0040](DECISIONS.md#adr-0040-limits-against-overload).

**For every client.** These limits apply to all listeners together. IPv6 addresses of the same /64
network count as one client. The log contains `connections refused` or `handshakes refused` with
the address, at most once a minute.

If another proxy or a load balancer runs in front of 3lisx, everything comes from its address, so
it needs higher limits. It also gets only half of `max_requests`:

```toml
[limits]
connections_per_client = 5000
handshakes_per_client = 1000
requests = 5000
requests_per_client = 5000
```

**For backends.** An upstream gets a limited number of requests at a time, all its servers
together. This protects a backend that can only do a few things at once, such as a small Python
program. Further requests wait for up to 10 seconds, then they get status 503 with
`Retry-After: 1`:

```toml
[[upstream]]
name = "app"
servers = ["http://127.0.0.1:8000"]
max_requests = 64   # the default
max_waiting = 128   # the default
```

A request counts until the client has the whole answer. The same holds for PHP, login servers and
WebSocket connections, which count until they are closed. One client gets at most half of both
numbers, rounded up, so that it cannot keep others out.

| Backend | A suitable `max_requests` |
| --- | --- |
| Python with threads or PHP | As many as it has threads or processes (`pm.max_children`) |
| Python or Node with `async` | The default, less if its database allows fewer connections |
| Server-sent events, long polling or WebSocket | More than the visitors who have such a page open |

**Requests per second** can be limited for each site
([ADR-0021](DECISIONS.md#adr-0021-limit-for-requests)):

```toml
[[site]]
hosts = ["example.com"]
limit = { requests_per_second = 20, burst = 100 }
```

After a pause, each client can send 100 requests at once and then 20 per second. Further
requests get status 429 with `Retry-After: 1`, never reach a backend and appear in the
access log with the reason. Files, redirects and refused paths count as well, answers for
certificate authorities do not. A WebSocket connection is one request. The counters start
again when a configuration is activated.

A route can have a limit of its own, for example for a page that checks passwords. It counts in
addition to the one of the site:

```toml
[[site.route]]
path = "/login"
upstream = "app"
limit = { requests_per_second = 1, burst = 10 }
```

Do not set this limit for a site that is only reached through another proxy, because all
its visitors would share it. 3lisx remembers at most 100,000 clients for each limit. With more,
it forgets the oldest first.

**Slow clients.** A client has to send its request and accept the answer with 500 bytes per second
on average, and may fall behind by 45 seconds. A client that accepts nothing more is noticed after
77 seconds at the latest. Slower uploads get status 408, slower downloads end. The time in which
3lisx waits for the backend does not count, so server-sent events and long polling work as before:
for them, only the silence of the backend matters. `min_client_rate` changes the value for a site
or a route, and 0 allows any speed:

```toml
[[site.route]]
path = "/upload-from-sensors"
upstream = "app"
min_client_rate = 0
```

**Silent backends.** A connection ends after 75 seconds without any progress, also if the client sends
pings, because otherwise it could keep a connection open for ever. This also ends server-sent events with longer
pauses. Let the backend send a comment (`:`) every 30 seconds, or allow the pause for the route
([ADR-0052](DECISIONS.md#adr-0052-pauses-within-an-answer)):

```toml
[[site.route]]
path = "/events"
upstream = "app"
idle_seconds = 3600   # from 75 to 86400
```

This holds from the beginning of the answer to its end. Before its beginning, a backend still has 60
seconds. WebSocket connections have a limit of their own.

**Metrics.** `elisx_limited_total` counts how often a limit had an effect. Its label `limit`:

| Value | Reached |
| --- | --- |
| `handshakes_per_client` | TLS handshakes of one client |
| `request_rate` | `limit` of a site or route |
| `requests_per_client`, `requests` | Requests at a time |
| `backend_full` | Too many requests wait for an upstream, all or those of one client |
| `backend_wait` | A request has waited for 10 seconds |
| `slow_upload`, `slow_download` | `min_client_rate` |

None of these limits stops an attack from many addresses. It still cannot give a backend more than
`max_requests`, but others may have to wait or get status 503.

The other values are fixed for now and defined in
[`limits.rs`](../crates/proxy/src/limits.rs). Bodies are streamed.

A larger upload needs an entry in its site
([ADR-0022](DECISIONS.md#adr-0022-limit-for-the-size-of-bodies)):

```toml
[[site]]
hosts = ["cloud.example.com"]
max_body_mib = 2000
```

A request that announces a larger body never reaches a backend. Without an announced size,
the connection to the backend ends as soon as the limit is exceeded, so that it does not
take the part for the whole. Responses and WebSocket messages have no limit.

Users, roles, API tokens and the audit log are not configuration. They live in
the management database.

## Checking and activating a configuration

Checking never changes anything. Activating always includes checking.

1. **Parse.** Unknown keys are errors.
2. **Validate.** Names, references, duplicates, conflicts, security rules. All
   problems are reported at once.
3. **Check the host.** Files, permissions, certificates and keys. Unreachable
   backends are a warning, because a backend may start later.
4. **Prepare.** Take over the certificates that were checked, without reading their files again.
   Bind new listeners, build the routing table next to the running one.
5. **Switch.** Each listener gets its new state in one atomic step. Running requests
   finish on the old state, connections stay open.
6. **Record.** Store the version as active.

A failure in steps 1 to 4 leaves the running configuration untouched. A failure in
step 6, for example a full disk, is only logged as `configuration not kept`: the new
configuration already works, and switching back could fail as well.

`3lisx run` performs these steps at the start, after `3lisx reload` and when it receives
`SIGHUP`. `3lisx reload` prints the result, after a signal it is only in the log.
Details of the switch:

- Addresses that stay the same keep their socket, so no connection is refused.
- A removed address is closed. Its running requests have 30 seconds to finish.
- If the protocol or TLS profile of an address changes, its connections end in the
  same way, because they were negotiated under the old rules.
- An address that overlaps with one still in use, for example `127.0.0.1:80` in place
  of `0.0.0.0:80`, cannot be opened while running. The activation fails and changes
  nothing; such a change needs a restart.

### History

Every activated configuration is kept in `/var/lib/3lisx/versions`, as a read-only file
named after its SHA-256 hash. The file `activations` lists when which version became
active, and for changes with the API also who activated it and why. Nothing is deleted automatically.

- `3lisx history` lists the activations, `3lisx history <version>` prints a version. The
  beginning of its name is enough. A file that no longer fits its name is refused.
- Rolling back means activating an older version like any other change, with the same
  checks, with `3lisx rollback` or the API. Both go the way of
  [ADR-0014](DECISIONS.md#adr-0014-who-writes-the-configuration-file) and lock the directory
  of the file meanwhile, so they cannot disturb each other.
- The directory is `versions` below `STATE_DIRECTORY`, which systemd sets, otherwise
  below `/var/lib/3lisx`.

Certificates are referenced by path and are not part of a version. A rollback
therefore does not restore an old certificate.

## Control socket

`/run/3lisx/control.sock`, or `control.sock` below `RUNTIME_DIRECTORY`, which systemd
sets. It speaks HTTP with JSON, because every language and `curl` can use that. It is meant
for 3lisx itself and may change with any version.

| Request | Purpose |
| --- | --- |
| `GET /status` | Version, start, hash of the active configuration |
| `GET /config` | Active configuration, its quoted hash in `ETag` |
| `GET /certificates` | Name and validity of the certificates in use |
| `GET /versions`, `GET /versions/{hash}` | History, one version. The beginning of a hash is enough |
| `POST /check` | Check the configuration in the body, change nothing |
| `POST /reload` | Activate the changed configuration file |
| `PUT /config` | Activate the configuration in the body |

- `PUT /config` needs `If-Match` with the quoted hash of the configuration it is based on.
  If another one has become active, the answer is 412 and nothing changes.
- The headers `3lisx-user` and `3lisx-comment` of `PUT /config` go into the history. The user is
  only believed from the management and from the user of the core, root appears as `command-line`.
- `PUT /config` does not change the configuration file. That is up to the caller, see
  [ADR-0014](DECISIONS.md#adr-0014-who-writes-the-configuration-file). Until then, a
  restart or reload returns to the file.
- A configuration that cannot be activated leads to 422 with all problems.
- The core only listens to root, to its own user and to `elisx-admin`. The kernel names the user at
  the other end ([ADR-0047](DECISIONS.md#adr-0047-who-may-use-the-control-socket)). `elisx-admin`
  also needs the rights of the file: the group of the directory may connect if the directory hands
  down its group (setgid). Whoever is listened to controls 3lisx and can let it serve every file
  that it can read itself.
- Without a directory for the socket, or if others can write to it, 3lisx runs without the socket and
  logs `control socket not available`.

## API

REST with JSON below `/api/v1`. The GUI uses only this public API. An
[OpenAPI document](../crates/admin/src/openapi.json) describes it, [`API.md`](API.md) shows
examples. The document is written by hand. Tests compare its paths, methods and roles with
the implementation, and every answer in the tests of the management process with its schemas.

`3lisx admin` serves it, if the configuration contains an address:

```toml
[admin]
address = "127.0.0.1:9443"
```

Everything in this section exists, except for what is marked as planned.

- The address only speaks HTTPS, with the algorithms of the `modern` profile. A change of
  the address needs a restart of the management process.
- Tokens are created with `3lisx token create <name> <role> [<days>]`, are valid for 90 days without
  another wish, and are sent as `Authorization: Bearer`. They are 256 random bits, only their SHA-256 hash is stored.
- Users are created with `3lisx user create <name> <role>` and log in with
  `POST /session`. How passwords and sessions are stored and when a session ends is
  described in [ADR-0020](DECISIONS.md#adr-0020-passwords-and-sessions). A new password
  ends all sessions of the user.
- `GET /sessions` lists the own sessions, `DELETE /sessions/{id}` ends one. A new login in the same
  browser replaces its session.
- Five wrong passwords from an address block its logins for 15 minutes, with status 429.
  IPv6 addresses count by their /64 network. Attempts for the same user, and those from the machine
  itself, are not refused but wait for up to 30 seconds
  ([ADR-0045](DECISIONS.md#adr-0045-slower-instead-of-locked-out)). At most two passwords are
  checked at a time, eight more wait, further ones get status 429.
- Users can add a [second factor](DECISIONS.md#adr-0025-second-factor). Nothing is stored
  until the app has proved with a code that it knows the secret. Adding or removing it ends the other
  sessions of the user, and a new password also needs a code. Five wrong codes block further ones for this user for 15 minutes.
- `PUT /config` is refused with 409 if somebody has edited the configuration file without
  activating it. No edit is lost that way.
- At most 64 connections, 16 for one address, 60 seconds each, 10 for the headers of a request, 1 MiB
  per request.
- Checks (`POST /config/check` and `POST /config/edit`) only look at files and certificates for
  administrators. For others, `files_checked` is false, and the answer does not depend on which
  files exist ([ADR-0041](DECISIONS.md#adr-0041-only-administrators-activate)).
- An account gets 30 checks in a minute, then status 429. The next one waits for the one before.
  Without the role `administrator`, 256 KiB and about 1,000 entries are possible, then status 413.
  An edit changes at most 100 parts.
- Activations accept `?comment=`, one line of up to 200 characters. Returning to an older
  version needs `If-Match` with the active one, like any other change.
- The audit log contains every activation with the API, every attempt, and every change of users,
  passwords, second factors and tokens. These are written before they happen, and without an entry
  they do not happen. It also contains logins, logouts, ended sessions, read configurations, checks and
  requests that a role does not allow, up to 100 of them for an account in an hour; the rest is
  counted ([ADR-0046](DECISIONS.md#adr-0046-what-the-audit-log-guarantees)). `GET /audit` returns the
  newest 100 entries, `?before=<id>` the ones before. Entries stay for a year, at most 100,000.
- Emptying the cache is written before it happens. Checks and security checks are finished and
  written down even if the client leaves before the answer.
- The log of the process gets the same entries, and those that are only counted if they are
  refusals. Read configurations and other requests that were allowed are always in it.
- Errors of the system, such as paths of files, only appear in the log of the process.
- `management_exposed` in `GET /status` and a warning in the GUI tell that the management does not
  listen on a loopback address. Under a name of its own it sends `Strict-Transport-Security`.
- Requests without a valid token or session and wrong passwords are not in the audit log,
  because anyone could fill the disk with them. Wrong passwords appear in the log of the
  process with the address they came from.

| Method and path | Purpose | Minimum role |
| --- | --- | --- |
| `GET /openapi.json` | Description of the API | read-only |
| `POST /session` | Log in | none |
| `GET /session`, `DELETE /session` | Own name and role, log out | read-only |
| `GET /sessions`, `DELETE /sessions/{id}` | Own sessions, end one of them | read-only |
| `PUT /session/password` | Change the own password | read-only |
| `GET`, `POST`, `PUT /session/second-factor` | Show the own second factor, propose one, add it | read-only |
| `POST /session/second-factor/remove` | Remove the own second factor | read-only |
| `GET /status` | Version, start, active configuration | read-only |
| `GET /config` | Active configuration | read-only |
| `POST /config/check` | Check a configuration, change nothing. Files and certificates only for administrators | read-only |
| `PUT /config` | Check and activate; needs `If-Match` with the base version | administrator |
| `GET /config/versions`, `GET /config/versions/{id}` | History | read-only |
| `POST /config/versions/{id}/activate` | Roll back | administrator |
| `GET /sites`, `GET /sites/{name}` | Sites of the active configuration | read-only |
| `PUT /sites/{name}`, `DELETE /sites/{name}` | Edit one site; creates a new configuration version | administrator |
| `POST /config/edit` | Show the configuration after a change of several parts, activate nothing | read-only |
| `GET /listeners`, `GET /upstreams`, `GET /logins`, `GET /certificates` | Parts of the active configuration, certificates with their validity. The state of backends is planned | read-only |
| `POST /certificates`, `POST /certificates/{name}/renew` | Planned: import, renew | administrator |
| `GET /stats` | Planned: figures by site, upstream and period | read-only |
| `POST /sites/{name}/scan` | [Security check](SECURITY.md#security-checks-for-users) of a site; each account every 30 seconds for the same site | operator |
| `POST /cache/clear` | Empty the [cache](#cache); each account every 10 seconds | operator |
| `GET /audit` | Audit log | administrator |
| `/users`, `/tokens` | Planned: accounts, until then on the command line | administrator |

- Errors follow RFC 9457 (Problem Details) and include the list of problems with
  their position in the configuration.
- No endpoint returns private keys, and uploading them is planned. An administrator can still let
  the server deliver every file that it can read, also keys ([threat model](SECURITY.md#threat-model)).
- Browsers use a session cookie (`Secure`, `HttpOnly`, `SameSite=Strict`). Requests that
  change something also need an `Origin` that fits `Host`. Automation uses tokens, which are stored only as hashes and
  carry a role and an expiry date.
- Breaking changes lead to `/api/v2`. Additions do not.

Only sites with a `name` can be addressed, see
[ADR-0018](DECISIONS.md#adr-0018-names-of-sites). An edit changes only what differs in the
text of the file. Comments stay, except those of a removed value, route or site.

### GUI

`npm run build` in `web/` creates four files. `crates/admin/build.rs` takes them into the
executable, and the management process serves them at `/`. The pages load nothing from other
servers and follow a strict Content Security Policy. Texts are in English and German, the
browser decides which. Changes go through `POST /config/edit`, so people see the difference
in the file before they activate it. Pages do not refresh by themselves, because that would keep the
session alive.

## Observability

- **Logs:** one line per request, as JSON or in the [formats of NGINX](#logs). No cookies or
  authorization headers, and queries without the values of known secrets.
- **Metrics:** [Prometheus format](#metrics) on the address of the health endpoint.
  Labels are limited to configured names, so requests cannot create new time series.
- **Latency:** histograms, from which p50, p95 and p99 are derived.
- **History:** the GUI shows recent data. Long-term storage is left to
  Prometheus.
- **Tracing:** OpenTelemetry export is considered after 1.0.

## Operation

| Path | Content |
| --- | --- |
| `/etc/3lisx/config.toml` | Configuration |
| `/etc/3lisx/certs/` | Manually managed certificates |
| `/var/lib/3lisx/` | Versions, ACME data |
| `/var/lib/3lisx-admin/` | Database and certificate of the management |
| `/run/3lisx/control.sock` | Control socket |
| `/var/log/3lisx/` | Log files, if the configuration names some |

[`INSTALLATION.md`](INSTALLATION.md) describes the systemd unit and the container image.
Both use the same executable and the same paths. Neither runs as root: the service only
gets `CAP_NET_BIND_SERVICE`, the container no right at all. The service can only write to
`/var/lib/3lisx`, `/run/3lisx` and `/var/log/3lisx`, the management only to its own directory and `/etc/3lisx`. The image
contains neither shell nor package manager. A backup
consists of `/etc/3lisx`, `/var/lib/3lisx` and `/var/lib/3lisx-admin`, with a consistent database copy
made by SQLite's backup function.
