# Project analysis

As of 2026-12-12, before the first commit.

## Repository

| Item | Finding |
| --- | --- |
| `github.com/kennerblick/3lisx` | Public and empty: no commits, branches, issues or pull requests |
| Licence, description | Not set |
| Source code, configuration, documentation | None |
| GitHub Actions, tests, releases | None |
| Technical debt, secrets in history | None, there is no history |

There was nothing to preserve or migrate, so every technology choice is open and
recorded in [DECISIONS.md](DECISIONS.md).

## Library check

The choices depend on what the libraries support today. These points were read
in the published crate sources, not taken from feature lists:

| Crate | Version | Finding |
| --- | --- | --- |
| `rustls` | 0.23.49 | `X25519MLKEM768` is the first default key exchange group with the `aws-lc-rs` provider. `SECP256R1MLKEM768` and `SECP384R1MLKEM1024` are included but not enabled by default. The `ring` provider has no ML-KEM. |
| `rustls` | 0.23.49 | ML-DSA-44, -65 and -87 are included for signing and for verification |
| `rustls` | 0.23.49 | The `tls12` feature is on by default, so a TLS 1.3-only setup must select protocol versions explicitly |
| `rustls` | 0.23.49 | Server defaults: no stateless tickets, no early data (0-RTT), 256 sessions in memory |
| `h3` | 0.0.9 | Its README calls the crate "still very experimental" |
| `pingora-core` | 0.9.1 | Offers a `rustls` feature. No HTTP/3 implementation found in the crate. |
| `instant-acme` | 0.8.6 | Supports ACME Renewal Information (ARI) and certificate profiles |

Reading the source shows that code exists, not that it interoperates. Handshake
tests against other TLS implementations are part of milestone M1
([TESTING.md](TESTING.md)).

## Outside developments that affect the design

- [RFC 10024](https://datatracker.ietf.org/doc/rfc10024/) (August 2026)
  standardises the three hybrid groups. Only `X25519MLKEM768` is marked
  "Recommended".
- Let's Encrypt moves to
  [64-day certificates on 2027-02-10](https://letsencrypt.org/2026/10/07/64-day-certs.html)
  and to 45 days in 2028. Renewal must follow ARI instead of a fixed interval.
- Let's Encrypt aims to make post-quantum
  [Merkle Tree Certificates generally available in early February 2027](https://letsencrypt.org/2026/12/03/crypto-algorithms),
  without a firm date. Whether the Rust crates support them still has to be
  examined.

## Constraints found

- The name `3lisx` starts with a digit. Cargo package names, environment
  variables and Linux user names must not. See
  [ADR-0003](DECISIONS.md#adr-0003-technical-name-elisx).
- `aws-lc-rs` compiles C code. Building from M1 on needs a C compiler, which
  matters for contributors and for reproducible builds.

## Risks

| Risk | Response |
| --- | --- |
| The scope is very large for a new project | Milestones that are each usable on their own. GUI and importers wait for a stable core. |
| HTTP parsing differences between proxy and backend (request smuggling) | Use `hyper` instead of an own parser. Dedicated tests in M1. |
| HTTP/3 library not mature | Comes late, behind a build feature, off by default |
| Much AI-written code, little human review | Small pull requests, written decisions, and an independent human security review before 1.0 |
