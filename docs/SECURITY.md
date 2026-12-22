# Security

## Reporting a vulnerability

Please do not open a public issue. Use **Security → Report a vulnerability** in
the GitHub repository. There is no release yet, so there are no supported
versions and no security updates.

<!-- The maintainer must enable "Private vulnerability reporting" in the
repository settings for this to work. -->

The rest of this document describes what 3lisx does today. Nothing here has been checked by outsiders
yet.

| Section | State |
| --- | --- |
| [Principles](#principles), [threat model](#threat-model) | Implemented, with tests |
| [TLS profiles and certificates](#tls-and-post-quantum-policy) | Implemented and tested with OpenSSL. Planned: the key exchange in the GUI, so far only in the log and the metrics |
| [Security checks for users](#security-checks-for-users) | Implemented |
| [Review](#review) | By people: still missing |

What is missing or accepted as a risk is listed in
[SECURITY_REVIEW.md](SECURITY_REVIEW.md#known-gaps-and-accepted-risks) and
[KNOWN_ATTACKS.md](KNOWN_ATTACKS.md#known-gaps).

## Principles

1. The default is the secure choice. Weaker settings must be requested and
   produce a warning in CLI, API and GUI.
2. No own cryptography and no own HTTP or TLS parsers.
3. An error stops the action. Nothing falls back to a weaker mode.
4. The public side and the management side are separate processes with separate
   rights.
5. `unsafe` Rust is forbidden in this repository by a lint.

## Threat model

Attacks that worked against other servers are listed with their tests in
[KNOWN_ATTACKS.md](KNOWN_ATTACKS.md).

Protected assets: private keys, the traffic, the configuration, administrator
access and the backends.

| Attacker | Attack | Measures |
| --- | --- | --- |
| Anyone on the internet | Request smuggling | `hyper` as the only parser; malformed lengths are refused; requests are rebuilt for the backend, never copied through; a connection is closed after every request with `Transfer-Encoding` |
| | Resource exhaustion: slow requests, many connections, HTTP/2 resets | Timeouts and limits for connections, TLS handshakes and requests at a time, each also per client, for the requests that a backend gets at a time, for headers, bodies and streams, and for the speed of clients, all active by default; optional limits for requests per second, client and site or route ([values](ARCHITECTURE.md#limits), [ADR-0040](DECISIONS.md#adr-0040-limits-against-overload)) |
| | Running files that are no scripts | Only existing files whose whole path fits, no `PATH_INFO` ([rules](ARCHITECTURE.md#php)) |
| | Reading files outside the web root | Ambiguous paths are refused, no links leading outside, no hidden files and no source code of programs, also not behind links, no directory listing ([rules](ARCHITECTURE.md#static-files)) |
| | Reaching another site through a wrong host name | No default site; host name and TLS server name must match |
| | Forged `X-Forwarded-*` headers | Always removed and set anew, together with the usual headers for names of users ([ADR-0055](DECISIONS.md#adr-0055-what-backends-could-misread)); there are no trusted proxies |
| | Getting around a [login](ARCHITECTURE.md#login) | Only a clear yes of the login server lets a request pass; paths that a backend could read differently are refused, also other spellings of protected ones; names of users from clients are removed on every site, in every spelling; headers that name another path are removed ([ADR-0036](DECISIONS.md#adr-0036-login)) |
| Compromised login server | Sending visitors to another page, setting cookies | Only its status and the configured headers count, the page comes from the configuration |
| Administrator | Opening a protected route by mistake | API and GUI warn before the change |
| | Cache poisoning, answers for one visitor reaching another | Off by default; only answers the backend marks for everybody, in any spelling, never with `Authorization`, `Cookie`, `Set-Cookie` or a body in the request; site, scheme, host, path, query and `Accept-Encoding` in the key ([ADR-0032](DECISIONS.md#adr-0032-cache), [ADR-0044](DECISIONS.md#adr-0044-memory-and-order-of-the-cache)) |
| On the network path | Downgrade or recording for later decryption | TLS 1.3 and hybrid key exchange by default |
| Compromised backend | Misleading headers, endless responses | Hop-by-hop headers removed, limits for response headers, timeouts |
| On the management network | Password guessing, CSRF, XSS | Login rate limit, Argon2id, optional second factor, origin check, strict Content Security Policy |
| Reader or operator of the management | Gaining more rights, reading keys through a new site | Only administrators activate configurations, checked in the API, not in the GUI; audit log ([ADR-0041](DECISIONS.md#adr-0041-only-administrators-activate)) |
| | Finding out which files exist | Checks of others judge only the text, the server is not asked |
| | Slowing down the management with large checks | Limits for their number, size and entries |
| | Reaching internal systems with a [security check](#security-checks-for-users) | Only names of the active configuration and ports of own listeners; no contents in the result; one check at a time |
| Local user | Reading keys, using the control socket | File permissions: keys are checked at the start, the [socket](ARCHITECTURE.md#control-socket) is created for its owner, and one group if set up so |
| Compromised service or management | Gaining root through the migration assistant | Its record is only for root and can only name known web servers; files are replaced, links not followed ([ADR-0054](DECISIONS.md#adr-0054-what-the-migration-assistant-trusts)) |
| Supply chain | Malicious or vulnerable dependency | `cargo-deny` for vulnerable, unmaintained, withdrawn and duplicate crates; locked versions, no scripts of npm packages, CI actions pinned to commits, few dependencies; a [list](DECISIONS.md#adr-0033-software-bill-of-materials) of everything in the image and of the crates and npm packages of the build, without toolchain and base images, also of the C code of `aws-lc` and SQLite as versions of `aws-lc-sys` and `libsqlite3-sys` |
| | Exchanged package or installer | [Attestations](DECISIONS.md#adr-0049-what-the-installer-promises) of the build, which `get.sh` insists on |
| Files of other servers | Using up the memory or never ending, while the migration runs as root | Limits for size, number and settings, only regular files |

Not covered: an attacker with root rights on the server, administrators of the management, who
decide what the server delivers and so can publish every file that it can read, also private keys,
and volumetric attacks that saturate the network link.

### Management access

- Listens on `127.0.0.1` by default and only speaks HTTPS.
- Listening on another address must be configured and produces a warning in the check, in the API and
  in the GUI.
- Under a name of its own it sends `Strict-Transport-Security` for a year. Browsers then use HTTPS for
  every port of this name, so do not choose one that also serves pages over HTTP.
- There is no default password. [Users and tokens](ARCHITECTURE.md#api) are created on the
  command line.
- Passwords are stored with Argon2id ([ADR-0020](DECISIONS.md#adr-0020-passwords-and-sessions)). Wrong
  ones block an address for some time and slow down all attempts for the same user, with an alarm in
  the audit log ([ADR-0045](DECISIONS.md#adr-0045-slower-instead-of-locked-out)). An attacker with many
  addresses still gets about two attempts in a second, so do not make the management public.
- On `127.0.0.1`, all users of the machine look alike. One of them can occupy the 16 connections of this
  address, but not stop the sites or the command line.
- Nothing is activated without an entry in the audit log, and no account can fill the disk with
  entries of the audit log ([ADR-0046](DECISIONS.md#adr-0046-what-the-audit-log-guarantees)). The
  [history](ARCHITECTURE.md#history) keeps every activated version without a limit, so an
  administrator can fill the disk with activations.
- The server only listens to root, its own user and `elisx-admin` on the control socket, whoever else
  is in the group ([ADR-0047](DECISIONS.md#adr-0047-who-may-use-the-control-socket)).
- Only administrators can activate a configuration. Give this role only to those who may read the
  private keys as well.
- Readers see the whole configuration with all paths, addresses and header values.
- Runs as its own user that cannot read private keys
  ([ADR-0015](DECISIONS.md#adr-0015-rights-of-the-management-process)).
- The GUI may only run its own script and load its own files, and no other page may embed it.
- Users can protect their login with the code of an authenticator app
  ([ADR-0025](DECISIONS.md#adr-0025-second-factor)). It is optional, and tokens do not need it.
- `management.db` contains the secrets of these apps in readable form. Protect backups of it. The
  management does not start if other users have access to its directory.

## TLS and post-quantum policy

### Four separate questions

"Post-quantum TLS" mixes up four mechanisms that protect different things:

| Mechanism | Protects against | Post-quantum today |
| --- | --- | --- |
| Key exchange | Recording now, decrypting later | Yes: hybrid ML-KEM |
| Key in the server certificate | Impersonating the server | ML-DSA keys are implemented in `rustls`, but public CAs do not offer such certificates |
| Signature of the CA on the certificate | Forged certificates | As above |
| Signature during the handshake | Impersonating the server in a live connection | Follows from the certificate key |

Hybrid key exchange is the urgent part, because recorded traffic cannot be
protected afterwards. A classical certificate only becomes a problem once a
capable quantum computer exists. Log and metrics name the key exchange of a connection, and
3lisx never calls a connection with a classical certificate "post-quantum safe" without that
qualification. The same is planned for the GUI.

### Profiles

The profile is set per listener. Within a profile there are no switches for
single algorithms, so every supported combination can be tested.

| | `strict` | `hybrid-p384` | `modern` (default) | `compatibility` |
| --- | --- | --- | --- | --- |
| Protocol | TLS 1.3 | TLS 1.3 | TLS 1.3 | TLS 1.3, TLS 1.2 |
| Hybrid groups | `X25519MLKEM768`, `SecP384r1MLKEM1024` | same | same | same |
| Classical groups | none | `P-384` | `X25519`, `P-384` | `X25519`, `P-384`, `P-256` |
| TLS 1.3 ciphers | AES-256-GCM, ChaCha20-Poly1305 | as `modern` | `strict`, plus AES-128-GCM | as `modern` |
| TLS 1.2 ciphers | none | none | none | ECDHE with AES-GCM or ChaCha20-Poly1305 |
| Certificate keys | ECDSA P-384, ML-DSA-65, ML-DSA-87 | as `modern` | `strict`, plus ECDSA P-256, RSA from 3072 bits | `modern`, plus RSA from 2048 bits |
| Who is locked out | Clients without hybrid key exchange | Clients with neither hybrid key exchange nor P-384 | Clients without TLS 1.3 | Clients without TLS 1.2 or forward secrecy |
| Warning shown | Reduced reach | Reduced reach | none | Permanently visible |

Excluded everywhere: SSL 2 and 3, TLS 1.0 and 1.1, CBC and RC4 ciphers, 3DES,
RSA key exchange, SHA-1 signatures, 0-RTT data, and renegotiation.

Notes:

- `modern` and `hybrid-p384` prefer hybrid groups but accept classical ones. Such connections are
  not protected against later decryption. The metric
  `elisx_tls_handshakes_total` counts the negotiated groups, which shows whether a switch to `strict` is
  realistic. Those with `X25519` are the ones that `hybrid-p384` refuses.
- `hybrid-p384` is for operators whose rules allow only P-384 as a classical group
  ([ADR-0053](DECISIONS.md#adr-0053-tls-profile-hybrid-p384)). The only difference to `modern`
  is that clients without P-384 are refused. It does not protect from later decryption either.
- As a server, `rustls` ranks the groups itself: hybrid ones, then P-384, then the others. Between
  two hybrid groups, the order of the client counts. Clients without hybrid key exchange usually
  need one more round trip, because they send a key for P-384 only when asked.
- `SecP384r1MLKEM1024` is for environments with high requirements. Of the hybrid
  groups, [RFC 10024](https://datatracker.ietf.org/doc/rfc10024/) marks only
  `X25519MLKEM768` as recommended.
- TLS 1.2 has no hybrid key exchange. `compatibility` is the only profile that
  enables it, and the configuration checker already warns about this profile.
- Hybrid key exchange adds about 1.2 kB to the first client message. Some old
  network devices fail on this. Such clients appear in the log as `tls handshake failed`, or not at all.
- Connections to HTTPS backends and certificate authorities use the algorithms of `modern`, always
  send the name of the server, resume up to 256 sessions from memory and send no early data.
- Session resumption stays in server memory, 4,096 sessions for each listener. Each activation
  starts without any. Stateless tickets remain off until automatic key rotation exists.
- The server chooses the cipher, in the order of the table. Data before the end of the handshake
  (0-RTT) is neither accepted nor sent.
- TLS 1.2 in `compatibility` needs the extended master secret (RFC 7627). OpenSSL has it since
  version 1.1.0 of 2016, older clients are refused.

The table is implemented in `crates/tls`. Tests negotiate every group and cipher in
it with OpenSSL and make sure that others are refused.

### Certificates

`3lisx check` verifies the following. Starting and reloading use the same checks:

- Certificate and key exist, are readable, belong together, are regular files and have at most 1 MiB.
- The key may be read by its group, but neither changed by it nor read by others.
- The chain is complete and in the right order.
- All certificates of the chain are valid now. A warning is given when less than a
  fifth of the lifetime is left.
- The files are read once. What was checked is what is used, even if somebody exchanges the files
  a moment later.
- Every host name of the site is covered by a subject alternative name. The
  common name is ignored, as in browsers.
- Key type and size of the server certificate fit the profile. Keys of CA
  certificates are not judged, because the CA chooses them.

A certificate from files whose chain does not lead to a root trusted by the system produces a
warning, not an error. Internal CAs are a supported use case, and they cannot be told apart from
a missing intermediate certificate. Revocation is not checked.

ML-DSA certificates also produce a warning, because most clients do not accept them
yet.

Problems of an automatic certificate are only warnings, because a new one is requested. Until
then, it is not used if it has expired or does not fit the profile: handshakes for its hosts are
refused ([ADR-0042](DECISIONS.md#adr-0042-certificates-in-force)). A new one has to pass the same
checks before it replaces the old one. An automatic certificate must also lead to a root of the
authority and name no host that was not ordered, otherwise it is not used
([ADR-0058](DECISIONS.md#adr-0058-whom-automatic-certificates-must-come-from)).

The management creates its own certificate for `localhost` with a P-256 key. People compare its
fingerprint, so nobody has to sign it. If it has expired or does not fit its key, the management does
not start and names the files to remove for a new one.

The directories and files of automatic certificates must belong to the user that runs 3lisx, must
not be links, and others must not have access. Private keys are erased from memory after they were
read or written, as far as the libraries allow it: the TLS library keeps the keys in use, and the
ACME library its account key. The systemd units switch off dumps of the memory (`LimitCORE=0`).
Messages about mistakes in the configuration name the line, but do not repeat it.

Certificate authorities are contacted
with the same algorithms as backends, and answers to their challenges are only given for
tokens that are expected at that moment.

Automatic certificates use ACME with Renewal Information (ARI), because fixed
intervals fail with
[lifetimes of 64 and later 45 days](https://letsencrypt.org/2026/10/07/64-day-certs.html).
Let's Encrypt is working on
[Merkle Tree Certificates](https://letsencrypt.org/2026/12/03/crypto-algorithms)
as its post-quantum solution. 3lisx does not support them.

## Security checks for users

An operator can let 3lisx look for weaknesses of a site, in the GUI or with
`POST /sites/{name}/scan` ([ADR-0024](DECISIONS.md#adr-0024-security-checks)). Nothing runs
by itself. Every finding states what was observed and how to fix it.

| Source | Findings |
| --- | --- |
| Settings | Content without encryption, TLS profile `compatibility`, no limit for requests per second |
| Start page over HTTPS | Not reachable, certificate not accepted, server error, missing `Strict-Transport-Security`, `X-Content-Type-Options` or protection against embedding, software version in a header, cookies without `Secure` |
| Start page over HTTP | Not reachable, no redirect to HTTPS |

- Only host names of the active configuration are asked for, directly at their listeners. The names are
  not looked up, so a DNS entry cannot lead the check to an internal service
  ([ADR-0048](DECISIONS.md#adr-0048-security-checks-stay-on-the-machine)). At most 20 names, wildcards
  are left out.
- Each name gets one ordinary request per listener, with `3lisx-check` as `User-Agent`.
  Redirects are not followed, and contents are not read.
- Values of cookies are never shown. Results are not stored, the audit log only contains the number of
  findings.
- Wrong DNS entries, firewalls and routers are not noticed.
- Only the start page is looked at, so a check without findings does not prove that a site
  is secure.
- One check runs at a time. An account checks the same site at most every 30 seconds and empties the cache
  at most every 10 seconds, so that it cannot keep the server or the backends busy.

## Review

AI-generated reviews do not replace a human one. An independent security review
by people is a condition for version 1.0. [SECURITY_REVIEW.md](SECURITY_REVIEW.md) is the
starting point for it.
