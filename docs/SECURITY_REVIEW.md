# Material for a security review

For people who examine 3lisx independently. Version 1.0.0 waits for their findings
([SECURITY.md](SECURITY.md#review)). It is a starting point, not a result: nothing here has
been checked by outsiders yet.

## What to examine

- The commit or release that the maintainer names. [INSTALLATION.md](INSTALLATION.md) shows
  how to build it, [TESTING.md](TESTING.md#run-the-checks-locally) how to run all tests.
- Rust, edition 2024. The stages below can be examined one after the other. Lines of code
  without tests, comments and blank lines:

  | Stage | Crates | Lines |
  | --- | --- | --- |
  | 1. Server, reachable from the internet | `proxy`, `tls`, `config`, `certs`, `control`, `cli` | 10,400 |
  | 2. Management, meant for `127.0.0.1` | `admin`, `scan`, and the GUI in `web/` | 3,100, and TypeScript |
  | 3. Migration assistant, runs as root when an administrator starts it | `migrate` | 800 |
  | Not needed for a first review | `import`, `survey` | 13,900 |

  The last two rows belong only to the separate program `3lisx-migrate`. The server contains
  none of their code, and what they write has to pass the same check as every configuration.
- 263 crates in `Cargo.lock`, 172 of them in the server with its management, two npm packages in the GUI (React); the
  [bill of materials](DECISIONS.md#adr-0033-software-bill-of-materials) lists them.
- **Most of the code, tests and documents were written by an AI system** (Claude), with a
  person deciding the architecture and accepting each change. Reviewers should not assume
  that a person has read every line.

## How it is built

Two processes with their own users ([ARCHITECTURE.md](ARCHITECTURE.md)):

| Process | User and rights | Talks to |
| --- | --- | --- |
| Server, `3lisx run` | `elisx`, only `CAP_NET_BIND_SERVICE`, systemd sandbox | Clients on the listeners, backends, the ACME authority; reads keys; owns the control socket |
| Management, `3lisx admin` | `elisx-admin`, no capabilities, cannot read private keys | Browsers and programs over HTTPS on `127.0.0.1:9443`; the server only through the control socket |

Trust boundaries, from the outside in:

1. **Clients on the internet → server.** HTTP/1.1 and HTTP/2 over TLS 1.3 or plain HTTP.
2. **Backends → server.** Answers of backends are not trusted either.
3. **ACME authority → server.** Its answers and the challenge requests.
4. **Browsers and programs → management.** Login, sessions, tokens, roles.
5. **Management → server.** The Unix control socket, group `elisx-control`, only for root and two users.
6. **Files → both.** Configuration, keys, foreign configurations given to the importers.

## Where we would look first

Ordered by what an attacker on the internet reaches without any account.

| Area | Why | Code | Tests |
| --- | --- | --- | --- |
| Request parsing and forwarding | Smuggling, header injection, forged addresses; `hyper` parses, 3lisx rebuilds the request | `proxy/src/handler.rs`, `forward.rs`, `headers.rs`, `backend.rs` | `smuggling.rs`, `forwarding.rs`, `hostile_backend.rs`, fuzz `headers`, `authority` |
| Scripts through FastCGI | Running other files, forged parameters, hostile answers | `proxy/src/scripts.rs`, `proxy/src/backend/fastcgi/` | `fastcgi.rs`, `packaging/test/php.sh` |
| Paths and static files | Leaving the web root through encodings, links, hidden files | `proxy/src/routing.rs`, `files/` (opened with `cap-std`) | `files.rs`, fuzz `route_path` |
| Host names and TLS | A site reached with another site's certificate or session; the TLS policy | `proxy/src/listener.rs`, `crates/tls` | `https.rs`, TLS tests against OpenSSL, fuzz `certificate` |
| Login for sites | A request passes without a yes, or with a forged name ([ADR-0036](DECISIONS.md#adr-0036-login)) | `proxy/src/login.rs`, `handler.rs`, `routing.rs`, `config/src/validate/login.rs` | `login.rs` in `proxy/tests`, fuzz `route_path`, `packaging/test/login.sh` against Authelia |
| Cache | One visitor's answer served to another; the rules of what is kept ([ADR-0032](DECISIONS.md#adr-0032-cache)) | `proxy/src/cache.rs` | `cache.rs` |
| Compression | BREACH when a site compresses backend answers ([ADR-0031](DECISIONS.md#adr-0031-compression)) | `proxy/src/compression/` | `compression.rs` |
| Resource limits | Slow clients, HTTP/2 floods, large bodies, many connections | `limits.rs`, `gate.rs`, `clients.rs`, `throttle.rs`, `backend/slots.rs`, `pace.rs`, `upload.rs`, `delivery.rs`, `connection.rs` | `limits.rs`, `overload.rs`, `http2_attacks.rs` |
| Management API and GUI | Login, sessions, second factor, CSRF, roles, Content Security Policy | `crates/admin/src` | `roles.rs`, `login.rs`, `second_factor.rs`, `admin.rs`, `management_limits.rs`, `openapi.rs`, browser tests in `web/tests` |
| Control socket | Rights of local users, conflicting changes | `cli/src/control.rs`, `cli/src/control/socket.rs` | `control.rs` |
| ACME | Answers of the authority, storage of account and certificate keys | `crates/certs` | `acme.rs` against Pebble, `schedule.rs` |
| Migration assistant | Runs as root, stops and starts services, writes to `/etc/3lisx` ([ADR-0054](DECISIONS.md#adr-0054-what-the-migration-assistant-trusts)) | `crates/migrate` | `switch.rs`, `trial.rs`, `migrate.sh` |
| Importers | Parse foreign configuration files given by an operator, not part of the server | `crates/import` | `crates/migrate/tests/import`, `crates/import/tests`, six fuzz targets |
| Packaging | Rights in systemd, the container and the Debian package | `packaging/` | `service.sh`, `container.sh`, `deb.sh`, `upgrade.sh` |

## What already exists

- [Threat model](SECURITY.md#threat-model) and the [TLS policy](SECURITY.md#tls-and-post-quantum-policy).
- [Known attacks](KNOWN_ATTACKS.md) on NGINX and Apache since 2021, each with the test
  that sends it to 3lisx.
- [Decisions](DECISIONS.md) with the options that were not taken.
- In CI for every change: Clippy with `unwrap`, `expect` and `panic` forbidden, `unsafe`
  forbidden by a lint, all tests, CodeQL for Rust, TypeScript and the workflows,
  `cargo-deny` and `npm audit`, an image scan with Grype, eleven fuzz targets for a short time.
- A four-hour run under load with changes of configuration and certificate
  ([TESTING.md](TESTING.md#long-running-test)).

## Known gaps and accepted risks

- **Backends decide what is cached.** A personal page sent with `max-age` and without
  `private` reaches other visitors of a site with `cache = true`.
- **Secrets in queries** are hidden in the log by the name of their parameter. Others are
  logged, unless a site has `log_query = false`.
- **Log lines get lost** when more than 16 MiB wait for an output. An attack can cause that to
  hide other lines; `elisx_log_lines_lost_total` shows it.
- **BREACH** for sites with `compress_backend = true`.
- **Administrators of the management** can publish every file that the server can read.
- **The management database** holds the secrets of authenticator apps in readable form;
  its backups need the same care as keys.
- **Guessing passwords** is slowed for each address and each user. Many addresses still get about two
  attempts in a second, so the management should not be public.
- **Users of the same machine** can occupy the connections of `127.0.0.1` to the management. The
  sites and the command line go on working.
- **Attacks from many addresses** can use all connections or all requests, and then nobody else gets an
  answer ([KNOWN_ATTACKS.md](KNOWN_ATTACKS.md#known-gaps)). The memory stays below the limit of the
  service in the [attacks that were measured](PERFORMANCE.md#memory-under-attack). Others are possible.
- **Code in C** below Rust: `aws-lc-rs` for all cryptography, and the C library. `unsafe`
  is forbidden only in this repository, not in its dependencies.
- **Fuzzing** runs for minutes in CI, not for days.
- **Not covered by design:** an attacker with root rights on the server, attacks that fill
  the network link.

## Findings

### Before the external review

Claude, the same AI system that wrote most of the code, also looked for weaknesses in it. That
does not replace a review by people. Each finding was checked against the code and has a test that fails
without the change, as far as it can be tested. The attacks are in [KNOWN_ATTACKS.md](KNOWN_ATTACKS.md).

| Finding | Fixed in |
| --- | --- |
| No login in front of a site, and paths that a backend reads differently than 3lisx | [#69](https://github.com/kennerblick/3lisx/pull/69) |
| Logs that fail2ban and monitors cannot read, secrets in queries | [#70](https://github.com/kennerblick/3lisx/pull/70) |
| PHP files delivered as text, no way to run scripts | [#71](https://github.com/kennerblick/3lisx/pull/71), [#72](https://github.com/kennerblick/3lisx/pull/72), [#73](https://github.com/kennerblick/3lisx/pull/73), [#74](https://github.com/kennerblick/3lisx/pull/74) |
| One client could occupy a backend, all requests or the TLS handshakes, or keep requests open | [#81](https://github.com/kennerblick/3lisx/pull/81) |
| Operators could become administrators and publish private keys | [#82](https://github.com/kennerblick/3lisx/pull/82) |
| Certificates exchanged between check and use, expired or weak new ones | [#83](https://github.com/kennerblick/3lisx/pull/83) |
| Cache: answers for one visitor given to others, memory beyond its limit | [#84](https://github.com/kennerblick/3lisx/pull/84) |
| Management: guessing and locking out, no entry in the audit log, SSRF, control socket | [#85](https://github.com/kennerblick/3lisx/pull/85) |
| Importers and survey without limits, installer without proof of origin, readable configuration | [#86](https://github.com/kennerblick/3lisx/pull/86) |
| Any port in `Host`, endless answers to checks, documents that promised too much | [#87](https://github.com/kennerblick/3lisx/pull/87) |
| Answers that nobody reads used more memory than the service may have | [#88](https://github.com/kennerblick/3lisx/pull/88) |

Meta Muse, another AI system, reviewed the code after that. It does not replace a review by people
either. The same rules apply to its findings:

| Finding | Fixed in |
| --- | --- |
| Migration assistant: forged records, links followed as root, a trial with fewer restrictions | [#91](https://github.com/kennerblick/3lisx/pull/91) |
| Names of users from clients without a login or with a dot, other spellings of protected paths, answers of one site in the cache of another | [#92](https://github.com/kennerblick/3lisx/pull/92) |
| Hidden files and source code behind links or in another site, named pipes, endless messages of scripts, foreign sockets | [#93](https://github.com/kennerblick/3lisx/pull/93) |
| TLS handshakes and compression that keep visitors waiting, threads for large files, operators without pause, sessions without end | [#94](https://github.com/kennerblick/3lisx/pull/94) |
| Certificates of the authority without a trusted root or with further names, keys that the group can change, an expired certificate of the management | [#95](https://github.com/kennerblick/3lisx/pull/95) |
| Encoded secrets in the log, links and pipes as logs, importer and assistant, audit log when the client leaves, documents | [#96](https://github.com/kennerblick/3lisx/pull/96) |

### From the external review

None yet.

Please report them privately, as described in
[SECURITY.md](SECURITY.md#reporting-a-vulnerability), with the commit, the steps and what
an attacker gains. Each finding gets an issue once it is fixed, and a test that would have
found it.
