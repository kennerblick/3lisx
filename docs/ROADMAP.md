# Roadmap

Milestones are ordered by dependency and have no dates. A milestone is finished
when its criterion is met by automated tests and its documentation exists.

| Milestone | Content | Finished when |
| --- | --- | --- |
| **M0 Foundation** (current) | Analysis, architecture, decisions, threat model, configuration model, `3lisx check`, CI | CI passes on GitHub and the open decisions are approved |
| **M1 Core** | TLS profiles, certificate checks, HTTP/1.1 and HTTP/2 server, forwarding to a backend, redirects, timeouts and limits, JSON logs, health endpoint | Every TLS profile is tested against OpenSSL, and smuggling tests pass |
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

## Next task: TLS policy and certificate check

**Goal.** `3lisx check` examines certificates, and the three TLS profiles exist as
tested code. No network server yet.

**Modules.** New crate `crates/tls`; `crates/cli` calls it from `check`.

**Implementation.**

1. A function turns a profile into a `rustls` crypto provider and protocol
   versions, exactly as specified in
   [SECURITY.md](SECURITY.md#profiles).
2. A function loads a certificate chain and key and performs the checks listed in
   [SECURITY.md](SECURITY.md#certificates).
3. `check` reports the results in the existing format and drops "certificate
   contents" from its "not checked" line.

**Tests.** Certificates are generated during the test (`rcgen`), so no keys are in
the repository. One test per certificate check. For each profile, a handshake with
the OpenSSL 3.5 command line client for every allowed group and version, and a
failed handshake for excluded ones, including TLS 1.2 against `modern`.

**Finished when** CI passes and an example with a wrong, an expired and a
mismatching certificate each yields one understandable error.

**Open points.** CI needs OpenSSL 3.5 or later, which the current Ubuntu 24.04
runner may not include. Licences of the new dependencies (ISC, among others) must
be added to `deny.toml`.

## Documents that follow with their feature

`INSTALLATION.md`, `QUICKSTART.md`, `CONFIGURATION.md`, `API.md`, `MIGRATION.md`,
`SUPPORT.md` and `CHANGELOG.md` are written when there is something to describe.
`CONTRIBUTING.md` follows as soon as the licence is decided.
