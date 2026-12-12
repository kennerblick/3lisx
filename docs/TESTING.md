# Testing and CI

A feature is finished when its tests pass in CI, not when it compiles. Tests are
not skipped to get a green build.

## Run the checks locally

```console
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check        # needs: cargo install cargo-deny
```

The Rust version is pinned in `rust-toolchain.toml` and installed by `rustup`.
Tests for file permissions only run on Linux and other Unix systems. The TLS tests
need the `openssl` command, version 3.5 or later. They fail without it and are not
skipped.

## Test levels

| Level | Purpose | From |
| --- | --- | --- |
| Unit | Rules and edge cases, next to the code | now |
| Command line | Exit codes and messages of the real executable | now |
| Examples | Every file in `examples/` is valid | now |
| TLS | Every profile against OpenSSL, allowed and forbidden combinations; one test per certificate check | now |
| Protocol | Request smuggling, malformed messages, limits, timeouts | M1 |
| Integration | Server with real clients and backends in one test process | M1 |
| Fuzzing | Configuration, request mapping, later the importers | M1 |
| Activation | Failure at every step, change under load, rollback | M2 |
| End to end | Installed package and container, ACME with the Pebble test server | M2 |
| API and GUI | OpenAPI conformance, roles, browser tests | M3, M4 |
| Performance | Fixed hardware, published method, comparison with NGINX, Caddy, HAProxy and Traefik | M7 |

Performance numbers are only published with the method and raw data.

## CI

Defined in [`.github/workflows/ci.yml`](../.github/workflows/ci.yml). It runs for
pull requests, for `main` and weekly, because new vulnerabilities are published
without a change here.

| Required check | Status |
| --- | --- |
| Build, format, lint, unit tests | configured |
| Integration tests | configured for the command line and TLS handshakes; server from M1 |
| Dependency audit | configured: advisories, licences, sources |
| Security checks | partly: no `unsafe`, strict lints, audit. CodeQL and fuzzing from M1 |
| Documentation | configured: API documentation builds, links inside the repository work |
| Container build and image scan | M2, with the first server |
| Software bill of materials, signatures | M8, with the first release |

Rules for workflows: read-only token, actions pinned to a commit, updates by
Dependabot. `main` should be protected so that changes need a pull request with
passing checks. The maintainer has to set that in the repository settings.

## Description of larger changes

So that people and different AI systems can continue each other's work, a pull
request states: goal, affected modules, implementation, tests with results, known
limitations and open points. Author and reviewer should not be the same person or
AI system. Security-relevant changes also need a review by a person.
