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

## What the results say

- NGINX and HAProxy answer about twice as many requests as 3lisx, with a lower p99 latency.
  3lisx answers more than Apache, Caddy and Traefik.
- With a new TLS connection for each request, 3lisx is the fastest. Which key exchange each
  server chose was not recorded.
- 3lisx needs the least memory.
- The rounds differ by up to 30 %, because the processor of a notebook changes its speed
  with its temperature. Only large differences mean something.

## Limits

- One notebook in a virtual machine, not a server. The numbers compare the servers with each
  other, they do not say what a server can do elsewhere.
- Only HTTP/1.1 with small answers. HTTP/2, large files, many hosts, compression and slow
  clients are not measured.
- 3lisx writes its log, the others do not.
