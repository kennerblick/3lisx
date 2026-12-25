# Testing and CI

A feature is finished when its tests pass in CI, not when it compiles. Tests are
not skipped to get a green build.

## Run the checks locally

```console
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo clippy -p elisx-migrate --all-targets --no-default-features -- -D warnings
cargo test -p elisx-import --no-default-features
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

Needs nightly Rust (CI pins it in `.github/workflows/fuzz.yml`), a C++ compiler and `cargo install cargo-fuzz`. The targets are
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
| Examples | Every file in `examples/` is valid; the one of 3lis.de answers like a real NGINX | now |
| TLS | Every profile against OpenSSL, allowed and forbidden combinations; one test per certificate check | now |
| Protocol | Request smuggling, malformed messages, limits, timeouts | now |
| Integration | Server with real connections and a backend, HTTPS with `curl` | now |
| Static files | Attempts to leave the directory, links, hidden files, parts, large files under load | now |
| PHP | Paths that could run other files, forged headers, broken, slow and cut off answers of a FastCGI server; a real php-fpm | now |
| Login | Attempts to get around it: other spellings of a path, forged names and paths, another site with the same backend, a login server that fails, is silent or slow; a real Authelia with login, groups and a forbidden page | now |
| WebSocket | Messages in both directions, refusal, silence, reload, shutdown | now |
| Single sites | Only the difference is written, comments stay, conflicts and mistakes change nothing | now |
| OpenAPI document | Valid, same paths, methods and roles as the API, answers fit the schemas | now |
| Audit log and history in the API | Entries after known actions, return to an older version, no activation without an entry, a flood of refusals | now |
| Management | Activation with all refusals, roles, expired and deleted tokens, edits by others | now |
| Login | Sessions, their list and their end, requests from other websites, guessing from one and from many addresses, changed passwords | now |
| Limits of the management | Silent connections, half a request, many passwords at once | now |
| Second factor | Codes of RFC 6238, used and recovery codes, guessing from many addresses, removal | now |
| Security check | Every finding, names that are left out, roles, entry in the audit log | now |
| Control socket | Results of commands, conflicting changes, refused requests, occupied socket, users that are not listened to, directories of others | now |
| History | Return to an older version by hand and with `rollback`, refusals, changed files, no place to write | now |
| Metrics | Figures after known requests, no labels from clients | now |
| Logs | Every format with hostile texts, read with the expressions of attack-monitor and fail2ban; secrets in queries, limits, failed handshakes, renamed files, an output that blocks | now |
| Cache | Kept and expired answers, personal requests and answers, codings, emptying, unused answers make room; many requests at once, the memory that the process really needs; compressed files | now |
| Backends | Servers fail and return, also under load; no request is sent twice | now |
| Certificates | Obtaining, renewing and failing against Pebble | now |
| Migration assistant | Units, commands and listening programs are read correctly; a site of a real NGINX is taken over, nothing is written without a yes, an existing configuration stays; a trial next to NGINX that answers the same, is restricted like the service, only reachable from the machine and leaves nothing behind; forged records and planted links; the switch to 3lisx and back, with the services exactly as before; answers before and after are compared | now |
| Survey | Links, `robots.txt`, every finding, limits, other ports, pages without an answer, a small site on the same machine | now |
| Import | Pipes, devices, huge files and files that include each other are refused, large real ones are not. Each translated setting, nothing becomes accessible, every other setting has a note, real NGINX, Apache and HAProxy give the same answers as 3lisx. For Traefik and Caddy, the expected answers come from their documentation, not from running servers | now |
| Known attacks | Vulnerabilities of NGINX and Apache, see [KNOWN_ATTACKS.md](KNOWN_ATTACKS.md) | now |
| Fuzzing | Configuration, host, path and headers of requests, import, also with files that include each other, certificates. What the weekly run finds interesting is kept for the next runs. Not WebSocket, whose contents 3lisx passes on unread, nor JSON from authorities and for the API, which only `serde_json` reads | now |
| Activation | Failure at every step, change under load, rollback | M2 |
| End to end | Installed service and container with as few rights as possible: start, mistake, reload, update, stop | now |
| Upgrade and restore | The build before a change is filled with configuration, history, a user, a token and an audit entry, then updated; a backup is restored on a machine without 3lisx whose users have other numbers | now |
| GUI | Sites from the form to the running server, changes by others, return to a version, expiring certificates, login, password, second factor, end of a session, small screens, strict policy; in Chromium and Firefox | now |
| Performance | Comparison with NGINX, Apache, HAProxy, Caddy and Traefik on the same machine, see [PERFORMANCE.md](PERFORMANCE.md) | by hand |
| Long running | Hours of steady load while configuration and certificate change, see [below](#long-running-test) | by hand |

Performance numbers are only published with the method and raw data.

## Import of real configurations

On 2026-12-14 the importers translated 121 public configurations from GitHub, about 25 per
server, one per project. They were kept outside the repository and nothing in them was run.
Most are parts of a configuration, so each got the smallest frame that the server needs, for
example `http { }` for NGINX or entry points for Traefik. Templates were skipped.

| Server | Files | Templates | With active sites | Only commented-out sites |
| --- | --- | --- | --- | --- |
| NGINX | 25 | 2 | 13 | 3 |
| Traefik | 25 | 0 | 9 | 1 |
| Caddy | 25 | 0 | 19 | 1 |
| Apache | 21 | 1 | 7 | 3 |
| HAProxy | 25 | 8 | 2 | 3 |

No import crashed or wrote an invalid result. Most of the others need host names that the
files do not contain, which the notes say. Every line without a note of its own was looked
at: it was translated, part of something with a note, or the same setting as the line before.
For Traefik, the import itself notes every setting that it has not read.

Found and fixed: hosts that only a pattern of HAProxy names were missing without a note;
Traefik named settings of left-out routers and lists of entry points as unknown; a site file
of NGINX without `http { }` got misleading notes; without any site, the only message was that
a listener is required.

## Long-running test

[`bench/soak.sh`](../bench/soak.sh) keeps 3lisx under steady load over HTTPS, in turns for a
forwarded answer and a file. Every five minutes, in the middle of a minute of load, it
switches between two configurations that differ by one route, issues a new certificate and
reloads. For each minute it records requests per second, p99, failed requests, memory, open
files and threads in `soak.csv`. The certificate is replaced as a file; renewals over ACME
are tested against Pebble.

```sh
MINUTES=240 RATE=2000 bench/soak.sh bench/results/<date>-soak
```

Run on 2026-12-15 on the notebook of the [benchmarks](PERFORMANCE.md), 4 hours with 2,000
requests per second, about a quarter of what 3lisx can answer there. Raw data in
[`2026-12-15-soak`](../bench/results/2026-12-15-soak/soak.csv).

| | First half hour | Last half hour | Highest |
| --- | ---: | ---: | ---: |
| Memory | 17.0 MiB | 19.4 MiB | 19.7 MiB |
| Open files | 23 | 27 | 53 |
| Threads | 17 | 16 | 65 |
| p99 | 4.7 ms | 3.7 ms | 20 ms |

- No request failed, all 48 reloads succeeded, the rate stayed at 2,000 requests per second.
  The log of errors holds only the two expected warnings of each start and reload: the
  certificate comes from a test authority, and the files are served over plain HTTP too.
- Open files and threads go up and down with the load: forwarding keeps connections to the
  backend, files use threads that end when they are idle.
- Memory rose from 13.5 to 17.7 MiB in the first half hour and by 0.6 MiB in the last two
  hours. Reloads did not add to it: in minutes with a reload it went down by 0.3 MiB in total.
  This looks like the allocator keeping freed memory, but four hours cannot rule out a slow
  leak. A run of several days would.

Repeated on 2026-12-20 with the smaller buffers for answers, again 4 hours with 2,000 requests per
second. Raw data in [`2026-12-20-soak`](../bench/results/2026-12-20-soak/soak.csv), medians:

| | First half hour | Last half hour | Highest |
| --- | ---: | ---: | ---: |
| Memory | 17.1 MiB | 18.6 MiB | 18.9 MiB |
| Open files | 18 | 20 | 53 |
| Threads | 14 | 14 | 44 |
| p99 | 2.6 ms | 2.5 ms | 14.1 ms |

No request failed, and all 48 reloads succeeded. Memory rose by 0.3 MiB in the last two hours, less than in the
first run, but a slow leak is still not ruled out.

## Memory under attack

[`bench/attack.py`](../bench/attack.py) starts 3lisx with its default limits and attacks it from 100
addresses with up to 10,000 connections: silent ones, unfinished headers, large headers, files and
answers that nobody reads, uploads for a silent backend, and two of them together. It records the
memory that systemd would count, and asks as an ordinary visitor. It needs Linux with cgroup v2 and
root, so use a machine for tests:

```sh
sudo bench/attack.py target/release/3lisx results.csv
```

The results are in [PERFORMANCE.md](PERFORMANCE.md#memory-under-attack). `mixed-full` repeats the worst
attack with a full cache, full compressed files and a log that nobody reads.

[`bench/handshakes.sh`](../bench/handshakes.sh) measures how long a visitor with an open connection waits
while 1,000 clients start TLS handshakes. It needs `oha` and compares several builds:

```sh
bench/handshakes.sh results.csv before=old/3lisx now=target/release/3lisx
```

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
| Software bill of materials | configured: CycloneDX of the image, the GUI and the build, checked and kept as an artifact (ADR-0033) |
| Releases | configured: on changes of the workflow, both architectures are built, tested and listed without publishing; a tag publishes with attestations (ADR-0034); the Debian package is installed, run, updated and removed on both architectures; `get.sh` installs it from a folder, and refuses a changed package, one without an attestation and a machine without `gh` |

Rules for workflows: read-only token, actions pinned to a commit, updates by
Dependabot. `main` should be protected so that changes need a pull request with
passing checks. The maintainer has to set that in the repository settings.

## Description of larger changes

So that people and different AI systems can continue each other's work, a pull
request states: goal, affected modules, implementation, tests with results, known
limitations and open points. Author and reviewer should not be the same person or
AI system. Security-relevant changes also need a review by a person.
