# Known attacks

Which kinds of vulnerabilities NGINX and Apache have had since 2021, and whether 3lisx
is open to the same attacks. As of December 2026, the sources list 55 vulnerabilities of
[NGINX](https://nginx.org/en/security_advisories.html) and about 125 of
[Apache](https://httpd.apache.org/security/vulnerabilities_24.html) for this period.

The tests send the attacks to a running 3lisx on the same machine. They show that known
patterns fail, not that there are no vulnerabilities. They are not a replacement for a
review by a person, and 3lisx has never been examined by outsiders.

## Tested

| Attack | Examples | 3lisx | Tests |
| --- | --- | --- | --- |
| Leaving the directory with encoded dots | CVE-2021-41773, CVE-2021-42013 | Status 400 | `routing.rs`, `files.rs` |
| Leaving the directory through links | | Status 404 | `files.rs` |
| Reading the source code of programs, also through copies (`.php~`, `.php.bak`), upper case or encoded letters | CVE-2024-38475, CVE-2024-40725 | **Was possible**, now status 404 | `files.rs`, `config/src/routing.rs` |
| Giving a hidden file or source code another name with a link, also as the compressed copy of a page, or while it is being opened | | **Was possible** for whoever can write to the directory, now status 404 | `files.rs`, `fastcgi.rs` |
| Exchanging a file for a named pipe while it is being opened, so that all threads wait | | **Was possible** for whoever can write to the directory, now nothing waits | `files.rs` |
| Reading the source code of a script through another site with the same directory, or next to a single script | | **Was possible** for other programs than PHP, now status 404 | `config/src/validate/tests.rs` |
| Endless messages of a script for the log | | Others never had to wait. Now it also ends after 16 MiB | `fastcgi.rs` |
| Putting an own socket in place of the one of PHP in a directory such as `/tmp` | | **Was possible**, now not used | `proxy/src/backend/fastcgi.rs` |
| Running an uploaded file as a script with `/picture.jpg/x.php` (`cgi.fix_pathinfo`), or a file outside of the directory | CVE-2019-11043 (needs the same paths) | Status 404, PHP is not asked | `fastcgi.rs`, `packaging/test/php.sh` |
| Changing settings of scripts with headers such as `Proxy` (httpoxy) or `Remote_Addr` | CVE-2016-5385 | Headers are removed | `fastcgi.rs` |
| Malformed, endless or cut off answers of a FastCGI server | | Status 502 or 504, later the connection ends | `fastcgi.rs` |
| Getting around the route for an ending with upper case, `/a.php/x` or encoded letters | | Reaches the same route | `files.rs`, `config/src/routing.rs` |
| Getting around a login that a configuration of NGINX had, because 3lisx chooses another route for `/a.PHP`, `/a.php/b`, `/a.css/b.php` or `/adminx.php` | | The import comments out the site ([rules](MIGRATION.md#php)) | `import/src/nginx/tests.rs`, `migrate/tests/import/php.rs` |
| WebSocket connection without the agreement of the backend | CVE-2019-17567 | Nothing is passed on | `websocket.rs` |
| Reaching a protected path through a spelling that only the backend understands (`%2f`, `%5c`, `;`, `%252f`) | CVE-2025-0108 | **Was possible for routes**, now status 400 on all routes that forward | `routing.rs`, `login.rs` |
| Reaching a protected path with upper case, a dot or space at the end of a name, a character that looks like a slash, or overlong UTF-8 | CVE-2000-0884 | **Was possible** if the backend reads it like this, now status 400 | `login.rs`, `routing.rs`, `config/src/routing.rs` |
| Naming another path in a header (`X-Original-URL`, `X-Rewrite-URL`) | CVE-2018-14773 | Headers are removed | `headers.rs`, `login.rs` |
| Forged name of a user for the backend (`Remote-User`, `Remote_User`, `Remote.User`), or removing the real one with `Connection` | | **Was possible without a login in the configuration, and with a dot.** Now always removed, then set from the answer of the login server | `login.rs`, `forwarding.rs`, `fastcgi.rs` |
| Headers after the body (trailers) that no check has seen | | Do not reach the backend | `forwarding.rs` |
| Getting the answer of an internal site out of the cache of a public one with the same host | | **Was possible**, now each site has its own | `cache.rs` |
| Overloading or stopping the login server so that requests pass | | Nobody passes, other routes go on | `login.rs` |
| Many parts of a file at once | CVE-2011-3192 | Answered with the whole file | `files/conditions.rs` |
| Making the proxy contact another server | CVE-2021-40438, CVE-2021-44224 | Goes to the configured backend or is refused | `forwarding.rs` |
| A second request hidden in the first | CVE-2021-33193, CVE-2022-22720, CVE-2023-25690 | Refused, the backend sees nothing | `smuggling.rs`, `http2_attacks.rs` |
| Forged client address, or removing it with `Connection` | CVE-2022-31813 | Always set by 3lisx | `headers.rs` |
| Split or malformed answers of a backend | CVE-2022-37436, CVE-2023-38709, CVE-2024-24795, CVE-2026-33523 | Status 502; an additional answer reaches nobody | `hostile_backend.rs` |
| Plain text in place of the TLS handshake of a backend | CVE-2026-1642 | Status 502 | `hostile_backend.rs` |
| Thousands of cancelled requests (HTTP/2) | CVE-2023-44487, CVE-2023-45802, CVE-2025-8671 | Connection ends | `http2_attacks.rs` |
| Endless header (HTTP/2) | CVE-2024-27316 | Connection ends | `http2_attacks.rs` |
| Header that grows when unpacked (HTTP/2) | | Connection ends | `http2_attacks.rs` |
| Client that never accepts data (HTTP/2) | CVE-2023-43622 | Connection ends after the idle limit | `http2_attacks.rs` |
| Occupying a small backend with a few open requests | | **Was possible**, now one client gets at most half of it, and others wait for a limited time | `overload.rs`, `backend/slots.rs`, `fastcgi.rs`, `websocket.rs` |
| Many requests at a time over many HTTP/2 connections | | **Was possible**, now limited for each client and in total | `overload.rs` |
| Sending or reading a few bytes now and then (Slowloris, R.U.D.Y., slow read), also next to other requests on an HTTP/2 connection | CVE-2007-6750 | **Was possible for bodies**, now the client needs 500 bytes per second on average | `overload.rs`, `pace.rs` |
| Starting TLS handshakes without end | | **Was possible**, now limited for each client before any cryptography | `overload.rs` |
| Using up memory and time with many client addresses, because each limit remembers them | | **Was possible**, now at most 100,000 for each limit, and 1,000,000 for all of them | `throttle.rs` |
| Keeping visitors waiting with TLS handshakes from many addresses | | **Was possible**, now handshakes use half of the processors at most | `processing.rs`, `bench/handshakes.sh` |
| Keeping all places for handshakes with silent connections | | Handshakes have no places, only the computing has | `overload.rs` |
| A backend that sends single bytes, so that each is compressed and flushed | | **Was possible**, now flushed at most every 100 ms | `compression.rs` |
| Taking all threads for the disk with large files | | **Was possible**, now limited like other work with the disk | `files/body.rs` |
| Using up memory with very long addresses for the cache | | **Was possible while answers arrive**, now counted, and longer than 8 KiB never kept | `cache/recording.rs` |
| Keeping the server and its backends busy as an operator, by emptying the cache or checking sites without pause | | **Was possible**, now 10 or 30 seconds for each account | `cli/tests/run/management_limits.rs`, `admin/src/cooldowns.rs` |
| Collecting sessions without end by logging in again and again | | **Was possible** for 12 hours each, now 20 for each user | `admin/src/sessions.rs` |
| Using up memory with large headers, many small answers or many answers at a time in the cache | | **Was possible**, now everything counts | `cache_memory.rs`, `cache/recording.rs` |
| Using up memory by asking for large files and never reading them | CVE-2019-9517 | **Was possible**: 5,000 requests needed 2.5 GiB, more than the service may use. Now small buffers for each answer | `unread.rs`, `bench/attack.py` |
| Overloading a backend at the moment when a popular page expires, or delaying others by going first and reading slowly | | **Was possible**, now one request goes to the backend, and others wait for 2 seconds at most | `cache.rs` |
| Getting the answer for another visitor from the cache, because the backend writes `Private` or `No-Store` | | **Was possible**, now in any spelling | `cache.rs`, `cache_control.rs` |
| Putting an answer into the cache with a body that is not part of the key ("fat GET") | | **Was possible**, now requests with a body never use the cache | `cache.rs` |
| Giving others a compressed answer that they cannot read, with strange bytes in `Accept-Encoding` | | **Was possible**, now the key contains the exact bytes | `cache.rs` |
| Using up processors by asking for large files again and again, also with `HEAD` or `If-None-Match` | | **Was possible**, now each file is compressed once, and half of the processors stay free | `files.rs` |
| Finding a secret through the size of compressed answers | CVE-2013-3587 (BREACH) | Off by default, and never for answers to one visitor | `compression.rs`, `login.rs` |
| Unusual orders of frames (HTTP/2) | CVE-2026-123007, CVE-2026-138782, CVE-2026-141404 | Other clients are not affected | `http2_attacks.rs` |
| TLS session of one site used for another | CVE-2025-23419, CVE-2025-23048 | Not accepted | `https.rs` |
| Exchanging the files of a certificate between its check and its use, or before a renewal | | **Was possible**, now each file is read once, and only automatic certificates change at a renewal | `https.rs`, `tls/tests/certificates.rs` |
| A certificate from the authority that is expired, for other hosts or with a weak key | | **Was possible except for other hosts**, now the old one stays | `certs/src/store.rs` |
| A certificate from another authority or a self-signed one in the storage, one that names further hosts | | **Was possible**, now refused | `certs/src/store.rs`, `cli/tests/run/acme.rs` |
| Exchanging the key of a certificate as a member of its group, a pipe or a huge file instead of a certificate | | **Was possible**, now refused | `config/src/files.rs`, `tls/tests/certificates.rs` |
| An expired certificate of the management | | **Was used**, now the management does not start | `admin/src/certificate.rs` |
| A secret in the log behind an encoded name such as `%74oken`, or with a name such as `state` or `_csrf` | | **Was possible**, now hidden | `log/redact.rs` |
| A link or a pipe in place of a log, or a log that others can read | | **Was possible**, now refused or closed | `log/writer.rs` |
| Many slow logs that use up the memory together | | **Was possible**, 16 MiB each, now 64 MiB for all | `log/writer.rs` |
| A pipe in place of a file while the importer reads it, many long names through links | | **Was possible**, now refused or ended at 64 MiB of names | `import/src/budget.rs`, `disk.rs` |
| Leaving the management before the answer, so that a security check is not in the audit log | | **Was possible**, now it is written | `cli/tests/run/management_limits.rs` |
| Filling the journal with refused requests to the management | | **Was possible**, now beyond 100 an hour only counted | `cli/tests/run/management_limits.rs` |
| A `PATH` of the caller that chooses which `systemctl` the assistant runs as root | | **Was possible**, now the paths of the system | `migrate/src/assistant.rs` |
| Reading or exchanging stored keys through a link or a directory of somebody else | | **Was possible for links and directories**, now refused | `certs/src/store.rs`, `acme.rs`, `config/src/files.rs` |
| An authority that always suggests to renew at once | | **Was possible**, up to 100 orders during a lifetime, now 3 | `schedule.rs`, `acme.rs` |
| Impersonating a client of TLS 1.2 with the triple handshake | CVE-2015-6112 | Clients without the extended master secret are refused | `tls/tests/openssl.rs` |
| Keeping a WebSocket connection after the site was removed or got a login | | **Was possible**, now the connection ends | `websocket.rs` |
| Finding a secret in the log after a mistake in the configuration | | **Was possible**, now messages contain no values | `config/src/parse.rs` |
| Endless attempts to renew a certificate | CVE-2025-55753 | Pauses grow to 6 hours and stay there | `schedule.rs` |
| Unlimited answers of a certificate authority | CVE-2026-29168 (OCSP) | **Was possible for ACME**, now limited to 1 MiB and 30 seconds | `authority/client.rs` |
| Invented lines or fields in the log | CVE-2024-47252 | Quotes and control characters are escaped in every format | `log/tests.rs` |
| Getting another address blocked through text in the log | | Lines for limits and handshakes contain nothing from the client | `log/tests.rs`, `logs.rs` |
| Filling the disk with long addresses and headers | | Texts are cut off in the log | `log/tests.rs` |
| Stopping the server through a log that nobody reads | | **Was possible**, now lines are lost and counted | `log/writer.rs` |
| Another port in `Host`, which backends use in links, for example in mails for a new password | | **Was possible**, now only the port of the listener or the usual one | `forwarding.rs` |
| Keeping connections open by announcing a body after a request that is refused or redirected | | Connection ends with the answer | `limits.rs` |
| A server whose answer to a check never ends | | At most 64 KiB and 5 seconds | `backends.rs` |
| Forged `X-Real-IP` | | Replaced by the address of the connection | `headers.rs`, `forwarding.rs` |
| Using an account with limited rights to publish private keys, reach internal systems or open the management, through a directory, a link, `..`, a listener, an upstream or an earlier version | | **Was possible for operators**, now status 403 for everybody but administrators | `cli/tests/run/roles.rs` |
| Finding out which files exist by checking configurations | | **Was possible for every account**, now only for administrators | `cli/tests/run/roles.rs` |
| Blocking the management with a check of thousands of routes or parts | | **Was possible for every account**, now limited in number, size and comparisons | `cli/tests/run/roles.rs`, `config/src/protection.rs`, `config/src/validate/tests.rs` |
| Guessing the password of one user from many addresses | | **Was possible without limit**, now up to 30 seconds for each attempt, with an alarm | `admin/src/login.rs`, `admin/src/attempts.rs` |
| Locking out an administrator with wrong passwords, from the same machine or for the known name | | **Was possible from the same machine**, now logins only take longer | `cli/tests/run/login.rs`, `admin/src/attempts.rs` |
| Occupying the management with silent connections, half a request or many passwords | CVE-2007-6750 | **Was possible from one address**, now 16 connections for each, 10 seconds for headers, 10 passwords | `cli/tests/run/management_limits.rs`, `admin/src/login.rs` |
| Activating a configuration without a trace, by filling the disk or breaking the audit log | | **Was possible**, now nothing is activated without an entry | `cli/tests/run/management_limits.rs` |
| Filling the disk with refused requests | | **Was possible for every account**, now 100 entries in an hour | `cli/tests/run/management_limits.rs`, `admin/src/audit.rs` |
| Controlling the server as a member of the group `elisx-control`, or naming somebody else as the author | | **Was possible**, now only root, the server and the management are listened to | `cli/src/control/socket.rs`, `packaging/test/service.sh` |
| Putting a false control socket in place of the real one | | **Was possible in a directory of others**, now neither side uses it | `cli/tests/run/control.rs` |
| Reading secrets of second factors or keys as another user of the machine | | **Was possible with a readable directory**, now the management does not start | `cli/tests/run/admin.rs`, `admin/src/database.rs` |
| Leading the security check to an internal service with a DNS entry (SSRF, DNS rebinding) | | **Was possible**, now names are not looked up | `scan/src/outside.rs` |
| Staying logged in after the second factor was removed, or changing the password with a stolen session | | **Was possible**, now other sessions end, and a code is needed | `cli/tests/run/second_factor.rs` |
| Using up the memory of the migration, which runs as root: `include /dev/zero`, a pipe, a huge file, files that include each other, variables or aliases that double each time (billion laughs) | CVE-2003-1564 | **Was possible**, now refused with the reason | `import/tests/limits.rs`, `fuzz_targets/import_files.rs` |
| A forged record of the migration, so that root starts or stops any service, also one of the attacker | | **Was possible from the user of the service**, if an administrator then agreed to switch back; now refused | `migrate/src/assistant/switch.rs`, `packaging/test/migrate.sh` |
| Links in the directories of the service and the management, so that the migration overwrites any file as root | | **Was possible**, now links are replaced and not followed | `migrate/src/assistant/switch.rs`, `packaging/test/migrate.sh` |
| Reaching a configuration on trial from outside, with fewer restrictions than the service | | **Was possible**, now only this machine, unless the administrator decides otherwise, and the same restrictions | `migrate/src/assistant/trial.rs`, `packaging/test/migrate.sh` |
| A surveyed page that leads the survey to internal ports of the same host, or keeps it busy for ever | | **Was possible**, now only the same scheme and port, 10,000 addresses, 15 minutes | `survey/tests/survey.rs` |
| An exchanged package behind the installer of one line | | **Was possible without a warning that stops**, now nothing is installed without the attestation | `packaging/test/get.sh` |
| Reading the configuration as another user of the machine | | **Was possible**, now only the server and the management | `packaging/test/service.sh`, `packaging/test/deb.sh` |

## Less likely by design, not tested

- **Memory errors**, the largest group in both lists. 3lisx and most of its libraries are
  written in Rust, and `unsafe` is forbidden in this repository. Libraries may use it, and
  the cryptography (`aws-lc`) is written in C and assembly. CI compares all libraries with
  published vulnerabilities.

## Not applicable

3lisx has no HTTP/3, client certificates, early data, regular expressions in routes,
scripts, WebDAV, mail proxy, MP4 processing, uWSGI, AJP, FTP, password logins or
`.htaccess`, and is not made for Windows. If one of these is added, its entries in the
lists belong in the tests.

## Known gaps

- All limits count by address ([Limits](ARCHITECTURE.md#limits)). An attack from many addresses
  can still use all connections, or all requests that an upstream gets at a time. Two addresses
  are enough for the second one if they ask for slow answers. The number of requests per second
  is only limited if a site or route has a limit.
- A client that is just fast enough (500 bytes per second) can keep an upload open until
  `max_body_mib` is reached.
- A download or a stream of events that is running goes on after its site was removed, until it ends
  or the address is closed. Only WebSocket connections end at once.
- 10,000 connections from 100 addresses, or 5,000 requests for files that nobody reads, keep other
  visitors out for about a minute, longer if the attacker goes on. The memory stays below the limit of the
  service ([measurements](PERFORMANCE.md#memory-under-attack)), with 17 % left in the worst attack, and 25 % if
  the cache and the log are full. A firewall or fail2ban has to block the addresses.
