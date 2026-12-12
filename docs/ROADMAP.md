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

## Next task: first server

**Goal.** `3lisx run <config>` serves the sites of a configuration and forwards
requests to one backend.

**Modules.** New crate `crates/proxy`; `crates/cli` starts it.

**Implementation.**

1. Run all checks of `3lisx check` and refuse to start on errors.
2. Bind the listeners, IPv6 sockets IPv6-only, and serve HTTP/1.1 and HTTP/2 with
   `hyper` and the TLS profiles from `crates/tls`.
3. Select certificate, site and route by the rules in
   [ARCHITECTURE.md](ARCHITECTURE.md#data-model). Unknown hosts get status 421.
4. Support the actions `upstream` and `redirect`. Static files follow in M2, until
   then `root` is refused at start.
5. Rebuild requests for the backend: no hop-by-hop headers, fresh `X-Forwarded-*`.
6. Timeouts and limits with safe defaults, JSON logs, orderly shutdown.

**Tests.** Real connections in one test process: routing, redirects, streaming of
large bodies, timeouts and limits, unreachable backend. Raw sockets for request
smuggling: conflicting or duplicate lengths, malformed chunks.

**Finished when** CI passes and `curl` reaches a backend through HTTPS with both
HTTP versions.

**Open points.** Default values for timeouts and limits have to be chosen and
documented. How several certificates per listener are selected by server name is
part of this task, `crates/tls` supports one so far.

## Documents that follow with their feature

`INSTALLATION.md`, `QUICKSTART.md`, `CONFIGURATION.md`, `API.md`, `MIGRATION.md`,
`SUPPORT.md` and `CHANGELOG.md` are written when there is something to describe.
