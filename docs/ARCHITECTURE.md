# Architecture

This describes the target. Only the configuration model, the TLS policy and
`3lisx check` exist today. The reasons behind the choices are in [DECISIONS.md](DECISIONS.md).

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
        mgmt --- db[(SQLite: users, tokens,<br>audit log)]
    end
```

**Core process.** Accepts connections, terminates TLS, routes requests, checks
backends, obtains certificates. It runs without the management process and has
no database.

**Management process.** Serves the REST API and the GUI. It runs as a different
system user, cannot read private keys and is never part of request handling. If
it crashes or is compromised, traffic keeps flowing and keys stay protected.

**Unix socket.** The only way into the core: check, activate, roll back, status,
metrics. The core validates every configuration itself and does not trust its
callers. File permissions decide who may connect.

Both processes come from the same executable.

## Modules

| Area | Location | Status |
| --- | --- | --- |
| Configuration model and validation | `crates/config` | exists |
| Command line | `crates/cli` | `check` exists |
| TLS policy and certificate checks | `crates/tls` | exists |
| HTTP server, proxy, routing, backends | `crates/proxy` | M1, M2 |
| Certificates and ACME | `crates/certs` | M2 |
| Management API, users, audit log | `crates/admin` | M3 |
| Web GUI (TypeScript, React) | `web/` | M4 |
| Security checks | `crates/scan` | M5 |
| Importers | `crates/import` | M6 |

A crate is created together with its first working code, not in advance.
Dependencies point one way: everything may use `config`, `config` uses none of
the others. Metrics belong to the module that produces them.

Repository layout:

```text
crates/      Rust workspace, one directory per module
docs/        documentation
examples/    configurations that tests verify
.github/     CI
packaging/   systemd unit, Dockerfile, packages (from M2)
web/         GUI (from M4)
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
    UPSTREAM ||--|{ SERVER : contains
```

| Object | Meaning |
| --- | --- |
| Listener | Address, protocol and TLS profile |
| Certificate | Paths of the certificate chain and private key |
| Upstream | A named group of backend servers |
| Site | Host names on one or more listeners |
| Route | Path prefix with exactly one action: `upstream`, `root` or `redirect` |

Rules that the core has to implement:

- Exact host names win over wildcards. `*.example.com` covers one label, as in
  certificates.
- There is no implicit default site. A request for an unknown host gets status
  421 and reveals no other site.
- The longest path prefix wins, and only whole segments match: `/app` matches
  `/app/x` but not `/apple`.
- Paths are normalised before routing. The backend receives the same path that
  was used for the decision.
- IPv6 listeners are bound IPv6-only. `[::]:443` and `0.0.0.0:443` are two
  listeners.

Users, roles, API tokens and the audit log are not configuration. They live in
the management database.

## Checking and activating a configuration

Checking never changes anything. Activating always includes checking.

1. **Parse.** Unknown keys are errors.
2. **Validate.** Names, references, duplicates, conflicts, security rules. All
   problems are reported at once.
3. **Check the host.** Files, permissions, certificates and keys. Unreachable
   backends are a warning, because a backend may start later.
4. **Prepare.** Load certificates, bind new listeners, build the routing table
   next to the running one.
5. **Switch.** One atomic pointer swap. Running requests finish on the old state.
6. **Record.** Store the version as active.

A failure in steps 1 to 4 leaves the running configuration untouched. A failure
in step 6 switches back.

Every activated configuration is kept as a read-only file named after its
SHA-256 hash, with time, user and comment. Activation names the version it was
based on and is refused if another one has become active in the meantime, so
nobody overwrites a colleague's change unnoticed. Rolling back means activating
an older version, with the same checks.

Certificates are referenced by path and are not part of a version. A rollback
therefore does not restore an old certificate.

## API

REST with JSON below `/api/v1`, described by an OpenAPI document that CI compares
with the implementation. The GUI uses only this public API.

| Method and path | Purpose | Minimum role |
| --- | --- | --- |
| `GET /status` | Version, uptime, active configuration | read-only |
| `GET /config` | Active configuration | read-only |
| `POST /config/check` | Check a configuration, change nothing | read-only |
| `PUT /config` | Check and activate; needs `If-Match` with the base version | operator |
| `GET /config/versions`, `GET /config/versions/{id}` | History | read-only |
| `POST /config/versions/{id}/activate` | Roll back | operator |
| `GET /sites`, `GET /upstreams`, `GET /certificates` | Configuration with live state | read-only |
| `PUT /sites/{name}`, `DELETE /sites/{name}`, same for upstreams | Edit one object; creates a new configuration version | operator |
| `POST /certificates`, `POST /certificates/{name}/renew` | Import, renew | operator |
| `GET /stats` | Figures by site, upstream and period | read-only |
| `POST /scans`, `GET /scans/{id}` | Security check | operator |
| `/users`, `/tokens`, `/audit` | Accounts and audit log | administrator |

- Errors follow RFC 9457 (Problem Details) and include the list of problems with
  their position in the configuration.
- Private keys can be uploaded but never read back.
- Browsers use a session cookie (`Secure`, `HttpOnly`, `SameSite=Strict`) plus an
  origin check. Automation uses tokens, which are stored only as hashes and
  carry a role and an expiry date.
- Breaking changes lead to `/api/v2`. Additions do not.

Addressing single sites needs a `name` field that schema version 1 does not have
yet. It will be added with the API in M3.

## Observability

- **Logs:** JSON to standard output, one line per request. No query strings,
  cookies or authorization headers by default.
- **Metrics:** Prometheus format on the management address. Labels are limited to
  configured names, so requests cannot create new time series.
- **Latency:** histograms, from which p50, p95 and p99 are derived.
- **History:** the GUI shows recent data. Long-term storage is left to
  Prometheus.
- **Tracing:** OpenTelemetry export is considered after 1.0.

## Operation

| Path | Content |
| --- | --- |
| `/etc/3lisx/config.toml` | Configuration |
| `/etc/3lisx/certs/` | Manually managed certificates |
| `/var/lib/3lisx/` | Versions, ACME data, database |
| `/run/3lisx/control.sock` | Control socket |

The systemd unit and the container image use the same executable and the same
paths. Neither runs as root: the core only gets `CAP_NET_BIND_SERVICE`. A backup
consists of `/etc/3lisx` and `/var/lib/3lisx`, with a consistent database copy
made by SQLite's backup function.
