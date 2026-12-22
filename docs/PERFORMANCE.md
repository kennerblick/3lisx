# Performance

How fast 3lisx answers compared with NGINX, Apache, HAProxy, Caddy and Traefik, measured
with [`bench/run.sh`](../bench/run.sh). Everything needed to repeat it is in
[`bench/`](../bench), the raw data of each run is in [`bench/results/`](../bench/results).

## Method

Every server runs alone with the configurations in [`bench/servers/`](../bench/servers): the
same 1 KiB file, the same backend, the same certificate. They keep their defaults, except:

- No access log, where it can be switched off. 3lisx always writes its JSON log, here to
  `/dev/null`.
- NGINX gets two workers, because it does not count the cores that it may use, and a pool of
  connections to the backend, as usual for a proxy.

| Part | Cores |
| --- | --- |
| Server | CPU 0–1, one physical core |
| Backend, NGINX with a 1 KiB file | CPU 2–3, one physical core |
| [oha](https://github.com/hatoo/oha) with 64 connections | CPU 4–7, two physical cores |

| Scenario | Requests |
| --- | --- |
| static-http | `GET /static/1k.bin`, a file from the disk, HTTP/1.1 |
| static-https | The same over TLS 1.3 |
| proxy-http | `GET /proxy/1k`, forwarded to the backend |
| proxy-https | The same over TLS 1.3 |
| proxy-https-new | The same with a new TLS connection for each request |

Each scenario runs three times for 15 seconds. The tables show the median of the rounds. A
round only counts if every answer had status 200 and 1024 bytes. HAProxy and Traefik do not
deliver files.

To repeat it, from the root of the repository, with all servers and `oha` in the `PATH`:

```sh
bench/run.sh bench/results/<date>
node bench/summary.mjs bench/results/<date> > bench/results/<date>/summary.md
```

## Results of 2026-12-15

Intel Core i5-8250U, a notebook processor with 4 cores, in WSL 2 on Windows 11. Versions
are in [`system.txt`](../bench/results/2026-12-15/system.txt).

Requests per second, median (lowest–highest round):

| Server | static-http | static-https | proxy-http | proxy-https | proxy-https-new |
| --- | ---: | ---: | ---: | ---: | ---: |
| 3lisx | 8,531 (7,161–8,659) | 8,114 (6,960–8,139) | 7,100 (6,352–7,365) | 6,606 (6,097–6,997) | 1,381 (1,372–1,393) |
| NGINX | 17,448 (15,925–19,990) | 13,792 (12,939–16,132) | 13,530 (12,828–13,644) | 10,352 (10,192–10,366) | 1,107 (997–1,109) |
| Apache | 7,430 (7,345–7,908) | 6,027 (5,953–6,156) | 5,473 (4,646–5,914) | 4,418 (4,249–4,590) | 901 (663–911) |
| HAProxy | – | – | 16,696 (12,479–17,986) | 10,488 (7,066–11,191) | 829 (493–837) |
| Caddy | 4,524 (4,122–7,048) | 6,750 (6,293–6,912) | 4,045 (3,851–5,982) | 4,695 (4,248–5,129) | 1,026 (681–1,379) |
| Traefik | – | – | 4,044 (3,724–4,112) | 3,622 (3,561–3,686) | 857 (705–893) |

Latency p99 in milliseconds:

| Server | static-http | static-https | proxy-http | proxy-https | proxy-https-new |
| --- | ---: | ---: | ---: | ---: | ---: |
| 3lisx | 18.6 | 17.9 | 18.6 | 21 | 90.1 |
| NGINX | 12.1 | 13.1 | 12.4 | 13.3 | 120.9 |
| Apache | 121.7 | 153.1 | 43.2 | 67.9 | 203.4 |
| HAProxy | – | – | 11.8 | 12.4 | 146.6 |
| Caddy | 42.4 | 30.8 | 43.9 | 42.4 | 158.2 |
| Traefik | – | – | 43.5 | 49.5 | 205.2 |

Memory of all processes after the measurements: 3lisx 21 MiB, NGINX 29, Caddy 63, HAProxy
96, Apache 132, Traefik 144.

Apache lost a few requests per round, probably when it closed a connection after 100
requests, its default. All other servers answered every request.

## Results after tuning

The same measurement on the same day, for 3lisx and NGINX only, after the changes found
under [Where the time goes](#where-the-time-goes). Raw data in
[`2026-12-15-tuned`](../bench/results/2026-12-15-tuned/summary.md).

| Server | static-http | static-https | proxy-http | proxy-https | proxy-https-new |
| --- | ---: | ---: | ---: | ---: | ---: |
| 3lisx before | 8,531 | 8,114 | 7,100 | 6,606 | 1,381 |
| 3lisx after | 9,016 (8,918–9,491) | 8,204 (8,007–8,715) | 8,161 (7,702–8,328) | 7,533 (7,255–7,635) | 1,536 (1,471–1,577) |
| NGINX | 20,562 (17,573–20,610) | 15,444 (15,192–15,884) | 13,766 (13,496–13,804) | 10,034 (9,853–10,095) | 1,076 (1,073–1,078) |

The p99 latency of 3lisx went down from about 18–21 ms to 13.5–15.9 ms.

## What the results say

- NGINX and HAProxy answer about twice as many requests as 3lisx, with a lower p99 latency.
  After tuning, NGINX forwards 1.3–1.7 times as many requests as 3lisx and delivers about
  twice as many files. 3lisx answers more than Apache, Caddy and Traefik.
- With a new TLS connection for each request, 3lisx is the fastest. Which key exchange each
  server chose was not recorded.
- 3lisx needs the least memory.
- The rounds differ by up to 30 %, because the processor of a notebook changes its speed
  with its temperature. Only large differences mean something.

## Results of 2026-12-19

After the limits against overload, the log with more fields and the work on cache and compression
([ADR-0044](DECISIONS.md#adr-0044-memory-and-order-of-the-cache)). The same notebook.

### Compared with NGINX

Three rounds of 10 seconds. Raw data in [`2026-12-19`](../bench/results/2026-12-19/summary.md).

| Server | static-http | static-https | proxy-http | proxy-https | proxy-https-new |
| --- | ---: | ---: | ---: | ---: | ---: |
| 3lisx | 6,788 (6,377–7,240) | 6,121 (6,058–6,400) | 6,407 (6,325–6,481) | 5,970 (5,938–6,104) | 942 (936–1,143) |
| NGINX | 18,044 (17,748–18,051) | 13,496 (13,421–13,665) | 11,971 (11,136–12,075) | 8,710 (8,505–8,754) | 841 (782–848) |

NGINX is still clearly ahead: 2.7 times as many small files and 1.5 to 1.9 times as many forwarded
requests. 3lisx used 24 MiB of memory, NGINX 30.

### Compared with earlier builds

[`bench/compare.sh`](../bench/compare.sh) runs several builds of 3lisx in turns, every second round in
reverse: four rounds of 8 seconds. Two scenarios are new: `text-br` is a text of 100 KiB, compressed
with Brotli, and `cached` is an answer of 1 KiB from the cache. Raw data in
[`2026-12-19-builds`](../bench/results/2026-12-19-builds/summary.md).

Requests per second, median:

| Build | static-http | static-https | proxy-http | proxy-https | proxy-https-new | text-br | cached |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `before-log`: log written by each request | 7,922 | 7,158 | 6,628 | 6,460 | 1,267 | 121 | 15,199 |
| `after-log`: a thread for the log, more fields | 6,642 | 6,108 | 6,360 | 5,644 | 1,341 | 120 | 13,196 |
| `main`: also limits, FastCGI, checks of certificates | 6,275 | 5,892 | 5,937 | 5,434 | 1,071 | 119 | 11,897 |
| `without-gathering`: also the new cache and compression | 6,419 | 6,034 | 6,067 | 5,471 | 1,164 | 5,541 | 11,444 |
| `branch`: the log thread also gathers lines | 7,775 | 7,035 | 6,888 | 6,031 | 1,151 | 6,425 | 13,928 |

Processor time of the server per request in microseconds, median. It changes less with the
temperature:

| Build | static-http | static-https | proxy-http | proxy-https | proxy-https-new | text-br | cached |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `before-log` | 242 | 266 | 299 | 303 | 1,547 | 17,721 | 130 |
| `after-log` | 281 | 309 | 308 | 344 | 1,465 | 17,981 | 148 |
| `main` | 302 | 313 | 331 | 357 | 1,802 | 18,075 | 164 |
| `without-gathering` | 285 | 305 | 324 | 354 | 1,663 | 346 | 169 |
| `branch` | 250 | 274 | 288 | 325 | 1,681 | 303 | 141 |

- Each file used to be compressed for each request. Now it is compressed once, which makes about 50
  times as many answers. The memory after this scenario went down from more than 1 GiB to 25 MiB.
- The thread for the log made small files about 15 % slower, because each line woke it. It now waits
  5 milliseconds for further lines, and most of the loss is gone.
- The new rules of the cache make no measurable difference for a single answer.
- New TLS connections and answers from the cache are still slower than in `before-log`. The causes
  have not been examined.

## Results of 2026-12-20

After the buffers of answers became smaller, see [memory under attack](#memory-under-attack). The same
notebook. Raw data in [`2026-12-20`](../bench/results/2026-12-20/summary.md) and
[`2026-12-20-builds`](../bench/results/2026-12-20-builds/summary.md).

### Compared with NGINX

Three rounds of 10 seconds, requests per second:

| Server | static-http | static-https | proxy-http | proxy-https | proxy-https-new |
| --- | ---: | ---: | ---: | ---: | ---: |
| 3lisx | 10,829 (10,743–11,652) | 10,353 (8,616–10,430) | 9,371 (9,243–9,379) | 7,658 (7,362–8,649) | 1,437 (1,242–1,476) |
| NGINX | 24,418 (21,586–24,492) | 17,410 (16,761–17,749) | 15,184 (15,034–15,436) | 10,973 (10,668–11,676) | 1,119 (1,114–1,309) |

- NGINX delivers 2.3 times as many small files, 1.7 times as many over TLS, and forwards 1.4 to 1.6 times
  as many requests. With a new connection for each request, 3lisx is ahead by a quarter.
- The p99 latency is 11 to 15 ms with 3lisx and 5 to 11 ms with NGINX, about 77 ms for both with new
  connections. No request failed.
- 3lisx used 23 MiB of memory, NGINX 30.
- Both servers are faster than on 2026-12-19, so the notebook was. Only numbers of the same run can be
  compared.

### Compared with the build before

Four rounds of 8 seconds. Two scenarios are new: a file of 10 MiB over HTTP/1.1 and HTTP/2, both with
TLS and 64 requests at a time.

| Build | static-http | static-https | proxy-http | proxy-https | proxy-https-new | text-br | cached | large-https | large-http2 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| before | 11,079 | 10,629 | 9,035 | 8,184 | 1,460 | 8,379 | 19,482 | 59 | 52 |
| after | 10,550 | 9,288 | 8,079 | 7,617 | 1,425 | 8,631 | 19,594 | 56 | 48 |

Large files are 5 to 7 % slower and need about 6 to 9 % more processor time. That is the price for less
memory. The other differences are as large as those between two rounds. In an earlier run of the same
kind, small files over TLS were 10 % faster with the new build instead of 13 % slower, so nothing can be
said about them.

A first version read files in parts of 32 KiB instead of 64. It made large files 22 % slower, because
each part is read in another thread.

## Memory under attack

[`bench/attack.py`](../bench/attack.py) attacks 3lisx from 100 addresses, with the default limits
([how](TESTING.md#memory-under-attack)). The memory is what systemd counts for `MemoryMax`, the process,
its sockets and the kernel, at the highest moment. The service may use 2,048 MiB. Raw data in
[`2026-12-20-attacks`](../bench/results/2026-12-20-attacks/after.csv).

| Attack | Connections | Before, MiB | Now, MiB | An ordinary visitor meanwhile |
| --- | ---: | ---: | ---: | --- |
| Silent after one request, HTTP/1.1 | 10,000 | 360 | 361 | Status 200 |
| The same, HTTP/2 | 10,000 | 395 | 395 | **No answer within 20 seconds** |
| 60 KiB of headers that never end | 10,000 | 1,241 | 953 | Status 200 |
| 32 requests with 60 KiB of headers each, HTTP/2 | 300 | 74 | 74 | Status 200 |
| Files that nobody reads, HTTP/1.1 | 10,000 | **2,588** | 1,569 | **Status 503** |
| The same, HTTP/2 | 300 | **2,238** | 775 | **Status 503** |
| Answers of a backend that nobody reads, HTTP/1.1 | 10,000 | 677 | 424 | Status 200 |
| The same, HTTP/2 | 300 | 183 | 80 | Status 200 |
| Uploads of 1 MiB for a silent backend, HTTP/2 | 500 | 46 | 92 | Status 200 |
| HTTP/2 files that nobody reads and unfinished headers together | 10,000 | **2,964** | 1,703 | **Status 503** |

- Before, three of these attacks would have ended the service. 300 connections were enough for one of them.
- Each unread answer kept up to 400 KiB: `hyper` accepts that much for HTTP/2, files were read into two
  buffers, and Linux kept several MiB for a connection. Now there are limits for each of them.
- The limits protect the memory, not the availability. Who has enough addresses for 10,000 connections
  or 5,000 requests keeps visitors out, until silent clients are disconnected after about a minute.
- The largest value leaves 17 % of `MemoryMax`. The cache, compressed files and waiting log lines were
  empty in these attacks, see the next section for them. Machines with less than 3 GiB of memory should
  have lower [limits](ARCHITECTURE.md#limits) for `requests`.
- Single runs of one attack differ: `files, HTTP/2` of the build before needed 1,809 MiB in one run
  and 2,238 in another.

### With a full cache and log

On 2026-12-22, `mixed-full` first filled the cache (80 answers of 1 MB), the compressed files (14 text files
of 4 MiB) and the lines for a log that nobody reads, then attacked as in the last line of the table. Two
runs of each build, raw data in [`2026-12-22-limits`](../bench/results/2026-12-22-limits/attacks.csv):

| Attack | Before the attack, MiB | Highest, MiB | An ordinary visitor meanwhile |
| --- | ---: | ---: | --- |
| HTTP/2 files and unfinished headers, empty | 1 | 1,356–1,407 | **Status 503** |
| The same with a full cache and log | 138–143 | 1,495–1,540 | **Status 503** |

- The full cache, files and log need about 140 MiB, and the highest value grows by about as much. It leaves
  25 % of `MemoryMax`, so the default of `requests` needs no change for the service.
- The same attack without them reached 1,703 MiB on 2026-12-20 and 1,356 to 1,407 MiB now. Runs differ that
  much, so the numbers say how far the limit is, not which build needs less.
- Several `[[log]]` files each have their own 16 MiB for waiting lines. Only one log was measured.

## TLS handshakes from many clients

[`bench/handshakes.sh`](../bench/handshakes.sh) lets a visitor ask for a small file 100 times a second over an
open connection, while 1,000 clients start new TLS connections without end. The server has two processors,
as in the other measurements. Three rounds, raw data in
[`2026-12-22-limits`](../bench/results/2026-12-22-limits/handshakes.csv):

| Build | Visitor alone, median | Visitor during the flood, median | 99 % of the visitor's answers within | Answers to the visitor per second | Handshakes per second |
| --- | ---: | ---: | ---: | ---: | ---: |
| Before | 2.0–2.5 ms | 121–149 ms | 1.1–2.8 s | 3–5 of 100 | 337–421 |
| Now | 2.2–2.3 ms | 2.7–3.0 ms | 17–33 ms | 100 of 100 | 283–335 |

- Handshakes computed in the threads that serve everybody, so the visitor waited behind hundreds of them.
  Now half of the processors compute handshakes, the others stay for the rest
  ([ADR-0057](DECISIONS.md#adr-0057-limits-for-processors-and-operators)).
- The price is about a fifth fewer handshakes per second on this machine with two processors.

## Where the time goes

Measured with `perf` and `strace`, each server with one worker on one core, forwarding
`/proxy/1k`:

| | Requests per second | CPU time per request | Kernel | User space |
| --- | ---: | ---: | ---: | ---: |
| 3lisx | 4,057 | 246 µs | 89 µs | 157 µs |
| NGINX | 7,364 | 136 µs | 88 µs | 48 µs |

- Both make the same system calls per forwarded request: two `writev` and two
  `recvfrom`. 3lisx also writes its log line.
- The difference is in user space. About a fifth of it is the code of 3lisx: log, metrics,
  headers, routing. The rest is `hyper`, the HTTP library, and `tokio`: reading and
  parsing heads, two tasks per forwarded request, many small allocations.
- Writing the log cost 5–8 % at that time.

Changed because of this, without an effect on security:

- The release build uses link-time optimisation (`lto = "fat"`, `codegen-units = 1`):
  10–13 % more requests per core. A release build takes about seven minutes instead of one.
- Small files are read with one system call instead of six.
- A text for the log was built for every forwarded request, now only when a backend fails
  or works again.

Not changed: the root directory of static files is opened for each request, so that a
deployment can replace it, and files are read in a separate thread, so that a slow disk does
not stop other requests. Replacing `hyper` or the allocator would be a larger decision.

## Limits

- One notebook in a virtual machine, not a server. The numbers compare the servers with each
  other, they do not say what a server can do elsewhere.
- Mostly HTTP/1.1 with small answers. HTTP/2 with small answers, many hosts and answers of backends that
  are compressed are not measured. Large files are only compared with an earlier build, not with NGINX.
- 3lisx writes its log, the others do not.
