# Changelog

What changes for users of 3lisx. Each release gets a section, with the steps an update needs.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## Unreleased

### Added

- A login for routes or whole sites: 3lisx asks a server such as Authelia for every request
  ([Login](docs/ARCHITECTURE.md#login),
  [ADR-0036](docs/DECISIONS.md#adr-0036-login)). The GUI can choose it, and GUI and API warn
  before a route loses it.
- `3lisx-migrate import nginx` translates `auth_request`, `import caddy` translates
  `forward_auth` except for the address of the login page.

- Logs in files and in the formats of NGINX, so that fail2ban and other programs go on working:
  `[[log]]` with `combined`, `errors` or `json`
  ([Logs](docs/ARCHITECTURE.md#logs), [ADR-0037](docs/DECISIONS.md#adr-0037-logs)).
  `SIGUSR1` opens the files again, and the packages bring a configuration for logrotate.
- The log names the query, the referring page, the browser and the TLS version and group.
  Failed TLS handshakes appear with the address of the client and the reason.
- Backends get `X-Real-IP` with the address of the visitor.
- `3lisx-migrate import nginx` translates `access_log` and `error_log`.
- `3lisx-migrate import nginx` translates PHP: `fastcgi_pass`, `index` and regular expressions
  for endings such as `\.php$` ([PHP](docs/MIGRATION.md#php)). `location = /path` becomes a route
  for exactly this path.
- PHP and other scripts through FastCGI: upstreams with `fastcgi://`, and `script_root` and
  `index` in routes ([PHP](docs/ARCHITECTURE.md#php),
  [ADR-0039](docs/DECISIONS.md#adr-0039-fastcgi)).
- Routes for a single path (`exact = true`) and for an ending (`ending = ".php"`)
  ([Single paths and endings](docs/ARCHITECTURE.md#single-paths-and-endings),
  [ADR-0038](docs/DECISIONS.md#adr-0038-exact-paths-and-endings-in-routes)).

- Server-sent events may pause for longer than 75 seconds: `idle_seconds` in a route
  ([ADR-0052](docs/DECISIONS.md#adr-0052-pauses-within-an-answer)).
- Limits for single routes (`limit` in a route), for example for a page that checks passwords.
- `elisx_limited_total` shows how often each limit had an effect.
- The GUI and the API list the own [sessions](docs/API.md#log-in-with-a-password) and end them one by one.
- `3lisx token list` shows when a token was last used.
- The GUI and `GET /status` of the API warn if other machines can reach the management.
- `elisx_tls_handshakes_total` counts TLS handshakes by version and group, for example to see whether
  the profile `strict` is possible.
- The TLS profile `hybrid-p384`: hybrid key exchange, and only P-384 for clients without it
  ([ADR-0053](docs/DECISIONS.md#adr-0053-tls-profile-hybrid-p384)). Nothing changes for other profiles.
  Earlier versions refuse a configuration that names it. The importers point to it where a server
  has its own list of groups.

### Changed

- The importers of Caddy, HAProxy and Traefik are features of `3lisx-migrate`, on in releases. A build
  without one refuses its command ([ADR-0059](docs/DECISIONS.md#adr-0059-importers-as-features)).
- `roots` in `[acme]` names the roots that certificates of the authority must lead to. Earlier
  versions refuse a configuration with it.
- Connections to backends and authorities set resumption, the name of the server and early data
  themselves instead of taking the defaults of the library. Nothing changes for them.
- **Only administrators can activate configurations** with the API and the GUI
  ([ADR-0041](docs/DECISIONS.md#adr-0041-only-administrators-activate)). Operators still empty the
  cache and start security checks, and can prepare changes and save them for an administrator.
- **The control socket only listens to root, the user of the server and `elisx-admin`**, no longer to
  every member of the group `elisx-control`
  ([ADR-0047](docs/DECISIONS.md#adr-0047-who-may-use-the-control-socket)).
- **The management does not start if other users have access to its directory**, normally
  `/var/lib/3lisx-admin`. The commands for users and tokens have to run as `elisx-admin`, also no
  longer as root.
- Wrong passwords from the same machine, or for the same user, no longer lock anybody out but make
  logins slower, up to 30 seconds ([ADR-0045](docs/DECISIONS.md#adr-0045-slower-instead-of-locked-out)).
- The audit log also contains logouts, read configurations and the results of security checks. Entries
  are removed after a year or if there are more than 100,000, and an account gets 100 in an hour for
  everything that changes nothing ([ADR-0046](docs/DECISIONS.md#adr-0046-what-the-audit-log-guarantees)).
- `3lisx token create` needs no number of days any more and then uses 90. More lead to a warning.
- **Headers with names of users and addresses from clients are always removed**, such as `Remote-User`,
  `X-Auth-Request-User`, all `X-Forwarded-*` and `X-Client-IP`, also without a login in the configuration
  ([ADR-0055](docs/DECISIONS.md#adr-0055-what-backends-could-misread)). Backends that get them from a proxy
  in front of 3lisx do not see them any more.
- Links to hidden files or to the source code of programs give status 404
  ([ADR-0056](docs/DECISIONS.md#adr-0056-files-behind-links)).
- **Next to a single script that is no PHP (`exact` with `script_root`), files with the same ending are not
  delivered any more**, also by other sites for the same directory. The check warns about it.
- The socket of a FastCGI server in a directory such as `/tmp` is only used if the server belongs to root or the
  user of 3lisx. Move others to a directory of their own, for example in `/run`.
- A script that sends more than 16 MiB of messages for the log is ended.
- Paths that differ from a protected one only in their spelling, such as `/Admin` or `/admin./`, get status
  400. The check refuses routes that only differ like this and have different logins.
- The check refuses a login whose `headers` contain `Authorization`, `Proxy-Authorization`,
  `Content-Type`, `Content-Encoding` or `Set-Cookie`.
- Answers of protected routes always have `Cache-Control: private`, also if the backend or the site
  allows caches to keep them.
- **The trial of `3lisx-migrate` is only reachable from the same machine**, unless you answer a new question
  with yes, and it has the same restrictions as the service
  ([ADR-0054](docs/DECISIONS.md#adr-0054-what-the-migration-assistant-trusts)).
- `3lisx-migrate` keeps its record in `/var/lib/3lisx-migrate`, only for root, and refuses one that it did
  not write. It does not read records of earlier builds: switch back before the update, or by hand.
- `3lisx-migrate` checks a configuration before it writes it. One that 3lisx would refuse no longer
  becomes `/etc/3lisx/config.toml`.
- A new password needs a code if there is a second factor, and removing the factor ends the other
  sessions.
- The security check asks the own listeners and no longer follows DNS, so it does not find wrong DNS
  entries any more ([ADR-0048](docs/DECISIONS.md#adr-0048-security-checks-stay-on-the-machine)).
- Checks with the API only look at files and certificates for administrators. The new field
  `files_checked` tells which one it was. An account gets 30 checks in a minute, they appear in the
  audit log, and checks for others are limited in size.
- **New limits are active by default** ([Limits](docs/ARCHITECTURE.md#limits),
  [ADR-0040](docs/DECISIONS.md#adr-0040-limits-against-overload)). An upstream gets at most 64
  requests at a time, 128 wait for up to 10 seconds, and further ones get status 503. One client
  gets at most half of them, 100 requests at a time and 20 TLS handshakes per second.
- **An automatic certificate that has expired is no longer used** after a start or reload. HTTPS is
  refused for its hosts until there is a new one
  ([ADR-0042](docs/DECISIONS.md#adr-0042-certificates-in-force)).
- WebSocket connections end when their route is gone or changes, also its login or upstream.
- TLS: the server chooses the cipher, and the profile `compatibility` refuses clients without the
  extended master secret (OpenSSL before 1.1.0).
- A reload no longer interrupts an order for a certificate.
- The log tells when the authority could not be asked whether to renew a certificate early
  (`advice failed`).
- 3lisx writes its log in larger parts, up to 5 milliseconds later. Small files and forwarded requests
  are 10 to 25 % faster than before ([measurements](docs/PERFORMANCE.md#compared-with-earlier-builds)).
- Files are compressed once and then kept in memory until they change. `HEAD` and requests for a known
  version no longer compress anything; `HEAD` then has no `Content-Length`.
- The [cache](docs/ARCHITECTURE.md#cache) keeps the answers that visitors ask for, and sends one
  request to the backend when many ask for the same page at once
  ([ADR-0044](docs/DECISIONS.md#adr-0044-memory-and-order-of-the-cache)).
- With `compress_backend`, answers for one visitor are no longer compressed: with `private`,
  `no-store` or `Set-Cookie`, or behind a login.
- The check warns if port 80 for automatic certificates only listens on a loopback address.
- **The log now contains queries.** Values of parameters with names such as `token` are
  hidden. `log_query = false` in a site leaves out every query.
- A site of NGINX whose log 3lisx cannot write is commented out by the import.
- A log that is written too slowly no longer stops the server. Lines that are lost are counted in
  `elisx_log_lines_lost_total`.

### Security

- A flood of TLS handshakes kept visitors with an open connection waiting. Handshakes and compressing the
  answers of backends now use half of the processors at most
  ([ADR-0057](docs/DECISIONS.md#adr-0057-limits-for-processors-and-operators)).
- A backend that sends single bytes caused a compressed piece for each of them. Now the data is sent when the
  backend pauses, at most every 100 ms.
- Large files could take all threads for the disk, long addresses in the cache counted only when the answer
  was complete, and many limits for requests per second could each remember 100,000 addresses.
- Secrets in queries were logged if their name was encoded, such as `%74oken`, or was `state`,
  `nonce`, `sig`, `_csrf`, `private_key`, `bearer` or `refresh`. Now they are hidden.
- A log could be a link or a pipe, and others could read it. Now 3lisx refuses links, pipes and files
  of other users, and takes rights beyond `640` away. All logs together keep at most 64 MiB waiting.
- The importer could wait for ever if somebody put a pipe in place of a file at the right moment, and
  links could make the names of a directory take gigabytes. Now it reads no pipe and stops at 64 MiB
  of names.
- A security check, a check or emptying the cache was not in the audit log if the client left before
  the answer. Now it is. Refusals beyond the limit no longer fill the log of the process either.
- The assistant ran `systemctl` and `ss` from the `PATH` of the caller. Now from the paths of the
  system.
- The package warns if others may use `/etc/3lisx`, and `3lisx user create` and `3lisx token create`
  say that read-only accounts see the whole configuration.
- A certificate from the authority was used even if it led to no trusted root or named further hosts.
  Now both refuse it, the old one stays
  ([ADR-0058](docs/DECISIONS.md#adr-0058-whom-automatic-certificates-must-come-from)).
- Keys of certificates from files could be changed by their group, and every file of a certificate could
  be a pipe or of any size. Now 3lisx refuses such files and those larger than 1 MiB.
- An expired or foreign certificate of the management was shown to browsers. Now the management does
  not start and says which files to remove.
- An operator could empty the cache or start security checks without pause. Now each account waits 10 or
  30 seconds, and gets status 429 before. A user has at most 20 sessions.
- **Clients that ask for large files and never read them could stop the server.** 5,000 such requests
  needed 2.5 GiB, and systemd ends the service at 2 GiB. The buffers of each answer are smaller now
  ([measurements](docs/PERFORMANCE.md#memory-under-attack)).
- Hidden files and source code could be read through a link in the same directory, and the source code of
  other programs than PHP through another site.
- Whoever could write to the directory of a site could stop the delivery of files with named pipes.
- Backends that believe `Remote-User` or similar headers could be told any name, if no login named the
  header or it was written with a dot.
- The cache could answer with a page of another site, if two sites had the same host on different
  listeners.
- Whoever controlled the service could make `3lisx-migrate` start any program as root, if an administrator
  then agreed to switch back. It also followed links in `/etc/3lisx` when it wrote there.
- Accounts with the role `operator` could get the rights of an administrator and publish private
  keys, by activating a site with the directory of the keys.
- Passwords of the management could be guessed from many addresses without a limit, and users of the same
  machine could lock out the administrator.
- Configurations could be activated without an entry in the audit log, and every account could fill the
  disk with refused requests.
- One client could occupy all connections of the management.
- The security check could be led to internal services with a DNS entry.
- Answers of the management no longer contain paths and errors of the system.
- Requests that name another port in `Host` than the one of the listener or the usual one get status
  421. Backends could have used it in links
  ([ADR-0051](docs/DECISIONS.md#adr-0051-port-in-the-host)).
- Health checks read the answer up to 64 KiB, so that servers no longer see failures, and security checks
  ask at most 10 listeners at a time.
- **Only the server and the management read `/etc/3lisx`**, no longer every local user. An update of the
  package changes the rights, unless you have set your own
  ([ADR-0050](docs/DECISIONS.md#adr-0050-rights-and-limits-of-the-services)).
- `3lisx-migrate` refuses files that would use up the memory or never end.
- `3lisx-migrate survey` no longer follows links to other ports of the same host.
- `get.sh` installs nothing without the proof of who built the package, and needs `gh` for it
  ([ADR-0049](docs/DECISIONS.md#adr-0049-what-the-installer-promises)).
- The systemd units limit memory and tasks, and give up after 30 starts in 5 minutes.
- Every account of the management could find out which files exist on the server, and could block
  the management with a check of many routes. 1,000 routes took almost a minute, now 30 ms.
- Routes that forward refuse paths with an encoded slash, a backslash, a semicolon or double
  encoding with status 400. Before, such a path could belong to another route than the one
  that the backend saw. **Applications that need such paths do not work behind 3lisx any more.**
- Routes with `root` no longer deliver PHP files, nor copies such as `config.php.bak`. Before,
  visitors could read their source code. **PHP files can no longer be offered for download** under
  their own name; pack them into an archive.
- One client can no longer overload a small backend, keep requests open with a few bytes now and
  then, or start TLS handshakes without end. Clients slower than 500 bytes per second are
  disconnected (`min_client_rate`).
- Certificates are used as they were checked. Before, files could be exchanged between check and use,
  and after a renewal all certificates were read without a check.
- A new automatic certificate that is not valid, or does not fit the TLS profile, no longer replaces
  the old one.
- **Sites with `cache = true`:** an answer with `Cache-Control: Private` or `No-Store` in capital
  letters was kept and given to other visitors. Requests with a body could put a wrong answer into the
  cache, and `no-transform` was overlooked in capital letters.
- The cache now counts headers and answers that are still arriving. Before, it could need much more
  memory than 64 MiB.
- Kept answers have all headers. Before, only the last one of several with the same name was left,
  for example of two `Content-Security-Policy`.
- An authority can no longer cause one order after another with its suggestions to renew.
- Messages about mistakes in the configuration no longer repeat the line, which could contain a secret
  and end up in the log.
- The systemd units switch off dumps of the memory, and keys are erased from memory after use as far
  as the libraries allow it.
- `X-Original-URL`, `X-Rewrite-URL` and similar headers from clients are removed.

### Update

- **Replace accounts with the role `operator` that activate configurations**, for example in
  scripts: `3lisx token create <name> administrator <days>` and
  `3lisx user create <name> administrator`. `3lisx user list` and `3lisx token list` show the roles.
- **Raise `max_requests` of upstreams** with many open requests, such as server-sent events, long
  polling or WebSocket connections, and of all upstreams if 3lisx is behind another proxy. Behind
  a proxy, `requests_per_client` and `handshakes_per_client` need higher values as well.
- The directory for automatic certificates (`storage`) and everything in it must belong to the user
  that runs 3lisx, and must not be a link. Otherwise, 3lisx does not start. The packages set it up
  like this.
- The key of the management (`key.pem`) must not be a link either, and must belong to the owner of
  its directory.
- **Authorities with their own roots**, such as the staging environment of Let's Encrypt, Pebble or an
  internal CA, need `roots` in `[acme]`: a PEM file with their roots. Without it, their certificates are
  refused, and the log says `certificate failed` with `see roots in [acme]`.
- **Keys of certificates from files must not be writable by their group**: `chmod g-w` on them.
- **Logs must belong to the user of the service** and must not be links. Rights beyond `640` are
  taken away.
- Containers: add `--ulimit core=0` to `docker run`. For the management, `sudo chown 65533:65532 /etc/3lisx`
  and `sudo chmod 750 /etc/3lisx`.
- Use `sudo` for `3lisx status` and to read the configuration, also in scripts and for monitoring.
- `sudo -u elisx-admin` for the commands for users and tokens.
- The check refuses routes with an `upstream` and a semicolon in their path.
- **Containers with another port outside than inside**, such as `--publish 10443:443`, get status 421. Use
  the same number on both sides, or publish the usual port. The same holds for another proxy on an unusual
  port in front of 3lisx: let it pass on the name without the port (NGINX: `proxy_set_header Host $host;`).

## 0.1.0 - 2026-12-17

The first release, so nothing needs to be updated. 3lisx is in early development and not for
production; most of it was written by an AI and has not yet had an independent security
review ([SECURITY_REVIEW.md](docs/SECURITY_REVIEW.md)). This is what it can do.

### Server

- HTTP/1.1 and HTTP/2, TLS 1.3 only, with the profiles `strict`, `modern` and
  `compatibility`. Post-quantum key exchange (X25519MLKEM768) is preferred, and `strict`
  allows nothing else.
- Sites by host name, routes by path prefix: forwarding to backends, static files,
  temporary redirects.
- Backends in turn; failed ones are skipped, with optional health checks. HTTPS backends,
  WebSocket.
- Limits for connections, requests per client, body size and time; protection against
  request smuggling.
- Headers for browsers for each site.
- Compression with Brotli and gzip: text files always, answers of backends if a site
  wants it ([ADR-0031](docs/DECISIONS.md#adr-0031-compression)).
- A cache in memory for answers of backends, off by default
  ([ADR-0032](docs/DECISIONS.md#adr-0032-cache)).
- Automatic certificates over ACME with ARI, HTTP-01.
- One JSON log line per request, a health endpoint and metrics for Prometheus.

### Operation

- Every configuration is checked completely before it is activated. A failed activation
  leaves the running one in place, and running requests finish with the old one.
- History of active configurations, rollback, `reload` without interruption.
- systemd services with as few rights as possible, a container image without a shell.
- Command line: `check`, `status`, `reload`, `config`, `history`, `rollback`,
  `cache clear`, users and tokens.

### Management

- REST API with OpenAPI, roles `read-only`, `operator` and `administrator`, tokens, an
  audit log.
- GUI in the browser: sites with a form and a comparison before activation, certificates,
  versions, login with an optional second factor.
- Security check of a site on request.

### Migration

- Import from NGINX, Traefik, Caddy, Apache and HAProxy. Settings that cannot be
  translated are reported, never dropped silently.
- `3lisx-migrate survey <url>` reads a running site like a visitor and reports what 3lisx cannot do
  for it.
- `3lisx-migrate` finds the web server of the machine, takes over its configuration and,
  after a confirmation, switches to 3lisx. If a host then answers differently, it switches
  back at once; run again, it restores the old server as it was
  ([ADR-0035](docs/DECISIONS.md#adr-0035-moving-to-3lisx)).
- Before that, `3lisx-migrate` offers a trial next to the old server, on every port plus 10000
  (80 becomes 10080, 443 becomes 10443), and compares their answers.
- `get.sh` in every release installs the package of that release with one line, after
  checking it, and then opens `3lisx-migrate`.

### Known limitations

- No HTTP/3 yet ([ADR-0009](docs/DECISIONS.md#adr-0009-http3-comes-late)), no client
  certificates, no regular expressions in routes, no FastCGI, no Layer-4 proxying, Linux only.
- No packages or signed images yet. A bill of materials of the image and the GUI is in
  every CI run ([ADR-0033](docs/DECISIONS.md#adr-0033-software-bill-of-materials)).
