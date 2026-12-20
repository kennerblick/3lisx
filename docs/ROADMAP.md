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

## Next task: independent security review

**Goal.** People outside the project examine 3lisx, starting from
[SECURITY_REVIEW.md](SECURITY_REVIEW.md), and their findings are resolved. Who reviews is a
decision of the maintainer.

## Faster, after the review

What is missing for "especially fast", in this order. None of it is promised, each needs a
measurement before and after ([PERFORMANCE.md](PERFORMANCE.md)).

| Step | Why | Why not yet |
| --- | --- | --- |
| Less work for each request | Small answers are where 3lisx is behind NGINX, and the time goes into user space: log, headers, allocations, changes between threads | Needs a profile for each step, small gains |
| Files without a copy (`sendfile`, `splice`) | Large files cost several copies and a change of threads for each 64 KiB | Only helps without TLS, or with TLS in the kernel. That gives the kernel the keys, and `hyper` has no interface for it. Reading with `io_uring` is the alternative |
| HTTP/3 | Faster over bad networks, because lost packets only stop one stream | The library `h3` calls itself experimental ([ADR-0009](DECISIONS.md#adr-0009-http3-comes-late)). UDP also needs limits of its own against false addresses |
| OCSP stapling | Saves browsers a question to the authority | Probably never: [Let's Encrypt switched OCSP off](https://letsencrypt.org/2025/08/06/ocsp-service-has-reached-end-of-life) on 2025-08-06 and uses lists of revoked certificates. Only useful with other authorities |

## Documents that follow with their feature

`QUICKSTART.md`, `CONFIGURATION.md`,
and `SUPPORT.md` are written when there is something to describe.
