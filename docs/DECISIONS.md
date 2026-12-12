# Architecture decisions

One section per decision. **Proposed** means the maintainer still has to approve
it. Accepted decisions are not rewritten; a new one replaces them.

| ADR | Decision | Status |
| --- | --- | --- |
| [0001](#adr-0001-rust) | Rust | Proposed, in use |
| [0002](#adr-0002-licence) | Apache-2.0 | **Proposed, approval needed** |
| [0003](#adr-0003-technical-name-elisx) | Technical name `elisx` | Proposed, in use |
| [0004](#adr-0004-http-stack) | `hyper` and Tokio | Proposed |
| [0005](#adr-0005-tls-stack) | `rustls` with `aws-lc-rs` | Proposed |
| [0006](#adr-0006-configuration-file-as-source-of-truth) | TOML file as source of truth | Proposed, in use |
| [0007](#adr-0007-separate-management-process) | Separate management process | Proposed |
| [0008](#adr-0008-sqlite-for-management-data) | SQLite, no PostgreSQL for now | Proposed |
| [0009](#adr-0009-http3-comes-late) | HTTP/3 late and optional | Proposed |
| [0010](#adr-0010-english-as-project-language) | English as project language | Proposed, in use |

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

**Recommendation.** Apache-2.0. Infrastructure software depends on wide adoption,
and the patent grant matters for cryptography. MPL-2.0 is the better choice if
modifications of 3lisx itself should remain open.

**Until approved** there is no `LICENSE` file and packages are marked as not
publishable. All current dependencies are permissively licensed and fit both
options.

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
