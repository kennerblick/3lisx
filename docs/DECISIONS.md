# Architecture decisions

One section per decision. The maintainer accepted 0001 to 0013 on 2026-12-12
0014 to 0024 on 2026-12-13, 0025 to 0030 on 2026-12-14, 0031 on 2026-12-15, 0032 to
0035 on 2026-12-16, 0036 on 2026-12-18, 0037 to
0043 on 2026-12-19, 0053 on 2026-12-20.
Proposed decisions are not implemented before they are accepted. Accepted decisions are
not rewritten; a new one replaces them.

| ADR | Decision | Status |
| --- | --- | --- |
| [0001](#adr-0001-rust) | Rust | Accepted |
| [0002](#adr-0002-licence) | Apache-2.0 | Accepted |
| [0003](#adr-0003-technical-name-elisx) | Technical name `elisx` | Accepted |
| [0004](#adr-0004-http-stack) | `hyper` and Tokio | Accepted |
| [0005](#adr-0005-tls-stack) | `rustls` with `aws-lc-rs` | Accepted |
| [0006](#adr-0006-configuration-file-as-source-of-truth) | TOML file as source of truth | Accepted |
| [0007](#adr-0007-separate-management-process) | Separate management process | Accepted |
| [0008](#adr-0008-sqlite-for-management-data) | SQLite, no PostgreSQL for now | Accepted |
| [0009](#adr-0009-http3-comes-late) | HTTP/3 late and optional | Accepted |
| [0010](#adr-0010-english-as-project-language) | English as project language | Accepted |
| [0011](#adr-0011-acme-library) | `instant-acme` for automatic certificates | Accepted |
| [0012](#adr-0012-storage-of-acme-keys) | ACME keys in files that only the core can read | Accepted |
| [0013](#adr-0013-proof-of-domain-control) | HTTP-01 first, no wildcards | Accepted |
| [0014](#adr-0014-who-writes-the-configuration-file) | The management process writes the configuration file | Accepted |
| [0015](#adr-0015-rights-of-the-management-process) | The management process has its own user | Accepted |
| [0016](#adr-0016-certificate-of-the-management-address) | It creates its own certificate at first | Accepted |
| [0017](#adr-0017-library-for-the-api) | `axum` for the API | Accepted |
| [0018](#adr-0018-names-of-sites) | Sites may have a unique name | Accepted |
| [0019](#adr-0019-how-the-gui-is-built-and-delivered) | GUI with React and TypeScript, part of the executable | Accepted |
| [0020](#adr-0020-passwords-and-sessions) | Argon2id, sessions in the management database | Accepted |
| [0021](#adr-0021-limit-for-requests) | Requests per client, configured for each site, off by default | Accepted |
| [0022](#adr-0022-limit-for-the-size-of-bodies) | Bodies of requests up to 100 MiB, configurable for each site | Accepted |
| [0023](#adr-0023-headers-in-responses) | Response headers for each site, none by default | Accepted |
| [0024](#adr-0024-security-checks) | On request, only own sites, ordinary requests from the server | Accepted |
| [0025](#adr-0025-second-factor) | Codes of authenticator apps, optional for each user | Accepted |
| [0026](#adr-0026-import-from-nginx) | A command that only reads and reports, doubtful sites are commented out | Accepted |
| [0027](#adr-0027-import-from-traefik) | From files of Traefik and Compose, without access to Docker | Accepted |
| [0028](#adr-0028-import-from-caddy) | From the Caddyfile, not from JSON | Accepted |
| [0029](#adr-0029-import-from-apache) | Files named `.htaccess` are found, but not translated | Accepted |
| [0030](#adr-0030-import-from-haproxy) | Only conditions for host, path and HTTPS are translated, TCP is only reported | Accepted |
| [0031](#adr-0031-compression) | Compression of files and, if a site wants it, of backend answers | Accepted |
| [0032](#adr-0032-cache) | Answers of backends in memory, only if the site and the backend want it | Accepted |
| [0033](#adr-0033-software-bill-of-materials) | CycloneDX from the image with Syft, crates stored in the executable | Accepted |
| [0034](#adr-0034-releases) | GitHub Releases and ghcr.io, signed without keys, published by a tag of the maintainer | Accepted |
| [0035](#adr-0035-moving-to-3lisx) | Survey from outside, assistant with switch-over only after confirmation, undo, installer from the release | Accepted |
| [0036](#adr-0036-login) | Ask a login server for every request, refuse ambiguous paths | Accepted |
| [0037](#adr-0037-logs) | JSON or the formats of NGINX, queries without known secrets, no waiting for the disk | Accepted |
| [0038](#adr-0038-exact-paths-and-endings-in-routes) | `exact` and `ending`, the longest path wins, PHP is never delivered as text | Accepted |
| [0039](#adr-0039-fastcgi) | Own code for FastCGI, only existing scripts, no `PATH_INFO` | Accepted |
| [0040](#adr-0040-limits-against-overload) | Limits for requests at a time, slow clients and handshakes, on by default | Accepted |
| [0041](#adr-0041-only-administrators-activate) | Only administrators activate configurations and learn about files | Accepted |
| [0042](#adr-0042-certificates-in-force) | Certificates are used as they were checked, expired automatic ones not at all | Accepted |
| [0043](#adr-0043-no-tls-alpn-01-for-now) | Automatic certificates only with HTTP-01, not with TLS-ALPN-01 | Accepted |
| [0044](#adr-0044-memory-and-order-of-the-cache) | The cache is limited by the memory it really needs | Accepted |
| [0045](#adr-0045-slower-instead-of-locked-out) | Wrong passwords make logins slower, they lock nobody out | Accepted |
| [0046](#adr-0046-what-the-audit-log-guarantees) | No change without an entry in the audit log, which nobody can fill | Accepted |
| [0047](#adr-0047-who-may-use-the-control-socket) | The control socket only listens to root, the server and the management | Accepted |
| [0048](#adr-0048-security-checks-stay-on-the-machine) | Security checks connect to the own listeners, not to names | Accepted |
| [0049](#adr-0049-what-the-installer-promises) | The installer of one line needs proof of who built the package | Accepted |
| [0050](#adr-0050-rights-and-limits-of-the-services) | Directories only for the server and the management, limits for both services | Accepted |
| [0051](#adr-0051-port-in-the-host) | Only the port of the listener or the usual one in `Host` | Accepted |
| [0052](#adr-0052-pauses-within-an-answer) | `idle_seconds` for a route, pings do not count | Accepted |
| [0053](#adr-0053-tls-profile-hybrid-p384) | TLS profile `hybrid-p384`: hybrid groups and P-384, no X25519 alone | Accepted |
| [0054](#adr-0054-what-the-migration-assistant-trusts) | `3lisx-migrate` only trusts its own record, the trial has the restrictions of the service | Accepted |
| [0055](#adr-0055-what-backends-could-misread) | Usual headers with names of users always removed, spellings of protected paths refused, sites share no cached answers | Accepted |
| [0056](#adr-0056-files-behind-links) | Links, other sites and foreign sockets show no hidden files, source code or requests | Accepted |
| [0057](#adr-0057-limits-for-processors-and-operators) | Limits for processors and operators | Accepted |
| [0058](#adr-0058-whom-automatic-certificates-must-come-from) | Automatic certificates only from roots of the system or of `roots` | Accepted |
| [0059](#adr-0059-importers-as-features) | Importers of Caddy, HAProxy and Traefik as features, all in releases | Accepted |

## ADR-0001: Rust

**Context.** The core parses untrusted input, holds private keys and must be fast.

| Option | Assessment |
| --- | --- |
| Rust | Memory safety without a garbage collector, mature HTTP and TLS libraries. Steeper learning curve, slower builds. |
| Go | Simple, good standard library, used by Caddy and Traefik. Garbage collection, less control over memory and TLS. |
| C, C++ | Highest control, used by NGINX and HAProxy. Memory errors are a permanent risk. |

**Decision.** Rust, with `unsafe` forbidden in this repository.

## ADR-0002: Licence

**Context.** Changing a licence later needs the consent of all contributors, so
this must be settled before the first outside contribution.

| Option | Assessment |
| --- | --- |
| Apache-2.0 | Permissive with an explicit patent grant, well known in companies. Others may build closed products from it. |
| MPL-2.0 | Changes to existing files must stay open, combination with closed code is allowed. Less common, slightly more effort for users. |
| AGPL-3.0 | Strongest protection against closed hosted versions. Many companies forbid it. |

**Decision.** Apache-2.0. Infrastructure software depends on wide adoption,
and the patent grant matters for cryptography. MPL-2.0 is the better choice if
modifications of 3lisx itself should remain open.

## ADR-0003: Technical name elisx

**Context.** `3lisx` starts with a digit. Cargo package names, shell environment
variables and Linux user names must not.

**Decision.** The product, the executable and the directories are called `3lisx`.
Where a digit is not allowed, the name is `elisx`: crates `elisx-*`, system user
`elisx`, variables `ELISX_*`.

## ADR-0004: HTTP stack

| Option | Assessment |
| --- | --- |
| `hyper` with Tokio | Widely used HTTP/1.1 and HTTP/2 implementation, small API. Load balancing, health checks and caching must be built. |
| Pingora | Proxy framework from Cloudflare with pooling, load balancing and caching. Faster start, but it prescribes process model, configuration and TLS integration. Version 0.9, API still changing. |
| Own parser | Rejected. High risk of request smuggling. |

**Decision.** `hyper`. Atomic activation, the crypto policy and process separation
are core features and need control over these layers.

**Consequence.** More own code. If load balancing and caching turn out to be too
expensive in M2, Pingora's separate crates are to be evaluated first.

## ADR-0005: TLS stack

| Option | Assessment |
| --- | --- |
| `rustls` with `aws-lc-rs` | Memory-safe TLS, no obsolete protocols at all, all three hybrid groups and ML-DSA present. A FIPS variant exists. Needs a C compiler. |
| `rustls` with `ring` | Simpler build, but no ML-KEM |
| OpenSSL 3.5 or later | Post-quantum support and the largest feature set. C code, many obsolete options that must be switched off, depends on the system version. |

**Decision.** `rustls` with `aws-lc-rs` as the only TLS stack. The dependency
policy in `deny.toml` blocks OpenSSL bindings.

**Consequence.** TLS 1.2 is compiled in for the `compatibility` profile. The other
profiles must select TLS 1.3 explicitly, and a test must prove it.

## ADR-0006: Configuration file as source of truth

| Option | Assessment |
| --- | --- |
| File | Readable, works with Git and Ansible, the core needs no database. The GUI has to write files. |
| Database | Easier for the GUI. Harder to review and automate, the core depends on the database. |
| Both | Two truths that drift apart. Rejected. |

**Decision.** One TOML file with a schema version. GUI and API create new versions
of it. TOML was preferred to YAML because it has fewer surprises with types and
indentation, and to an own language because that would need an own parser.

**Consequence.** Comments that a person wrote must survive edits by the GUI. This
needs a format-preserving editor (`toml_edit`) in M3.

## ADR-0007: Separate management process

| Option | Assessment |
| --- | --- |
| One process | Simplest. A flaw in the GUI or API exposes private keys and can stop traffic. |
| Two processes, one executable | Clear security boundary, core runs alone. Needs a protocol on a Unix socket. |

**Decision.** Two processes. The boundary is hard to add later. The container setup
runs two containers from the same image with a shared socket.

## ADR-0008: SQLite for management data

**Decision.** SQLite stores users, tokens and the audit log. It needs no extra
service and fits a single instance. PostgreSQL is useful only when several
instances share their management, which is not planned before 1.0. There will be no
abstraction layer in advance.

## ADR-0009: HTTP/3 comes late

**Context.** `quinn` (QUIC) is usable, but `h3` 0.0.9 describes itself as very
experimental.

**Decision.** HTTP/3 follows in M7 as a build feature that is off by default, and
only if the library has matured by then. Listeners are designed so that a UDP
socket can be added.

## ADR-0010: English as project language

**Decision.** Code, documentation, issues and commits are in English to reach an
international community. The GUI will be translatable, with English and German
first.

## ADR-0011: ACME library

**Context.** Certificates get shorter: public CAs may issue at most 100 days from March
2027 and 47 days from March 2029
([Let's Encrypt](https://letsencrypt.org/docs/profiles/)). Renewal must follow the CA's
suggestion (ARI). Such renewals are also
[exempt from rate limits](https://letsencrypt.org/docs/rate-limits/).

| Option | Assessment |
| --- | --- |
| `instant-acme` 0.8.6 | Protocol only: accounts, orders, ARI, certificate profiles. Works with `aws-lc-rs`, accepts an own HTTP client, tests itself against Pebble. Timing and storage must be built. Account keys only P-256. |
| `rustls-acme` 0.15.4 | Complete solution with storage and renewal, HTTP-01 and TLS-ALPN-01. No ARI. Brings its own HTTP client. |
| `tokio-rustls-acme` 0.11.0 | Like `rustls-acme` for Tokio. No ARI, no HTTP-01. |
| Own implementation | No dependency. Much security-relevant code without a benefit. |

**Decision.** `instant-acme`, without its default HTTP client. Requests to the CA go
through the client that 3lisx already has, so the TLS policy applies there as well and
no second way to verify certificates is added.

**Consequence.** When to renew, retry and activate is own code. It is small, but needs
tests with a controlled clock. Account keys are classical P-256 until the ACME servers
and the library offer more.

## ADR-0012: Storage of ACME keys

**Context.** Two kinds of private keys arise. The account key can request and revoke
certificates for all domains of the account. The certificate key lets someone
impersonate the site. Renewal happens without a person, so the core must be able to
read both at any time.

| Option | Assessment |
| --- | --- |
| Files, readable only by the core | Simple, easy to back up and to inspect. Whoever is `root` or the core can read them. |
| Encrypted files | Protects copies and backups. The passphrase must lie next to them, or someone must enter it at every start. |
| SQLite | Belongs to the management process, which must never see keys (ADR-0007). |
| Hardware or external key store | Best protection, needs extra equipment or services. |

**Decision.** Files below `/var/lib/3lisx/acme/`, owned by the user `elisx`. Directories
have mode 0700, files 0600. 3lisx refuses to use them if others have access. Files are
written completely under another name and then renamed, so that a crash leaves either the
old or the new state.

- One account per ACME directory, created on first use.
- Every renewal creates a new certificate key, always ECDSA P-384, because all TLS
  profiles allow it.
- The previous certificate stays until its successor is active.
- Keys never appear in logs, the API or the configuration.

**Consequence.** Backups of `/var/lib/3lisx` contain private keys and must be protected
accordingly. A hardware key store can be added later without changing the files.

## ADR-0013: Proof of domain control

**Context.** The CA checks that the server controls a domain.
[Let's Encrypt's methods](https://letsencrypt.org/docs/challenge-types/) differ in their
requirements:

| Option | Assessment |
| --- | --- |
| HTTP-01 | Needs port 80, which a redirect to HTTPS usually has open anyway. No wildcards. |
| TLS-ALPN-01 | Needs only port 443, but a special certificate during the handshake. No wildcards. |
| DNS-01 | Supports wildcards. Needs access to the DNS provider, each with its own API, and a powerful secret on the server. |
| DNS-PERSIST-01 | One permanent DNS record instead of access to DNS. [Not in production yet](https://community.letsencrypt.org/t/dns-persist-01-deployment-status-and-timeline/246468) as of June 2026. |

**Decision.** HTTP-01 first. Wildcard certificates come from files until DNS-PERSIST-01
is available; DNS-01 with provider APIs is only reconsidered if that fails.

- HTTP listeners answer a challenge before routing, but only for a token that 3lisx is
  waiting for. All other requests are routed as usual.
- The check reports an error if a certificate with a wildcard host is to be obtained
  automatically, and a warning if there is no HTTP listener on port 80.
- ACME is off by default. The configuration names the ACME directory and contains an
  explicit agreement to the CA's terms. 3lisx never agrees on its own.

**Until the first certificate exists**, TLS handshakes for this site are refused. All other
sites and HTTP work normally. A self-signed placeholder was rejected, because it teaches
people to ignore warnings. Not starting at all was rejected, because HTTP-01 needs a
running server.

Planned configuration, names may still change:

```toml
[acme]
directory = "https://acme-v02.api.letsencrypt.org/directory"
terms_of_service_agreed = true

[[certificate]]
name = "example"
acme = true          # instead of chain and key
```

## ADR-0014: Who writes the configuration file

**Context.** What somebody activates with the API or GUI has to survive a restart, so it
must get into `/etc/3lisx/config.toml`. So far only a person writes this file and the core
can only read it.

| Option | Assessment |
| --- | --- |
| Management process | The core, which faces the internet, gets no right to write. One file stays the only truth. The management process needs the right to write to `/etc/3lisx`. |
| Core | One place less. Whoever takes over the core could change the configuration permanently. |
| Copy in `/var/lib/3lisx` | `/etc` stays untouched. Two files that drift apart, against ADR-0006. |

**Decision.** The management process writes the file, in this order:

1. Write the new configuration next to the old file.
2. Let the core check and activate it over the control socket.
3. Only after that succeeded, replace the old file.

**Consequence.** If the management process crashes between steps 2 and 3, the core runs
with a configuration that the next restart does not use. The management process can notice
this, because the control socket names the hash of the active configuration. Whoever takes
over the management process can change the configuration, but still not read private keys.

## ADR-0015: Rights of the management process

| Option | Assessment |
| --- | --- |
| Own user | A flaw in the API does not expose private keys. One more user and group to set up. |
| User of the core | Simplest. Makes the separation from ADR-0007 worthless, because both could read the same files. |

**Decision.** The user `elisx-admin`, set up like this:

- It belongs to the group `elisx-control`, which may use the control socket.
- The directory `/etc/3lisx` belongs to the group `elisx-admin`, so the management can
  replace the configuration file. It is not a member of `elisx` and cannot read keys.
- Database and certificate are in `/var/lib/3lisx-admin`, which the core cannot read.

**Change on 2026-12-19.** Other users can no longer read the directory
([ADR-0050](#adr-0050-rights-and-limits-of-the-services)).

**Consequence.** The configuration file is readable for all local users. That is acceptable
because it contains no secrets, only paths to them. Whoever takes over the management can
also place files and links in `/etc/3lisx`. Root should therefore replace files there with
`install` or `mv` and not write through existing ones.

## ADR-0016: Certificate of the management address

| Option | Assessment |
| --- | --- |
| Created at the first start | Encrypted from the beginning without preparation. Browsers warn at the first visit. |
| Always a certificate of the user | No warning. Before the first use, people need a certificate for an address that is only reachable locally. |
| No encryption on `127.0.0.1` | Simple. Other local users could take over the port while the management is not running, and nobody would notice. |

**Decision.** The management creates a certificate at the first start and logs its
fingerprint. People compare it once. Placing other files in its directory replaces it.

ADR-0013 rejected self-signed certificates for public sites. Here it is acceptable: the
address is only reachable locally by default, few people use it, and they can read the
fingerprint on the same machine.

## ADR-0017: Library for the API

| Option | Assessment |
| --- | --- |
| `axum` | Built on `hyper` and Tokio, which 3lisx uses already, and maintained by the Tokio project. A few more dependencies. |
| Only `hyper` | No new dependency. Own code for paths, login and errors, which is where security mistakes happen. |
| `actix-web` | Mature. Brings its own HTTP implementation, so there would be two. |

**Decision.** `axum`, only in the management process. The core does not use it.

## ADR-0018: Names of sites

**Context.** Programs and the GUI should change one site without sending the whole
configuration, so they must be able to address it. Host names are not suitable: the same
host often has one site for HTTP and one for HTTPS.

| Option | Assessment |
| --- | --- |
| Optional `name` | Every existing configuration stays valid. Sites without a name can only be changed in the file. |
| Required `name` | Uniform. Makes every existing configuration invalid and needs schema version 2. |
| Position in the file | No change of the schema. Any other edit shifts the positions, so the wrong site could be changed. |

**Decision.** Sites may have a unique `name`, schema version 1 stays. The API changes the
text of the file with `toml_edit`, as planned in ADR-0006, and then activates the whole
configuration like any other.

**Consequence.** Older versions of 3lisx refuse a configuration with names of sites. A name
is given in the file or with `PUT /config`, the API for single sites cannot rename.

## ADR-0019: How the GUI is built and delivered

| Option | Assessment |
| --- | --- |
| React and TypeScript, part of the executable | Suitable for a wizard, comparisons and live figures, and many people can contribute. Building from source needs Node.js, and there are more dependencies to watch. |
| Pages created on the server, little JavaScript | Few dependencies, no Node.js. The GUI would not use the public API, so its rules would exist twice, and interactive pages become laborious. |
| Separate web server for the GUI | Can be updated on its own. One more service, versions that may not fit each other, and requests between two origins. |

**Decision.** React and TypeScript in `web/`. The finished files become part of the `3lisx`
executable, and the management process serves them. Nothing is loaded from the internet, so a
strict Content Security Policy is possible. The GUI uses only the public API.

**Consequence.** Users still install one file. Whoever builds it needs Node.js, also for the
container image. CI has to check the JavaScript dependencies as well.

## ADR-0020: Passwords and sessions

**Context.** People log in with a browser. Stolen copies of the database must not give
access, and an administrator must be able to end access at once.

Passwords:

| Option | Assessment |
| --- | --- |
| Argon2id, crate `argon2` | First choice of [OWASP](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html). Each check needs 19 MiB, so the number at a time must be limited. |
| bcrypt, scrypt | Proven, but only recommended where Argon2id is not available. |
| Login with another service (OpenID Connect) | No passwords in 3lisx. Needs such a service, so it can only be an addition. |

Sessions:

| Option | Assessment |
| --- | --- |
| Random key, its hash in the database | Can be ended at once, survives a restart. One read per request. |
| Signed token without storage (JWT) | No read. Cannot be ended before it expires without storing something after all. |

**Decision.** Argon2id with 19 MiB, two passes and one lane. Sessions have a random key of
256 bits in a cookie and end after an hour without requests, or after 12 hours. The first
user is created on the command line, which prints a random password. There is no default
password and no page to create the first user, because a stranger could be faster.

**Consequence.** Five wrong passwords block an address for 15 minutes. People who share an
address, for example behind a proxy, are blocked together. Already open sessions, tokens and
the command line keep working. [ADR-0045](#adr-0045-slower-instead-of-locked-out) adds a delay for
each user, and replaces the block for the machine itself.

## ADR-0021: Limit for requests

**Context.** A single client can keep a backend busy with many cheap requests over few
connections. How many requests are normal depends on the site: a page with many images
needs more than an API.

| Option | Assessment |
| --- | --- |
| For each site, off without an entry | Fits the site. Has to be switched on. |
| One default for all sites | Protects everybody. Behind another proxy all visitors share one address, so a value that helps would lock them out. |
| For each route | Could protect a login more strictly. More to configure and to explain, can be added later. |

**Decision.** A site can have `limit = { requests_per_second = 20, burst = 100 }`. Requests
are counted for each client address, IPv6 addresses of the same /64 network together.
Further requests get status 429. The counters are only kept in memory.

**Consequence.** Sites without an entry have no such limit. Earlier builds refuse a
configuration that contains one. Activating a configuration resets the counters, which
allows each client one more burst.

## ADR-0022: Limit for the size of bodies

**Context.** 3lisx passes bodies on without storing them, so their size does not matter for
itself. A backend without its own limit can run out of memory or disk space.

| Option | Assessment |
| --- | --- |
| 100 MiB, configurable for each site | Protects without an entry and is enough for most forms and uploads. Sites with larger uploads need an entry. |
| 1 MiB, like NGINX | Protects more. Already fails with a photo, which is a common cause of errors. |
| No limit without an entry | Nothing stops working. Nobody is protected who does not know the setting. |

**Decision.** A site forwards bodies of up to 100 MiB. `max_body_mib` changes that, there
is no value for "unlimited". Larger requests get status 413.

**Consequence.** Sites that already receive larger uploads need the entry when they update.
Earlier builds refuse a configuration that contains it.

## ADR-0023: Headers in responses

**Context.** Browsers protect a site better if its responses contain certain headers. Not
every backend can send them, and files served by 3lisx have no backend.

| Option | Assessment |
| --- | --- |
| A table of headers for each site, none by default | Works for every header, also future ones. Has to be filled in. |
| Security headers by default | Protects everybody. Browsers remember HSTS for a long time, so a site that gives up HTTPS becomes unreachable. Frame rules break embedded sites. |
| One setting for each known header | Can be checked more strictly. The schema has to follow every new header. |

**Decision.** `[site.headers]` contains names and values. A value replaces the header, an
empty one removes it. Nothing is set without an entry. The GUI offers common security
headers.

**Consequence.** Sites without an entry stay as their backend sends them. A header can only
have one value, so several `Set-Cookie` cannot be added. Headers for single routes and for
requests to backends are not possible. Earlier builds refuse a configuration with the table.

## ADR-0024: Security checks

**Context.** A valid configuration can still leave a site badly protected, and some mistakes
are only visible in what visitors receive.

| Option | Assessment |
| --- | --- |
| Settings and one request per name, from the management process | Needs no other service. Does not see what a firewall does to visitors. |
| Settings only | No connections. Misses headers of backends, wrong DNS entries and broken certificates. |
| External service | Sees the site from the internet. Learns the names of all sites and has to be trusted. |
| Regular checks | Finds changes without a click. Sends requests that nobody asked for. |

**Decision.** An operator starts a check of one site. It judges the settings and asks for the
start page of each name on its listeners. Only names of the active configuration are
allowed, and there are no attack attempts. The result is shown and not stored.

**Consequence.** The management process now opens connections, since
[ADR-0048](#adr-0048-security-checks-stay-on-the-machine) only to the own listeners. Installations
that forbid this to it can still use everything else. Sites without a name in the
configuration cannot be checked, and wildcards are not asked for.

## ADR-0025: Second factor

**Context.** A stolen password gives access to the management until somebody notices.

| Option | Assessment |
| --- | --- |
| Codes of authenticator apps (TOTP, RFC 6238) | Work everywhere and without another service. A false login page can ask for them, and the server must be able to read the shared secret. |
| Passkeys (WebAuthn) | False login pages get nothing. Need a domain name, but the management usually runs on `127.0.0.1`. Can be added later. |
| Codes by mail or text message | Need another service. Both can be redirected. |

Whether it is required:

| Option | Assessment |
| --- | --- |
| Each user decides | Nobody is locked out by an update. An administrator cannot enforce it. |
| Required for everybody | Protects everybody. The first login becomes harder, and a lost phone needs help at once. |

**Decision.** Users can add an authenticator app. SHA-1, six digits and 30 seconds, because
many apps ignore other values; SHA-1 is not weak in this use. HMAC comes from `aws-lc-rs`,
and only the step from its result to six digits is own code, tested with the values of the
RFC. The QR code comes from the crate `qrcodegen`, which has no dependencies. Each code
works once. Ten recovery codes with 100 random bits replace the app, and only their hashes
are stored. `3lisx user remove-second-factor` helps if they are lost as well. Tokens need no
code.

**Consequence.** Whoever steals the database can calculate codes, but still needs the
password. The login tells somebody who knows the password that a code is missing. Five wrong
codes block further codes for this user for 15 minutes, from all addresses, so a thief of
the password can delay its owner. Server and phone need correct clocks. Earlier builds
refuse the database after the update.

## ADR-0026: Import from NGINX

**Context.** Nobody wants to write the configuration of many sites again. 3lisx can do less
than NGINX, so a translation is never complete, and a mistake can publish something that was
protected.

| Option | Assessment |
| --- | --- |
| Own reader for the files, result on the standard output | Works without NGINX and on another machine. The rules of NGINX for files, quotes and inheritance have to be implemented. |
| Output of `nginx -T` | NGINX puts the files together. It has to be installed, and the command needs access to the private keys. |
| Import in the GUI | Easier to use. The management process must not read files of other programs. |

What happens to settings without a counterpart:

| Option | Assessment |
| --- | --- |
| Leave out the location | Requests for it reach the next wider route. A protected `/admin` would become public through the route `/`. |
| Comment out the whole site in that case | Nothing is published by mistake. More work for the person who imports. |
| Refuse the import | Safe, but hardly any real configuration could be imported. |

**Decision.** `3lisx import nginx <nginx.conf>` prints a configuration and changes nothing.
Settings that are translated differently or not at all get a note with file and line. A
location that 3lisx cannot imitate is left out. If another route would answer its requests,
or if an unknown setting concerns the whole server, the site is commented out with the
reason. The import knows which settings are harmless, and treats all others as important.

**Consequence.** Sites with PHP, `rewrite`, conditions or protected areas are usually
commented out. Private keys are not read, so `3lisx check` has to judge them afterwards. The
crate `glob` finds included files.

## ADR-0027: Import from Traefik

**Context.** Traefik collects its routes from several places, most often from the labels of
containers.

| Option | Assessment |
| --- | --- |
| Files of Traefik in YAML and TOML, labels in Compose files | Works without Docker and on another machine. Containers that were started without Compose are missing. |
| Ask Docker for the running containers | Finds all labels. Access to Docker means the rights of root in practice. |
| Ask the API of Traefik | Everything is already combined. It is often switched off or protected, and passwords are part of its answers. |

**Decision.** `3lisx import traefik <file> ...` reads the files that it gets and follows the
rules of [ADR-0026](#adr-0026-import-from-nginx). The crate `saphyr-parser` reads YAML,
because the notes need the numbers of the lines. Variables of Compose end the import, since
their values are unknown. Automatic certificates are translated, but the result is only valid
after a person has agreed to the terms of the certificate authority in it.

A site is also commented out if its wildcard would answer for a host that is missing in the
result. This now applies to NGINX, too.

**Consequence.** Names of containers as backends only work if 3lisx runs in the same Docker
network. Kubernetes and other sources of Traefik are not supported.

## ADR-0028: Import from Caddy

**Context.** People write a Caddyfile, but Caddy itself works with JSON, into which it can
translate every Caddyfile.

| Option | Assessment |
| --- | --- |
| Read the Caddyfile | Works without Caddy, and notes name file and line. The order of the directives and all abbreviations have to be rebuilt. |
| Read JSON | Everything is already in order. Needs Caddy with all its plugins for the translation, and the notes cannot name a line that a person has written. |
| Read both | Twice the work for few users who only have JSON. |

**Decision.** `3lisx import caddy <Caddyfile>` reads the Caddyfile with everything that it
imports and follows the rules of [ADR-0026](#adr-0026-import-from-nginx). Caddy turns on HTTPS
by itself, so the result contains automatic certificates and the redirects from HTTP. As with
Traefik, a person has to agree to the terms of the certificate authority first. Variables of
the environment come from the environment of the command; one that is missing ends the import.

**Consequence.** Who only has JSON cannot import it. If Caddy changes the order of its
directives, the import has to follow.

## ADR-0029: Import from Apache

**Context.** Apache spreads settings over its main configuration and files named `.htaccess`
in the directories of websites. These often contain passwords and redirects.

| Option | Assessment |
| --- | --- |
| Ignore `.htaccess` | Simple, but protected directories could become open. |
| Find `.htaccess`, but do not translate it | Safe and honest. Many websites need work by hand. |
| Translate `.htaccess` | Convenient. Much work and many mistakes, above all with rules of `mod_rewrite`. |

**Decision.** `3lisx import apache <httpd.conf>` reads the main configuration with everything
that it includes and follows the rules of [ADR-0026](#adr-0026-import-from-nginx). It also
looks at the names of all files in the directories of the websites. A site is commented out if
it contains a `.htaccess` that Apache would read, a file that Apache would run, such as
`index.php`, or a file or directory that Apache protects.

The crate `regex` evaluates conditions and patterns of Apache. It needs linear time for every
pattern. Patterns that it does not understand count as if they fit everything.

**Consequence.** The import has to run on the server or where the directories of the websites
are. If it cannot read one, the site is commented out, too. Most websites with PHP need another
solution, because 3lisx does not run programs.

## ADR-0030: Import from HAProxy

**Context.** In HAProxy, conditions decide about everything: which backend answers, who is
refused, and what changes. They can ask for nearly everything, for example addresses,
cookies, counters and the state of servers. HAProxy also forwards TCP without HTTP.

| Option | Assessment |
| --- | --- |
| Translate conditions for host, path and HTTPS | These are the ones that routes of 3lisx can express. Other sites need work by hand. |
| Rebuild as many conditions as possible | 3lisx would need a language for conditions, too. |
| No import | The report alone already shows what is missing for a migration. |

**Decision.** `3lisx import haproxy <haproxy.cfg> ...` follows the rules of
[ADR-0026](#adr-0026-import-from-nginx). It follows the requests for each host through the
rules in the order of HAProxy. A condition for something else counts as unknown: if other
rules would then answer requests that it could have refused or sent elsewhere, the site is
commented out. Sections with `mode tcp` are only reported.

**Consequence.** Sites with address rules, passwords or limits from counters are commented
out. Sections without a host name in their conditions are left out, because 3lisx needs one.
Whoever forwards TCP still needs HAProxy for it.

## ADR-0031: Compression

**Context.** Compressed text reaches browsers faster. Compressing costs time on the server,
and over HTTPS it can reveal secrets: if an answer contains both a secret, such as a token,
and text from the visitor, the size of the compressed answer shows how similar they are
(BREACH). Files do not contain text from visitors, answers of backends can.

| Option | Assessment |
| --- | --- |
| gzip and Brotli | Every browser understands both. Libraries in Rust without C exist for both. |
| Also Zstandard | Not yet understood by all browsers, and its library is written in C. |
| Compress backend answers by default | Fast for everybody, but open to BREACH without a warning. |
| Backends only when a site asks for it | Safe by default, the risk is a deliberate decision. |

**Decision.** Files with text (HTML, CSS, JavaScript, JSON, XML, SVG and other `text/`) are
compressed with Brotli or gzip, whichever the browser prefers, from 1 KiB up to 4 MiB. If a
file with `.br` or `.gz` lies next to the original and is not older, it is sent instead, so
nothing has to be compressed while visitors wait. Requests for a part of a file get it
uncompressed. Answers of backends are only compressed if the site has
`compress_backend = true`, and since [ADR-0044](#adr-0044-memory-and-order-of-the-cache) never if
they are for one visitor.

**Consequence.** Whoever wants backend answers compressed takes the risk of BREACH for that
site, or lets the backend compress. Larger files are sent uncompressed, unless compressed
copies lie next to them. Zstandard can follow when browsers and a library in Rust are ready.

## ADR-0032: Cache

**Context.** A proxy that keeps answers of backends saves them work. A mistake is worse than
a slow site: an answer meant for one visitor, such as a page with an account, must never
reach another. The rules of HTTP for this (RFC 9111, before RFC 7234) are many and easy to
get wrong.

| Option | Assessment |
| --- | --- |
| No cache | Nothing can go wrong, Varnish or a CDN can stand in front. |
| In memory, if the site and the backend want it | Safe by default, small, empty after a restart. |
| Also on disk | Survives restarts and holds more, but needs cleaning, space and rights. |
| Rules of HTTP written for 3lisx | Every edge case would have to be found again. |
| Rules from `http-cache-semantics` | Used widely, tested, depends only on `http` and `time`. BSD-2-Clause, which fits Apache-2.0. Implements RFC 7234, whose rules RFC 9111 keeps. |

**Decision.** Off by default, on for each site with `cache = true`. Only answers to `GET`
that the backend marks for a known time (`max-age`, `s-maxage` or `Expires`) are kept, as a
shared cache sees them: not `private`, not `no-store`, without `Set-Cookie`, with `Vary` at
most `Accept-Encoding`, at most 1 MiB. Requests with `Authorization`, `Cookie`, `Range` or
`Upgrade` neither use nor fill the cache. `GET` and `HEAD` are answered from it while the
answer is fresh; an old answer is asked again in full. The key is scheme, host, path with
query and `Accept-Encoding`, since [ADR-0055](#adr-0055-what-backends-could-misread) also the site. All sites share 64 MiB in memory; when it is full, the oldest
answers go first ([ADR-0044](#adr-0044-memory-and-order-of-the-cache) changed this). Every new configuration, a reload and `3lisx cache clear` start empty. The
rules come from `http-cache-semantics`.

**Consequence.** A backend decides with its headers what is kept, so a wrong header there
can still serve a personal page to others; the documentation says so. No revalidation with
`If-None-Match` yet, no disk, no emptying of a single site, no setting for the size. Each
can follow when somebody needs it.

## ADR-0033: Software bill of materials

**Context.** Users of the executable and the image want to know which crates, npm packages
and system packages they contain, to check them for known vulnerabilities. The GUI is part of
the executable, so its npm packages cannot be read from the image.

| Option | Assessment |
| --- | --- |
| CycloneDX | Standard, made for vulnerability checks, all tools below write it. |
| SPDX | Standard, stronger for licences. |
| `cargo cyclonedx` from `Cargo.lock` | Leaves the executable unchanged, but a scanner of the image still sees no crates. |
| `cargo auditable` and Syft | The executable carries the list of its crates (a few KiB), so Syft and Grype find them in the image, together with the Debian packages. |

**Decision.** CycloneDX JSON. The image is built with `cargo auditable` 0.7.8. In CI, Syft
writes `3lisx-image.cdx.json` from the image, and `npm sbom` writes `3lisx-gui.cdx.json`
for the GUI. A check makes sure both list what they should, and CI keeps them as an
artifact of every run. With the first release they are attached to it.

**Change on 2026-12-19.** A third file, `3lisx-build.cdx.json`, lists everything in `Cargo.lock` and
`package-lock.json`, so also what only takes part in the build. The tools of CI are not in it:
`cargo-auditable`, `cargo-fuzz`, `cargo-deny`, Syft and Grype are pinned to a version, the last two also
to a checksum.

**Consequence.** Grype now also checks the crates in the image. Executables that are built
without `cargo auditable`, such as those of the systemd test, carry no list. The GUI got
version 0.0.0 in `package.json`, which `npm sbom` needs.

## ADR-0034: Releases

**Context.** Users want to install 3lisx without building it, and to check that what they
download was built here from a known commit. A published version cannot be taken back.

| Option | Assessment |
| --- | --- |
| Executables and image on GitHub | Next to the code, no further account, free for open source. |
| Also an apt repository | Comfortable updates, but a key to keep and a server to run. |
| Signing with a key of the project | The key must be kept secret for years. |
| Signing without keys (Sigstore), attestations of GitHub | Tied to the workflow and commit that built it, nothing to keep secret, checked with `gh` or `cosign`. |

**Decision.** A tag `v<version>` that the maintainer pushes starts the workflow Release.
It checks that the tag fits the version in `Cargo.toml` and that `CHANGELOG.md` has a
section for it, builds image and executable for x86_64 and aarch64 on machines of that
kind, tests the image and writes the bill of materials. Then it publishes a GitHub Release
with the executables, the bills of materials and `SHA256SUMS`, and the image
`ghcr.io/kennerblick/3lisx:<version>` for both architectures. Everything gets an
attestation of its build. Versions follow SemVer; until 1.0.0, every release is a
pre-release. A `.deb` package follows on its own.

**Consequence.** Nobody but the maintainer publishes, and only with a tag. Pull requests
that change the workflow build everything but publish nothing. The image has no `latest`
tag, so an update is always a decision. The executable needs the C library of Debian 13 or
newer.

## ADR-0035: Moving to 3lisx

**Context.** People want to try 3lisx on a machine where another web server already runs,
and to go back if it does not work. The importers translate configurations, but someone has
to find them, stop the old server and start 3lisx. Running services must not be stopped or
changed without a decision of the administrator.

| Option | Assessment |
| --- | --- |
| Only documentation | Safe, but every step by hand, and going back is easy to get wrong. |
| An installer that switches by itself | Comfortable, but stops services without a decision. |
| An assistant that asks before each change and records the old state | Comfortable and reversible; it can only switch servers that systemd runs on the same machine. |
| A look at the running site from outside | Finds what the old server does that 3lisx cannot, such as PHP or a login, but cannot see rules inside its configuration. |

**Decision.** Four parts, built in this order:

1. `3lisx survey <url>` reads a running site like a visitor: only its host, at most 200
   pages, one request per second, `robots.txt` honoured, no forms, no logins. It reports
   obstacles, notes and what is supported, each with how certain it is, and says what it
   cannot see. Only on the command line: in the API it could make the server ask for
   internal addresses.
2. `3lisx migrate` finds web servers that systemd runs and who listens on ports 80 and 443,
   imports their configuration, shows every note and writes a checked configuration. It
   reads only, until the switch.
3. The switch happens only after an explicit confirmation: it records which old services
   were enabled and running, stops them, starts 3lisx and asks every host. If one answers
   wrongly, it switches back at once. The configuration of the old server is never
   changed. Run again, `3lisx migrate` offers to switch back exactly to the recorded state.
4. A script `get.sh` in every release, started with one line, downloads the package of the
   same release, checks its checksum and, if `gh` is there, its attestation, installs it and
   starts nothing. It shows each step before it runs it.

**Change on 2026-12-19.** The survey stays at the scheme and port of the first page, because another
port of the same host can be an internal service. It ends after 15 minutes. The script no longer
installs anything without the attestation ([ADR-0049](#adr-0049-what-the-installer-promises)).

**Consequence.** The master prompt forbids stopping existing services automatically; here
they are stopped only after a confirmation for exactly this switch, and they can always be
restored. Servers in containers are found and reported, not switched. The one-line installer
works only from the first release on.

**Change on 2026-12-18.** All of this is now a program of its own, `3lisx-migrate`. The
importers are more than half of the code and only an administrator uses them, so the server
and its security review get smaller without them. `3lisx migrate` became `3lisx-migrate`,
`3lisx import` and `3lisx survey` became `3lisx-migrate import` and `3lisx-migrate survey`,
also where earlier decisions name them. The package installs both programs, the container
image only the server.

## ADR-0036: Login

**Context.** Some backends rely on the server in front of them to keep strangers out. On
3lis.de, the visitor statistics check nothing themselves: NGINX asks Authelia for every
request (`auth_request`). Without this, such sites cannot move to 3lisx, and a mistake here
opens them to everybody. There was such a mistake waiting: routes did not treat `%2f`, `%5c`
and `;` as separators, but forwarded the original path. `/besucher%2fx` belonged to the open
route `/`, while a backend may read it as `/besucher/x`.

| Who decides | Assessment |
| --- | --- |
| Nobody | Each application needs a login of its own. |
| Accounts in 3lisx for visitors | A second user management with passwords, second factors and recovery. Others do this well. |
| OpenID Connect in 3lisx | A session and tokens in the proxy, much code where mistakes are expensive. |
| A login server, asked for every request | Small, known from other proxies, works with Authelia and similar servers. |
| The same, and remember the answers | Faster, but a logout or a lost right takes effect late. |

| | NGINX `auth_request` | Caddy `forward_auth` | 3lisx |
| --- | --- | --- | --- |
| Passes | 200 to 299 | 200 to 299 | 200 to 299 |
| Not logged in | 401, the page comes from `error_page` | The whole answer goes to the visitor, with its redirect and cookies | 401 or a redirect leads to the configured page |
| Other answers | 403 stays, the rest becomes 500 | Go to the visitor | 403 stays, the rest becomes 502 |
| Description of the request | Only what is configured | Method and URI in `X-Forwarded-*` | Both ways |
| Names for the backend | `auth_request_set` and `proxy_set_header`; a forgotten one lets visitors forge it | `copy_headers`, removes what visitors send | `headers`, removes what visitors send on every site |
| Limit for questions | None | None | Time and number |

| Where to switch it on | Assessment |
| --- | --- |
| Settings of the login in each route | Repeated, and a difference is easily overlooked. |
| Only for a whole site, with exceptions | Safest, but 3lis.de protects two paths of an open site. |
| A named `[[login]]`, used by routes or by a whole site | Covers both. In a protected site, a forgotten entry closes a route instead of opening it. |

| Paths that backends read differently | Assessment |
| --- | --- |
| Treat the characters as separators when looking for a route | Every backend reads them differently, so there is always one that disagrees. |
| Normalise the path and forward the result | Routing, login and backend see the same, but `%2f` becomes `/` and means something else. Signed addresses break, and it is one more transformation to get wrong. |
| Refuse them only near a login | Routes without a login also decide who answers, and the rule would be hard to explain. |
| Refuse them on all routes that forward | Simple and closed. Some applications use them on purpose. |

**Decision.** `[[login]]` names an upstream, a path, a time limit, the headers for the backend
and the page for people who are not logged in. `login` in a route or a site uses it,
`public = true` is the exception in a protected site. Only a status from 200 to 299 lets a
request pass, and a server that fails lets nobody pass. Nothing of its answer reaches the
visitor: the page comes from the configuration, so a broken or captured login server cannot
send visitors elsewhere. The target is fixed in the configuration as well, clients have no
influence on it.

Routes with an upstream refuse an encoded slash, a backslash and a semicolon with status 400,
as they are and encoded, and everything that is encoded twice. The question for the login
server and the request to the backend contain the same bytes as the request that was compared
with the routes. WebSocket uses the same routes, so it is covered. Files do not need this:
3lisx itself reads the path, refuses encoded slashes there, and takes the other characters as
parts of a name. The check refuses routes with an upstream and a semicolon in their path.

Clients cannot send the headers of any login, on no site, because a backend may be reachable
through several. `_` counts as `-`, as many backends read it. `X-Original-URL`,
`X-Rewrite-URL` and similar headers are always removed: some backends believe them more than
the path.

The API compares a change with the active configuration and warns about routes that are open
now but needed a login for the same host and path before, or whose target (the servers or the
directory) was only reachable with one. This compares facts and guesses nothing: a backend that
was never protected leads to no warning.

**Consequence.** Every protected request needs one more to the login server, which has to be as
available as the sites. Login servers that renew a cookie in their answers to these questions
cannot do so; Authelia does it on its own pages. Applications with `%2f` or `;` in their paths,
such as npm registries with scoped packages, the API of GitLab with paths of projects, or
`;jsessionid`, do not work behind 3lisx for now. If this is needed, it has to become an option
of a route that the check refuses together with a login in the same site.

The importers translate `auth_request` if it behaves the same. The usual configuration of
Authelia takes the address of the login page from its answer, as Caddy always does. There the
result is complete except for `redirect`, and the site stays commented out until somebody adds
it. `forwardAuth` of Traefik is not translated.

## ADR-0037: Logs

**Context.** Programs read the logs of a web server: fail2ban blocks addresses, attack-monitor
on 3lis.de shows attacks and counts visitors. They expect the lines of NGINX. 3lisx wrote JSON
without the query, the browser and the page before, and nothing at all about failed TLS
handshakes. After a move, these programs would have stayed silent instead of failing. Each line
was also written by the thread that answers requests, so a reader that stopped reading the
output could stop the server.

| Format | Assessment |
| --- | --- |
| Only JSON, extended | Clean, but every program needs a new parser first. |
| A pattern such as `log_format` | Fits everything, but is a small language, and a mistake in it blinds the programs or lets clients forge fields. |
| JSON and the two fixed formats that programs know | `combined` for requests, lines like those in the `error.log` of NGINX for limits and handshakes. No change for existing programs. |

| Query | Assessment |
| --- | --- |
| Never log it | Protects visitors best, but hides attacks such as SQL injection, and `attack-monitor` would not see them. |
| Log everything, as NGINX does | Session and reset tokens end up in files, backups and other programs. |
| Log it, hide the values of parameters with names such as `token` or `password` | Attacks stay visible, except inside such a parameter. Secrets with unusual names are not found. |
| The same, but only where a site asks for it | Safer, but whoever forgets it is blind to attacks without noticing. |

| Which requests belong to which file | Assessment |
| --- | --- |
| `logs` in each site | Requests for unknown hosts belong to no site, so they need a rule of their own. |
| `hosts` in each log | A log without it has everything. Few lines, and nothing is lost by default. |

| When the output is too slow | Assessment |
| --- | --- |
| Wait | No line is lost, but the log stops the server. Anyone who can slow down the disk can do that. |
| Keep everything in memory | Ends when the memory does. |
| Keep 16 MiB for each output, then drop lines and count them | The server goes on. An attack that causes a flood can hide a few lines, which the metrics show. |

| Signal after logrotate | Assessment |
| --- | --- |
| Only `SIGHUP` | Usual, but it also activates the configuration file. logrotate would activate at night what somebody is still writing. |
| `SIGUSR1` as well, which only opens the files | As in NGINX. |

**Decision.** `[[log]]` chooses a format (`json`, `combined` or `errors`), a file or the standard
output, and optionally hosts. Without any, nothing changes: JSON to the standard output. The
query and the referring page are logged with hidden secrets, `log_query = false` in a site
leaves out every query. Texts of clients are cut off: 4096 bytes for path and query, 1024 for
other headers. Lines in `errors` contain nothing that a client has chosen, because programs
block the address that they find there.

Files must end with `.log`, so that a configuration cannot append lines to keys or other files
of 3lisx, and must not lie in a directory that a route delivers. 3lisx does not rotate files. It
opens them again with `SIGUSR1` and with every reload. Messages about the server itself always
go to the standard output.

**Consequence.** Logs now contain more personal data: address, browser, the page before and what
somebody searched for. Operators in the EU need a reason and a period for this; the supplied
configuration for logrotate keeps 14 days. Names decide what is a secret, so applications with
other names need `log_query = false`. Attacks in the value of a hidden parameter cannot be seen
in the log.

Failed handshakes are only in `errors` if the client sent something wrong. Browsers open and
close connections without using them, and blocking them for this would hit visitors.

The NGINX importer translates `access_log` and `error_log` to files in `/var/log/3lisx`. Other
formats, `syslog:` and compressed logs cannot be written, so the site stays commented out.

## ADR-0038: Exact paths and endings in routes

**Context.** Routes are prefixes of whole segments. 3lis.de needs more: every request for a PHP
script goes to a honeypot, except for a few real scripts. Today the only way is a route for
everything with `root`, and that delivers PHP files as text, including the passwords in them.

| How to write it | Assessment |
| --- | --- |
| Regular expressions, as in NGINX | Can do everything, but nobody sees which one wins, and a small mistake opens something. Some patterns also take very long. |
| Wildcards in `path`, such as `/*.php` | Short, but changes the meaning of a character that is allowed in paths today. |
| Two new keys, `exact = true` and `ending = ".php"` | Old configurations keep their meaning. Covers what most patterns in real configurations are for. |

| Which route wins | Assessment |
| --- | --- |
| The order in the file | A moved block changes who may see what. |
| Any ending before any prefix, as in NGINX without `^~` | An ending for `/` would take requests away from a protected `/admin/`, and so lead around its login. |
| The longest path, then exact before ending before prefix | One rule. A route for a part of the site is never overruled by one for the whole site. |

| PHP files below `root` | Assessment |
| --- | --- |
| Deliver them, warn in the check | The check would have to search the directory, and files arrive after it. |
| Refuse only endings that have a route | A site without such a route still shows its source code. |
| Never deliver PHP, and no ending that has a route in the site | Closed without any setting. Nobody can offer PHP files for download under their own name. |

**Decision.** A route may have one of two keys:

- `exact = true`: only this path, not the ones below it.
- `ending = ".php"`: paths at or below `path` in which a segment ends like this. Upper and
  lower case do not matter. `/a.php/b` counts as well, because PHP reads it as `/a.php`.

The route with the longest `path` wins. With the same path, `exact` wins over `ending`, and
`ending` over a route without either.

```toml
[[site.route]]
path = "/"
root = "/var/www/html"

[[site.route]]              # every other script
path = "/"
ending = ".php"
upstream = "honeypot"

[[site.route]]              # a real script
path = "/lernen/index.php"
exact = true
upstream = "php"
script_root = "/var/www/html"

[[site.route]]              # real scripts of a directory
path = "/portsentry/"
ending = ".php"
upstream = "php"
script_root = "/var/www/html"
```

An ending is a dot followed by lower-case letters and digits, so no ending contains another one.
If a path has segments with different endings, the first one counts. The check refuses two
routes with the same path and the same kind, both keys in one route, and warns if a longer
prefix hides a path from an ending.

Routes with `root` answer 404 for every name in which a part after a dot is `php`, `php3` to
`php8`, `phtml`, `pht`, `phar` or `phps`, for example `config.php.bak` and `config.php~`, and
for every ending that has a route in the site.

Routing, the check, the warning about lost logins and the importer use the same function to find
the route for a path.

**Consequence.** Scripts below a directory with a route of its own need their own route with an
ending. Without it they get 404, never their source code. Files with PHP in their name can no
longer be offered for download; this is an incompatible change and goes into the changelog.

## ADR-0039: FastCGI

**Context.** PHP runs in php-fpm, which only speaks FastCGI. Mistakes between web server and PHP
are among the oldest attacks: `/upload.jpg/x.php` made PHP run an uploaded picture.

| Who speaks FastCGI | Assessment |
| --- | --- |
| Another web server next to 3lisx | Works today, but then the old server stays. |
| The library `fastcgi-client` 0.12 | The only maintained one with a suitable licence. Its source was read: an answer that breaks off looks complete, the body is sent before anything is read, so both sides can wait for each other, and nothing limits its buffer. It also brings `tracing` and `futures-io`. |
| Own code for the records of FastCGI | A record is a header of 8 bytes and its content. The rest, the headers in the answer, is read by `httparse`, which hyper already uses. |

| Which file runs | Assessment |
| --- | --- |
| Send the path and let PHP look | Depends on `cgi.fix_pathinfo` and `security.limit_extensions` of PHP. |
| Support paths after the script (`PATH_INFO`) | Some applications use `/index.php/page`, but it is the source of the attack. |
| Only a path that ends with the script, and 3lisx looks first whether this file exists | PHP never gets to guess. |

**Decision.** An upstream may have servers such as `fastcgi://127.0.0.1:9000` or
`fastcgi:///run/php/php8.4-fpm.sock`, but not mixed with others. A route to it needs `exact` or
`ending`, and `script_root`, the directory of the scripts.

**Request.**

- The path must be unambiguous as for all backends (ADR-0036), and end with the script.
  Otherwise the answer is 404.
- The file must exist below `script_root`, as a regular file. The same code as for static files
  makes sure that no link leads out of it. PHP is not asked otherwise.
- `SCRIPT_FILENAME` is `script_root` and this path, `PATH_INFO` is missing, and
  `REDIRECT_STATUS` is 200. Scripts see the address of the visitor in `REMOTE_ADDR`.
- Headers become `HTTP_…` after the usual cleaning. Those with `_` are dropped, because they
  could imitate others, and so is `Proxy` (httpoxy).
- PHP needs the size of a body in advance. Without it, the answer is 411. `max_body_mib` applies.
- One connection for each request, as NGINX does. Limits for connecting, silence and progress
  are those of other backends. Body and answer are sent and read at the same time.

**Answer.**

- At most 64 KiB and 100 fields of headers, otherwise 502. Headers for a single connection and
  `X-Accel-*` are removed, `Set-Cookie` stays. `Location` without `Status` means 302.
- If it breaks off before the headers are complete: 502. After that: the connection to the
  visitor ends, so that nobody takes the part for the whole, and the cache does not keep it.
- Error messages of PHP go to the log, at most 1 KiB for each request, never to visitors.

**Start page.** `index = ["index.html", "index.php"]` in a route with `root` is the order in which
files are looked for in a directory. If the file found is not static, the request goes to the
route for its path, and the logins of both routes must agree. The check refuses an entry for
which no such route exists. Without `index`, it stays `index.html`.

**Consequence.** 3lisx and PHP must see the scripts under the same path, also in containers. The
service needs access to the socket, for example with `listen.acl_users = elisx` in PHP; being in
the group `www-data` would give it more than that. Not possible for now: applications with
`PATH_INFO`, a script that answers for all missing files as WordPress wants it
(`try_files … /index.php`), checks of FastCGI servers, and own parameters (`fastcgi_param`).
Whoever can write to `script_root` can run code, as with every server. The number of requests that
wait for PHP is limited together with that of all backends
([ADR-0040](#adr-0040-limits-against-overload)).

## ADR-0040: Limits against overload

**Context.** One client could use 200 connections with 100 requests each, so 20,000 requests at a
time, and 3lisx passed all of them on. A small Python program behind it stops long before. A client
that sent one byte a minute kept its request open without end, TLS handshakes were unlimited, and
the limit for requests per second only existed for whole sites and remembered every address.

**Requests at a time**

| Option | Assessment |
| --- | --- |
| Only for each client | Many clients still overload a small backend. |
| Only for each upstream | One client can take all places. |
| Both, and in total | Each stops something else. One client gets at most half of an upstream, so two addresses are needed to block it. |

- `[limits]` gets `requests = 5000` and `requests_per_client = 100`. They protect 3lisx itself.
- `[[upstream]]` gets `max_requests = 64` and `max_waiting = 128`. Requests wait at most 10
  seconds, because visitors leave then, and their requests would be work for nobody.
- 64 is for the small programs that are the reason for this limit: a Python program with threads
  often has 4 to 40 of them, one with `async` usually 5 to 20 connections to its database. 64
  requests that take 50 ms are still 1,280 per second. A larger backend needs a higher value. The
  alternative, no limit without an entry, would protect nobody who does not know about it.
- A request counts until its answer is delivered. Counting until the headers would not limit long
  answers, which cost the backend most.
- Login servers had a limit of their own (128 questions). They now use the one of their upstream.

**Requests for each HTTP/2 connection.** 32 instead of 100. The standard recommends at least 100 so
that the number does not slow down pages with many small files. But a browser keeps further requests
until there is space, so nothing fails, and 32 is the share of a client in an upstream: a page with
100 pictures from a backend waits in the browser and not in the limited queue.
With 100, some of these pictures would get status 503.

**Slow clients**

| Option | Assessment |
| --- | --- |
| A deadline for the whole request | Simple, but ends large downloads of honest visitors, server-sent events and long polling. |
| A minimum speed over the whole time | A fast beginning could be followed by a long silence. |
| A minimum speed, counted only while the client has to act | Fits uploads, downloads and events. |

- `min_client_rate = 500` (bytes per second) for sites and routes, the value that Apache uses by
  default for bodies. A client may fall behind by 45 seconds. Being fast does not collect time for
  later.
- A client that accepts nothing at all is found by a clock for each connection. Its request ends and
  the backend is free. Other requests on the same HTTP/2 connection go on.

**Handshakes.** `handshakes_per_client = 20` per second, after a burst of five times as many. Reset
by a changed value only, not by every activation. The connection is closed before the first
cryptographic step.

**Routes.** `limit` in a route counts in addition to the one of the site. Replacing it would let a
forgotten value open a route.

**What the limits remember.** Two tables of 50,000 clients for each limit, one is dropped as a whole
when all supplies in it are full again. Under an attack from more addresses, the oldest are
forgotten earlier. The alternative, refusing unknown clients when the table is full, would let the
attacker lock out everybody else.

**Consequence.** Old configurations stay valid, but the new limits apply to them:

- A backend with many open requests, such as server-sent events, WebSocket connections or a busy
  application, needs a higher `max_requests`.
- If 3lisx is behind another proxy, everything comes from one address. The limits for a client must
  be raised there, and only half of `max_requests` is available.
- The metrics show which limit had an effect, without any label from a client.
- After an activation, requests that are running still count for the old configuration, so for a
  short time a backend can get more than `max_requests`.

## ADR-0041: Only administrators activate

**Context.** The role `operator` could activate every configuration. Whoever decides what a site
delivers can let the server publish each file that it can read, also private keys, can forward
requests to internal systems, remove a login or make the management public. So an operator was an
administrator under another name. The role `read-only` could check configurations, and the answer
told for every path whether it exists.

| Option | Assessment |
| --- | --- |
| Only administrators activate | Little code, and nothing to get around. Operators lose a right. |
| Operators activate changes of listed fields, for example limits of an existing site | Small changes do not need an administrator. The comparison must understand every field, a mistake in it opens everything again, and each new field has to be judged. |
| Leave it, and describe the role honestly | No work. The role promises a limit that does not exist. |

**Decision.** Only administrators activate.

- `PUT /config`, `PUT` and `DELETE /sites/{name}`, and returning to an earlier version need the role
  `administrator`, whatever the change is.
- Operators empty the cache and start security checks of sites. Like readers, they can prepare a
  change and see the comparison. The GUI lets operators save the result for an administrator.
- Only a check for administrators looks at files and certificates. For others, the management process
  judges the text alone and does not ask the server, so a mistake in the server cannot give
  anything away. The answer says which one it was (`files_checked`).
- Each check is in the audit log. An account gets 30 in a minute, one after the other. Without the
  role `administrator`, a check is limited to 256 KiB and about 1,000 entries, because some rules
  compare routes with each other.
- The command line names the consequence when it creates an operator or administrator.

**Consequence.** Existing accounts with the role `operator` get status 403 when they activate. Whoever
needs it gets a new account as an administrator. The second option stays possible later, because it
only adds rights.

An administrator of the management can still publish every file that the server can read. The
management process itself cannot read private keys
([ADR-0015](#adr-0015-rights-of-the-management-process)), but that does not protect them from its
administrators.

## ADR-0042: Certificates in force

**Context.** Files of certificates were read for the check and again for the activation, so somebody
could exchange them in between. A new automatic certificate replaced the old one after a look at its
key and names only. An automatic certificate that had expired was still used after a start.

**Decision.** A certificate is read once. The check returns what it has read, and the server accepts
nothing else.

When 3lisx starts or reloads and the stored automatic certificate has expired:

| Option | Assessment |
| --- | --- |
| Refuse handshakes for its hosts until there is a new one | The same as without a certificate ([ADR-0013](#adr-0013-proof-of-domain-control)). Visitors see an error that they cannot click away, programs fail clearly. |
| Use it | Visitors who ignore the warning reach the site. They learn to ignore warnings, and cannot tell an attacker from a server that was not looked after. |
| Do not start | HTTP-01 needs a running server, and all other sites would be gone as well. |

The first one. It also applies to a certificate that does not fit the TLS profile. A host that a
valid certificate does not cover is refused, the others go on. A certificate from files with a
mistake still stops the activation as a whole, because only a person can replace it.

A certificate that expires while 3lisx runs stays in use until the next activation. The renewal has
failed for weeks then, and the log and the metrics show it.

When a new automatic certificate is ready, only automatic certificates are read again. One with a
mistake does not replace its predecessor. Certificates from files change with a reload, because only a
person decides when.

**When to renew.** The suggestion of the authority (ARI) can be in the past, because it is about to
revoke the certificate. RFC 9773 asks for an immediate renewal then. An authority that always says so
would cause one order after another.

| Option | Assessment |
| --- | --- |
| Never before a third of the lifetime | Simple. After a suggestion because of a revocation, the site would keep a revoked certificate for up to a third of the lifetime. |
| Once at any time, then not again before a third of the new lifetime | Follows a revocation at once and limits the orders to three during a lifetime. |

The second one. A restart forgets the last renewal, so it allows one more.

**Consequence.** Whoever exchanges a file has to reload, as before. After a start with an expired
certificate, HTTPS fails for some seconds up to the time until the authority answers.

## ADR-0043: No TLS-ALPN-01 for now

**Context.** With TLS-ALPN-01, an authority checks a domain during a TLS handshake on port 443. That
helps servers without port 80.

| Option | Assessment |
| --- | --- |
| Only HTTP-01 | Port 80 is needed. Most sites have it anyway, for the redirect to HTTPS. |
| TLS-ALPN-01 as a choice in `[acme]` | Works without port 80. Each handshake then has a second way to a certificate, which anybody on the internet can ask for. It needs a new field, and tests for names, protocols and leftovers of old orders. |
| TLS-ALPN-01 if HTTP-01 fails | No new field. It would hide a mistake on port 80, and each failure would count twice for the limits of the authority. |

**Decision.** Only HTTP-01. No known installation lacks port 80, and the choice of the certificate is
the part of the handshake that must stay simple. The second option can be added later without a change
to existing configurations.

**Consequence.** Servers that cannot offer port 80 need certificates from files. The check warns if
there is no HTTP listener on port 80, and since now also if it only listens on a loopback address.

## ADR-0044: Memory and order of the cache

**Context.** The cache only counted the bodies of its answers. With large headers or very many small
answers, it needed several times its 64 MiB. Answers that were still arriving were not limited at
all. When it was full, the oldest answer went first, even if it was asked for every second. And when
an answer expired, all visitors at that moment asked the backend at once.

**What counts.** An entry counts with its key, all its headers, its body and a fixed amount for the
administration, and a test compares the sum with the memory of the process. Of the request, only the
host and `Accept-Encoding` are kept. All answers that are still arriving get 16 MiB together; what
does not fit reaches the visitor, but is not kept.

**Who makes room.** The answer that nobody has asked for the longest (LRU). Frequencies, as in
TinyLFU, resist somebody who asks for thousands of other pages better, but need another library or
much more code.

**Many requests for the same answer.**

| Option | Assessment |
| --- | --- |
| All ask the backend | Simple. The moment after a popular page expires can overload the backend. |
| One asks, the others wait until it has finished | The backend gets one request. Whoever goes first and reads slowly stops all others. |
| One asks, the others wait for up to 2 seconds, then ask themselves | The same, but nobody can delay the others for longer. A backend that needs more than 2 seconds gets several requests. |
| 3lisx asks on its own account, for all | Independent of slow readers. Needs a request without a client, with rules of its own for limits, time and the log. |

The third one. Only an answer that everybody may get is shared. If the first answer is personal or
an error, the others ask themselves: an error can be caused by the first client alone, such as too
many requests. The [limits of the backend](#adr-0040-limits-against-overload) apply to them. A key
whose answer could not be shared is remembered for 10 seconds, so that nobody waits in vain.

**What never enters the cache,** in addition to [ADR-0032](#adr-0032-cache): requests with a body,
because it can change the answer without being part of the key, and answers with a `Cache-Control`
that is not readable. `Cache-Control` is compared without regard to upper and lower case, which
`http-cache-semantics` does not do.

**Compressed files.** The results of compressing a file are kept in 32 MiB of their own, also LRU.
They belong to the file itself (device, inode, size, times of modification and change) and not to its
path, because a new release behind the same link often has files with the same size and time. At most
half of the processors compress files at a time. If they are busy, the original is sent instead of
letting the visitor wait.

**Compressed answers.** Answers of backends with `private`, `no-store` or `Set-Cookie`, and answers
behind a login, are not compressed even with `compress_backend`. Those contain the secrets that
BREACH looks for.

**Consequence.** The cache holds fewer very small answers than before, about 15,000 to 20,000. No
setting for the sizes yet. Personal pages of backends are larger on the way to the browser, unless
the backend compresses them itself.

## ADR-0045: Slower instead of locked out

**Context.** Only the address counted for wrong passwords. Many addresses could guess the password
of one user without end. And because all users of a machine share `127.0.0.1`, any of them could
lock out the administrator for 15 minutes, again and again.

| Option | Assessment |
| --- | --- |
| Lock the account after some mistakes | Stops guessing. Whoever knows a name locks its owner out, from anywhere. |
| Delay that grows with every mistake, for the account | Guessing becomes hopeless, the owner waits for seconds. Does not stop an attacker for good. |
| Remember browsers that have logged in before, and only slow down others | The owner never waits. Another secret in the browser and another table, for a page that few people use. |
| Show a picture puzzle | Needs another service or is solved by programs. |

**Decision.** Five attempts are free. After that, each further one for the same user waits 1, 2, 4 …
seconds, at most 30, before its password is checked, no matter where it comes from. The same holds
for all attempts from the machine itself. Other addresses still get status 429 for 15 minutes after
five mistakes, and so does a user after five wrong codes: only somebody who knows the password can
cause that. The right password ends the delay. Names that do not exist are treated alike.

After 20 wrong passwords in a row for a user who exists, and again after 200 and so on, an entry in
the audit log and in the log of the process raises the alarm.

At most 10 passwords are being checked or wait for it. Further ones get status 429 at once. At most
10,000 addresses and names are remembered; the ones with the fewest mistakes are given up first, so
that inventing names does not hide an attack.

**Consequence.** An attacker can have as many attempts waiting as there are connections, 64. That is
about two per second against one user, and the owner waits for up to 30 seconds while it lasts. A
user of the same machine can still occupy the 16 connections of its address
([SECURITY.md](SECURITY.md#management-access)). The command line always works.

## ADR-0046: What the audit log guarantees

**Context.** An activation happened first and was written down afterwards, so a full disk made it
invisible. On the other hand, every refused request added a line, so an account that may only read
could fill the disk.

| Option | Assessment |
| --- | --- |
| Write after the change | One entry with the result. Missing if the process or the disk fails in between. |
| Write before the change, then add the result | Nothing changes without an entry. A crash leaves one without a result. |
| Two entries | Nothing is ever altered. Readers have to find the pairs. |

| For a flood of entries | Assessment |
| --- | --- |
| Refuse requests | The disk stays free. A mistake in a program locks its account out. |
| Combine equal ones | Easy to read. Paths are chosen by the client, so it makes them all different. |
| A number for each account and hour, the rest is counted | Bounded whatever the requests look like. Details of the rest are only in the log of the process. |

**Decision.**

- Activations, new passwords, second factors and changes on the command line write an entry first,
  and nothing happens if that fails. The result is added to the same entry.
- Everything else that the log contains changes no settings: logins, logouts, ended sessions, read
  configurations, checks, security checks, an emptied cache and refusals. It is written
  afterwards. Each account gets 100 of these entries in an hour. The rest is counted, and one entry
  tells the number.
- Entries are removed after a year, and the oldest ones if there are more than 100,000.

**Consequence.** An account with valid access can hide single requests behind 100 others in an hour,
but not its activations, and the log of the process contains them. What needs to be kept for longer
should be collected from there. `3lisx reload` and `3lisx rollback` talk to the server without the
management, so they are in the [history](ARCHITECTURE.md#control-socket) and not in this log.

**Change on 2026-12-22.** Emptying the cache is written before it happens, like an activation.
Checks and security checks go on when the client leaves, so they are always written down. Refusals
beyond the 100 of an hour are only counted in the log of the process as well, because an account
could otherwise fill the journal with them. Allowed requests remain in the log of the process.

## ADR-0047: Who may use the control socket

**Context.** The rights of the file decided who could connect, so every member of the group
`elisx-control` had full control. Any of them could also name somebody else as the author of a change.
A program that took the place of the socket would have received the configuration.

| Option | Assessment |
| --- | --- |
| Rights of the file only | Simple. Membership in a group is easily given and then forgotten. |
| The kernel names the user at the other end (`SO_PEERCRED`) | Cannot be forged, needs no secret. Knows the user, not the program. |
| A shared secret | Also works between machines. Has to be created, stored and protected, for the same users. |
| Users named in the configuration | Fits every installation. Another setting that can be wrong, and the management could change it. |

**Decision.** In addition to the rights of the file, the server only listens to root, to its own user
and to the user `elisx-admin`, which it looks up in `/etc/passwd` at the start. Others are
disconnected at once and appear in the log. The image contains this user as well.

- Only `elisx-admin` and the own user of the server may say who wants a change. From root, it is
  always `command-line`.
- The directory has to belong to the user of the server, and others must not be able to write to
  it. Otherwise there is no control socket, and the sites are served without it.
- The socket is created without any rights for others and then gets the final ones.
- Clients refuse a socket in a directory that others can write to, and one whose server is neither
  root nor the owner of the directory.

**Consequence.** People can no longer join the group to use `3lisx status`; they need `sudo`. A
management with a user of another name must run as the user of the server, which gives up
[their separation](#adr-0015-rights-of-the-management-process). Users from a directory service
such as LDAP are not found.

## ADR-0048: Security checks stay on the machine

**Context.** The [security check](#adr-0024-security-checks) connected to wherever the name of a site
led. Whoever controls its DNS entry could let the management ask internal services, and read the
status and the headers of their answers in the report.

| Option | Assessment |
| --- | --- |
| Follow the name, as before | Notices wrong DNS entries. Also leads into the internal network. |
| Look up the name and compare it with the own addresses | Notices them as well. Wrong behind a router or a container, where the public address is another one. |
| Connect to the address of the listener, with the name for TLS and `Host` | Always reaches 3lisx. DNS, firewall and router are not checked. |

**Decision.** The third one. A listener on all addresses is reached on `127.0.0.1` or `::1`.

**Consequence.** The check no longer finds a wrong DNS entry. The GUI says so.

## ADR-0049: What the installer promises

**Context.** `get.sh` compared the package with `SHA256SUMS` from the same place, which only finds
broken downloads. It checked the [attestation](#adr-0034-releases) if `gh` was there and logged in.
Under `sudo` the login of root counts, so in practice it was never checked, and only a line of text
said so. A variable could lead the script to another server.

| Option | Assessment |
| --- | --- |
| As before | Comfortable. Promises a check that does not happen. |
| Signature with a key in the script | Needs no other program than `openssl`. The key has to be kept secret for years, and whoever can replace the package can replace the script with it. |
| Attestation from the API of GitHub | Nothing to keep secret. Every server would need a login at GitHub, for root. |
| Attestation as a file of the release | The same proof without a login. Needs `gh`, which Debian and Ubuntu contain. |

**Decision.** The last one. Every release contains `attestation.jsonl`. The script installs nothing
unless `gh` confirms that the release workflow of this repository has built the package, from the
tag of this version. Without `gh` it ends and names the command that installs it. There is no switch
to leave the check out, and no variable for another source.

**Consequence.** What this protects from: a package that was exchanged after it was built, also by
somebody who can change the files of a release, and an older or other build under the name of this
version. What it cannot protect from: whoever can change the files of a release can also change
`get.sh` itself. A script that runs from the network cannot prove its own origin. Who does not want to
rely on that downloads `get.sh` first and checks it with
`gh attestation verify get.sh --repo kennerblick/3lisx`, or uses the package in the same way. The
package carries no signature of its own, because `apt` only checks those of repositories.

## ADR-0050: Rights and limits of the services

**Context.** Every local user could read `/etc/3lisx`, and with it internal addresses and the structure
of the sites. The services had no limit for memory and tasks, and started again for ever after a
crash. The directory of the control socket came from another program than the service.

| Option | Assessment |
| --- | --- |
| Only root and the server read the configuration, the management writes through the server | Fewest rights. The server, which faces the internet, would have to write its own configuration ([ADR-0015](#adr-0015-rights-of-the-management-process)). |
| ACL for both users | Exact. Not on every file system, lost by many tools that copy. |
| The directory belongs to the management, the group of the server reads | Usual rights of Unix. The management could already replace everything in it. |

**Decision.**

- `/etc/3lisx` belongs to `elisx-admin` and the group `elisx`, mode 750. The package changes an
  existing directory only if it still has the rights of earlier versions.
- systemd creates `/run/3lisx` with the server and removes it at its end. For this, the server runs
  with the group `elisx-control`, which gives the management access to the socket, and is also a
  member of `elisx`. Nothing that the server writes is readable for this group.
- Limits: 2 GiB of memory for the server, 512 MiB for the management, 1024 tasks each. In the
  [long test](TESTING.md#long-running-test) the server needed 20 MiB; its caches and waiting log lines may add
  about 130 MiB, open connections the rest, up to 1.7 GiB in the
  [attacks that were measured](PERFORMANCE.md#memory-under-attack). The limits protect the other programs of the machine,
  they are not tight.
- No limit for the processor: a web server may use all of it if nobody else needs it, and a fixed
  share would fit only one kind of machine.
- After 30 starts within 5 minutes, systemd gives up. A crash now and then has no such consequence.

**Consequence.** Other local users, for example those of a monitoring program, need `sudo` to read the
configuration. Who serves thousands of slow connections at the same time may need a
higher `MemoryMax` in `systemctl edit 3lisx`. With many crashes in a short time the sites stay down
until somebody looks, where they would have been down for most of the time anyway.

## ADR-0051: Port in the host

**Context.** A request could name any port in `Host`, and backends got it in `Host` and
`X-Forwarded-Host`. Many build links from it, for example in mails for a new password. An attacker with
a service on another port of the same name, as on shared machines, could receive what was meant for the site.

| Option | Assessment |
| --- | --- |
| As before | Works with every forwarding of ports. The client decides where links lead. |
| Always write the port of the listener | Nothing is refused. Wrong links behind a container that publishes 443 for 8443, without any message. |
| Refuse all but the port of the listener and the usual one | Wrong requests are visible. A forwarding from one unusual port to another needs the same number on both sides. |
| A setting for further ports | Fits every network. One more setting, for something that the same number on both sides solves. |

**Decision.** The third one. Without a port, or with the usual one of the protocol (443 or 80), the
backend gets only the name. The port of the listener is passed on. Any other port gets status 421, and
the log names the reason. Answers to certificate authorities do not depend on it.

**Consequence.** Who publishes a container with `--publish 10443:443` gets status 421 and has to
listen on 10443 in the container as well. A proxy in front of 3lisx that listens on an unusual port has to
pass on the name without its port. A setting can be added later without changing the meaning of
existing configurations.

## ADR-0052: Pauses within an answer

**Context.** A connection without progress ends after 75 seconds. Server-sent events with longer pauses
ended as well, over HTTP/1.1 and HTTP/2, even if the client sent pings.

| Option | Assessment |
| --- | --- |
| Pings and settings of HTTP/2 count as progress | No setting. A client that accepts no data could keep its connection for ever with a few bytes ([CVE-2023-43622](KNOWN_ATTACKS.md)). Does not help with HTTP/1.1. |
| A longer time for all connections | Simple. Idle connections, which are most of them, would also stay longer. |
| A time for each route | Only where it is needed, and only while there is an answer. One more setting. |

**Decision.** The third one: `idle_seconds` in routes with an `upstream`, from 75 to 86,400. It holds
for the answer, not for the connection: after its end the usual time counts again. Clients that do not
accept the answer are still disconnected because of `min_client_rate`. The importers do not
translate the limits of other servers, but name the setting.

**Consequence.** Each open answer occupies one of `max_requests` of its upstream, so such routes
need a higher value there. A client that vanishes without a word is noticed with the next event, or
after `idle_seconds`.

## ADR-0053: TLS profile hybrid-p384

**Context.** Some operators want hybrid key exchange for every client that has it, and of the classical
groups only P-384. `modern` also accepts X25519 alone, `strict` accepts no classical group and locks
out all clients without hybrid key exchange. Nothing lies between them.

What was measured, on the development machine with `rustls` 0.23.49:

- `modern` already uses P-384 for every client that has it, but no hybrid key exchange. As a server,
  `rustls` ranks the groups itself: hybrid ones, then P-384, then X25519. Only clients without P-384
  get X25519.
- Chromium 160 and Firefox 162 offer `X25519MLKEM768`, X25519, P-256 and P-384, but send no key for
  P-384. A server that only accepts P-384 has to ask for one, which costs one more round trip. Both
  then load the page. Safari was not tested.
- The server needs five to nine times as long for a key exchange with P-384 as with X25519: 1.6 to 2.2 ms
  instead of 0.3 ms.

| Option | Assessment |
| --- | --- |
| No new profile | Nothing to build or to test, and most clients get the same groups. X25519 alone stays possible, so operators with this requirement cannot use 3lisx. |
| A list of groups in the configuration | Fits every requirement. Not every combination can be tested, and a list that was good once grows old unnoticed. Contradicts the rule of no switches for single algorithms. |
| `modern` without X25519 | No new name. Existing configurations would change their meaning and lock out clients without being asked. |
| `strict` with P-384 | No new name. Weakens a profile whose users rely on hybrid key exchange for every connection. |
| A fourth profile | One more column to test. Existing profiles stay as they are. |

**Decision.** The last one, `tls_profile = "hybrid-p384"`:

| | `hybrid-p384` |
| --- | --- |
| Protocol | TLS 1.3 |
| Groups | `X25519MLKEM768` and `SecP384r1MLKEM1024`, otherwise P-384 |
| Ciphers, certificate keys | as `modern` |
| Who is locked out | Clients that have neither hybrid key exchange nor P-384 |

- `modern` remains the default. The other profiles do not change.
- `3lisx check` warns that some clients are locked out, as it does for `strict`.
- Certificate keys stay as in `modern`, because ECDSA P-256 is what Certbot creates by default. Who
  wants P-384 there as well orders such a certificate; the profile does not demand it.
- The profile is only for listeners. The management address and connections to backends keep the
  algorithms of `modern`.
- The importers do not choose the profile. Where a setting for groups is left out, their note names it.

**Consequence.** The only difference to `modern` is that clients with neither hybrid key exchange nor
P-384 are refused instead of getting X25519. Speed and load stay the same. The profile is **no**
protection against later decryption: a connection with P-384 alone can be recorded and decrypted with a
capable quantum computer, like one with X25519. Only `strict` prevents that. The metric
`elisx_tls_handshakes_total` counts the handshakes with `X25519` under `modern`: these are the ones
that `hybrid-p384` would refuse. Earlier versions of 3lisx refuse a configuration with the new name,
they do not fall back to another profile.

**Proof.** Tests with OpenSSL negotiate each of the three groups, also for a client that first sends only a
key for X25519, and make sure that X25519 alone, P-256 alone and TLS 1.2 are refused. Further tests make
sure that the groups of the other profiles stay as they are.

## ADR-0054: What the migration assistant trusts

**Status:** accepted, 2026-12-20

**Context.** `3lisx-migrate` runs as root. The record of a switch was in `/var/lib/3lisx`, which belongs
to the user of the service. Whoever controls the service could have written a record that names any
service, also as a path to a unit file of their own. Root would have started it, once an administrator
agreed to switch back. Files in `/etc/3lisx` were written through links that the user of the management
could have left there. The trial ran with the rights of the service, but without its restrictions, and
was reachable from outside.

| Option | Assessment |
| --- | --- |
| Check only the contents of the record | Stops foreign services. The service could still choose which web server runs. |
| A directory only for root, without checking the contents | Enough today. One mistake with the rights, and root starts any service again. |
| Both | A few more lines. Each one holds without the other. |

**Decision.**

- The record is `/var/lib/3lisx-migrate/record`, in a directory only for root. Owner, rights and links are
  checked each time.
- It may only name the known web servers and `3lisx.service`, in exactly the form that the assistant
  writes. Anything else is an error, and no service is touched. A switch that could not be undone
  later does not begin.
- The assistant replaces files and never writes into existing ones, so links are not followed.
- A result that 3lisx would refuse never becomes `config.toml`.
- The trial takes its restrictions from the service file that the same build installs. New ones apply to
  both, unless the code lists them as an exception.
- The trial listens on the loopback address, unless the administrator decides otherwise.

**Consequence.** Records of earlier builds are not read; no version with them was released. The trial asks one
more question. Two listeners with the same port on different addresses collide on the loopback address.
Then there is no trial, unless it may be reached from outside. Changes that an administrator makes
to the service with `systemctl edit` do not apply to the trial.

## ADR-0055: What backends could misread

**Status:** accepted, 2026-12-20

**Context.** A review found three ways in which 3lisx and a backend understood the same request differently:

- Headers such as `Remote-User` were only removed if a login in the configuration named them. A backend
  that believes them does so without a login as well. `Remote.User` passed everywhere, and PHP-FPM reads it
  as `REMOTE_USER`.
- `/Admin`, `/admin./x` or `/admin%20/x` reached the open route for `/` next to a protected `/admin`. Backends
  that do not distinguish upper and lower case, or leave out dots and spaces like Windows, deliver the
  protected page.
- The key of the cache had no site. With the same host on an internal and a public address, visitors
  of one got answers of the other.

| Headers | Assessment |
| --- | --- |
| Only those that the configuration names | The operator has to know what the backend believes. |
| A setting for further ones | Same problem, and one more setting. |
| A fixed list of the usual ones, always | Closed without a setting. Nobody but a proxy or a login server sends them on purpose. |

| Paths | Assessment |
| --- | --- |
| Prefixes without upper and lower case | Changes which route answers in existing configurations, and does not help against dots and spaces. |
| Refuse such paths everywhere | Breaks addresses that people use, such as `/wiki/Foo_Inc.`. |
| Refuse them where another spelling needs another login | Nothing changes for sites without a login. Routes keep their meaning. |

**Decision.** The last one in both tables.

- Headers are compared without upper case, and everything but letters and digits counts as `-`.
- If the routes of a site have different logins, each path is also read as the most tolerant backend could
  read it: small letters, wide and similar characters as their usual ones, no dots and spaces at the end
  of a name. If that leads to a route with a login that the real route does not ask, the answer is
  status 400. If the real route asks a login and the other one is open, the login decides.
- Characters in more bytes than UTF-8 allows (`%c0%af`) are refused on all routes that forward. Other bytes
  stay possible, because old sites use Latin-1.
- The check refuses routes of a site that only differ in such a spelling and have different logins.
- The key of the cache begins with the number of the site. The cache is new with each configuration, so the
  number always means the same.
- Answers of protected routes are always `private`, whatever the backend or the site says.
- A login cannot give headers of the request itself to the backend, such as `Authorization`. Because the
  headers of a login are removed on every site, it would take them from all visitors.

**Consequence.** Backends that expect names of users from a proxy in front of 3lisx do not get them any more. There
are no trusted proxies yet, and nothing would tell them from a visitor. Configurations whose login names
`Authorization`, `Proxy-Authorization`, `Content-Type`, `Content-Encoding` or `Set-Cookie` are refused with
the reason. Backends can have rules that nobody here knows, for example short names of files in
Windows (`ADMIN~1`). The safe way stays to protect the whole site and to open single paths with `public`.

## ADR-0056: Files behind links

**Status:** accepted, 2026-12-20

**Context.** Hidden files and the source code of programs were recognised by the requested name. A link
`public.txt` to `.env` in the same directory delivered it, as did the copy `a.css.gz` of a style sheet. Files were
looked at before they were opened, so one that was exchanged for a named pipe in between kept a
thread for ever. The source code of other programs than PHP was only protected by a route with an `ending`, not by
one for a single script, and not from other sites with the same directory.

| How to find the real name | Assessment |
| --- | --- |
| Forbid links | Simple, but the usual way to activate a new release inside a site. |
| Resolve the name, then open the result | Between both, somebody can exchange a link again. |
| Open the file, then ask the operating system for the name of what is open | No gap. Needs `/proc`, which every system with systemd and every container has. |

| Which endings to protect | Assessment |
| --- | --- |
| Those of all sites | One site that runs `.html` as a script would take all pages of the others away. |
| Those of the site, and of scripts in the same directories | Only where the file can really be a script. |

**Decision.** The last one in both tables.

- Files are opened without waiting, and then checked to be regular ones.
- Directories at the top that begin with two dots are no reason to refuse a file behind a link: a
  ConfigMap of Kubernetes consists of such links.
- A script may send 16 MiB of messages for the log, and then it ends. It did not stop others
  before either, because Tokio interrupts a task that always finds something to read. But it kept a
  processor busy until the time limit.
- The server behind a socket in a directory that everybody can write to has to belong to root or the user of 3lisx.

**Consequence.** Without `/proc`, files get status 404 or 500. A site that delivers files with the ending of one of its
single scripts as text no longer does so; the check warns about it. Hard links stay possible, because
nothing tells them from the original. Reserving one user for each web application limits who can create them.

## ADR-0057: Limits for processors and operators

**Status:** accepted, 2026-12-22

**Context.** TLS handshakes and compressing the answers of backends compute in the threads that serve
all requests. A flood of handshakes from many addresses kept visitors with an open connection waiting.
A backend that sent single bytes caused a compressed piece for each. Large files were read in threads
without the limit that other work with the disk has. An operator could empty the cache or start a
security check without pause, and every login added a session that stayed for up to 12 hours.

| How to limit handshakes | Assessment |
| --- | --- |
| A number of handshakes at a time, for example 512 | Whoever opens 512 connections and stays silent keeps everybody else out for 10 seconds, again and again. |
| A share of the processors, held only while computing | Silent clients hold nothing. Visitors and handshakes take turns. |

| When to flush compressed data | Assessment |
| --- | --- |
| After every piece of the backend | A page that is built while it is sent arrives at once. Single bytes cost a flush each. |
| Only after 4 to 8 KiB | Few flushes. A page that sends its beginning and then waits for its database reaches nobody. |
| When the backend pauses, at most every 100 ms | The beginning arrives at once, single bytes are collected. |

**Decision.**

- Handshakes and compressing answers of backends use half of the processors, rounded up, and only
  while they compute. Further ones wait for a place in the order of their arrival.
- The compressed data of an answer is flushed when the backend pauses, at most every 100 ms.
- Large files are read with the same 128 threads as everything else on the disk.
- Answers that arrive for the cache count with the key, and requests with more than 8 KiB of address and
  `Accept-Encoding` do not use the cache.
- All limits for requests per second of a configuration share the memory for 500,000 addresses. Each
  remembers at most 50,000, with more than ten limits fewer.
- An account empties the cache at most every 10 seconds and checks the same site at most every 30
  seconds. Others are not affected.
- A user has at most 20 sessions. A new one ends those that were not used for the longest time.

**Consequence.** On a machine with one processor, a handshake waits until the current one is done.
A page that is compressed and sends many small parts arrives in pieces every 100 ms. A configuration with
many limits forgets addresses earlier, so a client with many addresses gets its burst again sooner.
Scripts that empty the cache after each step of a deployment get status 429 with `Retry-After`.

## ADR-0058: Whom automatic certificates must come from

**Status:** accepted, 2026-12-22

**Context.** A certificate that 3lisx obtained only had to cover the hosts and to have a chain in
order. Whoever could answer in place of the authority, or write into the storage, could give it a
self-signed certificate or one with further names. A chain that led to no trusted root only caused a
warning, because certificates from files may come from an internal CA. For certificates that 3lisx
orders itself, it knows whom to expect.

| Which roots count | Assessment |
| --- | --- |
| Only those of the system | The staging environment of Let's Encrypt, Pebble and internal authorities could not be used. |
| Those of the system, with a switch to turn the check off | A switch that is set once for a test stays set in production, and nobody sees it. |
| Those of the system, or only those of a PEM file in `[acme]` | Each authority can be used, and none is trusted beyond its own roots. |

**Decision.**

- A certificate that 3lisx obtains must lead to a root, and its names must be exactly the ordered
  hosts. Otherwise, the old one stays and the attempt counts as a failure.
- The roots are those of the system. `roots` in `[acme]` replaces them by the certificates of a PEM
  file. The file must not be writable by others, and all certificates in it must be readable.
- Certificates from files keep the warning, because a person chose them.
- The certificate of the management is not checked against roots, but must be valid and fit its key.

**Consequence.** Configurations for the staging environment or an internal authority without `roots`
get no certificate until `roots` is added; the log says so. Earlier versions refuse `roots`.

## ADR-0059: Importers as features

**Status:** accepted, 2026-12-25

**Context.** The importers of Caddy, HAProxy and Traefik are about half of the code of `elisx-import`,
about 9,400 lines with their tests, and Traefik brings a parser for YAML. Who moves from NGINX or Apache
needs none of them. The server `3lisx` contains no importer, only `3lisx-migrate` does.

| How to separate them | Assessment |
| --- | --- |
| Remove them | Commands that people use would be gone. ADR-0027 and ADR-0028 decided to have them. |
| A crate for each, over a crate for what they share | Hard borders, but about twelve shared modules would become public, and four crates more to maintain. |
| Features of `elisx-import`, passed on by `3lisx-migrate` | Few lines, the shared code stays private. A build can leave each one out. |

**Decision.**

- `caddy`, `haproxy` and `traefik` are features of `elisx-import` and `elisx-migrate`, all on by
  default. Releases contain all of them.
- A build without one refuses its command with "this build of 3lisx-migrate has no importer for …",
  it does not treat the program as unknown.
- CI also checks a build without any of them, so that they do not grow together again.

**Consequence.** `cargo build --release -p elisx-migrate --no-default-features --features caddy` builds
a tool with the importers of NGINX, Apache and Caddy only. Nothing changes for releases and their users.
