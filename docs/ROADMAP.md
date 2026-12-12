# Roadmap

Milestones are ordered by dependency and have no dates. A milestone is finished
when its criterion is met by automated tests and its documentation exists.

| Milestone | Content | Finished when |
| --- | --- | --- |
| **M0 Foundation** (done) | Analysis, architecture, decisions, threat model, configuration model, `3lisx check`, CI | CI passes on GitHub |
| **M1 Core** (current) | TLS profiles, certificate checks, HTTP/1.1 and HTTP/2 server, forwarding to a backend, redirects, timeouts and limits, JSON logs, health endpoint | Every TLS profile is tested against OpenSSL, and smuggling tests pass |
| **M2 Operation** | Host and path routing, static files, WebSocket, load balancing, health checks, atomic activation with rollback, ACME with ARI, metrics, systemd unit, container image | A site runs with automatic certificates and changes configuration under load without failed requests |
| **M3 Management API** | Control socket, REST API, OpenAPI, users and roles, tokens, audit log, complete CLI | Everything can be automated without the GUI |
| **M4 GUI** | Dashboard, sites with wizard, certificates, comparison and history of versions | A site can be set up without editing a file |
| **M5 Security tools** | Rate limiting, header rules, internal and external checks, multi-factor login | Every finding of the checks is covered by a test |
| **M6 Migration** | Importers in this order: NGINX, Traefik, Caddy, Apache, HAProxy; read-only analysis, report of unsupported features | Importers never drop a setting silently, shown on real configurations |
| **M7 Performance** | Benchmarks, compression, caching, HTTP/3 if its library is ready, long-running tests | Results with a reproducible method are published |
| **M8 Release 1.0** | Packages, signed images, software bill of materials, upgrade and restore tests, independent security review | Review findings are resolved |

## Differences from the original plan

- **Crypto policy in M1 instead of the security phase.** The first TLS connection
  already has to follow the policy.
- **HTTP/2 in M1 instead of the performance phase.** `hyper` provides it together
  with HTTP/1.1.
- **systemd and container in M2 instead of the release phase.** They influence
  rights and paths, and early users need them.
- **GUI separate from the API.** The API has to be complete without it.

## Next task: complete M1

**Goal.** The server can be monitored, and its handling of untrusted input is tested
beyond hand-written cases.

**Modules.** `crates/proxy`, new directory `fuzz/`, CI.

**Implementation.**

1. A health endpoint on its own local address, off unless configured. It answers
   with the status of the process and reveals nothing about sites.
2. Fuzz targets for configuration parsing and validation, for paths and hosts in
   `routing.rs` and for `headers.rs`. CI runs them briefly for pull requests and
   longer every week.
3. CodeQL for Rust in CI.

**Tests.** The health endpoint is not reachable through public listeners. Invariants
for the fuzz targets: no panic, and no accepted path contains a dot segment.

**Finished when** CI passes and the fuzz targets have run for an hour without a
finding.

**Open points.** The health endpoint needs an addition to the configuration schema.
Fuzzing needs a nightly Rust compiler, for this CI job only.

## Documents that follow with their feature

`INSTALLATION.md`, `QUICKSTART.md`, `CONFIGURATION.md`, `API.md`, `MIGRATION.md`,
`SUPPORT.md` and `CHANGELOG.md` are written when there is something to describe.
