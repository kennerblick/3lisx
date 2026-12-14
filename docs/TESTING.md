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

For the GUI, with Node.js. The browser tests use the real executable:

```console
cd web
npm ci
npm run check
npm run build
cargo build
npx playwright install --with-deps chromium firefox
npm test
```

The Rust version is pinned in `rust-toolchain.toml` and installed by `rustup`.
Tests for file permissions only run on Linux and other Unix systems. The TLS tests
need the `openssl` command, version 3.5 or later, the HTTPS tests need `curl` with
HTTP/2. The test of automatic certificates needs
[Pebble](https://github.com/letsencrypt/pebble/releases), the test server of Let's
Encrypt, as `pebble` in the `PATH`. The test of the import needs the command `nginx`, which does not
have to run. The tests fail without them and are not skipped.

### Fuzzing

Needs nightly Rust, a C++ compiler and `cargo install cargo-fuzz`. The targets are
in `fuzz/fuzz_targets/`, each begins with the property it checks.

```console
cargo +nightly fuzz run route_path -- -max_total_time=60
mkdir -p fuzz/corpus/config
cargo +nightly fuzz run config fuzz/corpus/config examples -- -max_total_time=60
```

A finding is stored below `fuzz/artifacts/`. Turn it into an ordinary test, then fix it.

## Test levels

| Level | Purpose | From |
| --- | --- | --- |
| Unit | Rules and edge cases, next to the code | now |
| Command line | Exit codes and messages of the real executable | now |
| Examples | Every file in `examples/` is valid | now |
| TLS | Every profile against OpenSSL, allowed and forbidden combinations; one test per certificate check | now |
| Protocol | Request smuggling, malformed messages, limits, timeouts | now |
| Integration | Server with real connections and a backend, HTTPS with `curl` | now |
| Static files | Attempts to leave the directory, links, hidden files, parts, large files under load | now |
| WebSocket | Messages in both directions, refusal, silence, reload, shutdown | now |
| Single sites | Only the difference is written, comments stay, conflicts and mistakes change nothing | now |
| OpenAPI document | Valid, same paths, methods and roles as the API, answers fit the schemas | now |
| Audit log and history in the API | Entries after known actions, return to an older version | now |
| Management | Activation with all refusals, roles, expired and deleted tokens, edits by others | now |
| Login | Sessions and their end, requests from other websites, guessing, changed passwords | now |
| Second factor | Codes of RFC 6238, used and recovery codes, guessing from many addresses, removal | now |
| Security check | Every finding, names that are left out, roles, entry in the audit log | now |
| Control socket | Results of commands, conflicting changes, refused requests, occupied socket | now |
| History | Return to an older version by hand and with `rollback`, refusals, changed files, no place to write | now |
| Metrics | Figures after known requests, no labels from clients | now |
| Backends | Servers fail and return, also under load; no request is sent twice | now |
| Certificates | Obtaining, renewing and failing against Pebble | now |
| Import | Each translated setting, nothing becomes accessible, every other setting has a note, real NGINX, Apache and HAProxy give the same answers as 3lisx. For Traefik and Caddy, the expected answers come from their documentation, not from running servers | now |
| Known attacks | Vulnerabilities of NGINX and Apache, see [KNOWN_ATTACKS.md](KNOWN_ATTACKS.md) | now |
| Fuzzing | Configuration, host, path and headers of requests, import | now |
| Activation | Failure at every step, change under load, rollback | M2 |
| End to end | Installed service and container with as few rights as possible: start, mistake, reload, update, stop | now |
| GUI | Sites from the form to the running server, changes by others, return to a version, expiring certificates, login, password, second factor, end of a session, small screens, strict policy; in Chromium and Firefox | now |
| Performance | Fixed hardware, published method, comparison with NGINX, Caddy, HAProxy and Traefik | M7 |

Performance numbers are only published with the method and raw data.

## CI

Defined in [`.github/workflows/`](../.github/workflows). The checks run for pull
requests, for `main` and weekly, because new vulnerabilities are published without a
change here. Fuzzing takes a minute per target for pull requests and an hour every
week.

| Required check | Status |
| --- | --- |
| Build, format, lint, unit tests | configured |
| Integration tests | configured |
| Dependency audit | configured: advisories, licences, sources, `npm audit` for the GUI |
| Security checks | configured: no `unsafe`, strict lints, audit, CodeQL, fuzzing |
| Documentation | configured: API documentation builds, links inside the repository work |
| Container build and image scan | configured |
| Software bill of materials, signatures | M8, with the first release |

Rules for workflows: read-only token, actions pinned to a commit, updates by
Dependabot. `main` should be protected so that changes need a pull request with
passing checks. The maintainer has to set that in the repository settings.

## Description of larger changes

So that people and different AI systems can continue each other's work, a pull
request states: goal, affected modules, implementation, tests with results, known
limitations and open points. Author and reviewer should not be the same person or
AI system. Security-relevant changes also need a review by a person.
