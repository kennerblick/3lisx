# Roadmap

Milestones are ordered by dependency and have no dates. A milestone is finished
when its criterion is met by automated tests and its documentation exists.

| Milestone | Content | Finished when |
| --- | --- | --- |
| **M0 Foundation** (done) | Analysis, architecture, decisions, threat model, configuration model, `3lisx check`, CI | CI passes on GitHub |
| **M1 Core** (done) | TLS profiles, certificate checks, HTTP/1.1 and HTTP/2 server, forwarding to a backend, redirects, timeouts and limits, JSON logs, health endpoint, fuzzing | Every TLS profile is tested against OpenSSL, and smuggling tests pass |
| **M2 Operation** (done) | Host and path routing, static files, WebSocket, load balancing, health checks, atomic activation with rollback, ACME with ARI, metrics, systemd unit, container image | A site runs with automatic certificates and changes configuration under load without failed requests |
| **M3 Management API** (done) | Control socket, REST API, OpenAPI, roles, tokens, audit log, complete CLI | Everything can be automated without the GUI |
| **M4 GUI** (done) | Login of users, dashboard, sites with wizard, certificates, comparison and history of versions | A site can be set up without editing a file |
| **M5 Security tools** (done) | Rate limiting, header rules, internal and external checks, multi-factor login | Every finding of the checks is covered by a test |
| **M6 Migration** (done) | Importers in this order: NGINX, Traefik, Caddy, Apache, HAProxy; read-only analysis, report of unsupported features | Importers never drop a setting silently, shown on real configurations |
| **M7 Performance** (done) | Benchmarks, compression, caching, HTTP/3 if its library is ready, long-running tests | Results with a reproducible method are published |
| **M8 Release 1.0** (current) | Packages, signed images, software bill of materials, upgrade and restore tests, independent security review | Review findings are resolved |

## Differences from the original plan

- **Crypto policy in M1 instead of the security phase.** The first TLS connection
  already has to follow the policy.
- **HTTP/2 in M1 instead of the performance phase.** `hyper` provides it together
  with HTTP/1.1.
- **systemd and container in M2 instead of the release phase.** They influence
  rights and paths, and early users need them.
- **GUI separate from the API.** The API has to be complete without it.
- **M7 without HTTP/3.** On 2026-12-16 `h3` 0.0.9 still called itself very experimental, so
  by ADR-0009 HTTP/3 waits. It is checked again before release 1.0.

## Next task: software bill of materials

**Goal.** Every build in CI lists the crates, npm packages and system packages that end up
in the executable and the container image, in a standard format, so that users can check
them for known vulnerabilities. Needs a decision on format and tools first.

## Documents that follow with their feature

`QUICKSTART.md`, `CONFIGURATION.md`,
`SUPPORT.md` and `CHANGELOG.md` are written when there is something to describe.
