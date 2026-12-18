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

### Security

- Routes that forward refuse paths with an encoded slash, a backslash, a semicolon or double
  encoding with status 400. Before, such a path could belong to another route than the one
  that the backend saw. **Applications that need such paths do not work behind 3lisx any more.**
- `X-Original-URL`, `X-Rewrite-URL` and similar headers from clients are removed.

### Update

- The check refuses routes with an `upstream` and a semicolon in their path.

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
