
Requests per second, median (lowest–highest round)

| Server | static-http | static-https | proxy-http | proxy-https | proxy-https-new |
| --- | ---: | ---: | ---: | ---: | ---: |
| 3lisx | 8,531 (7,161–8,659) | 8,114 (6,960–8,139) | 7,100 (6,352–7,365) | 6,606 (6,097–6,997) | 1,381 (1,372–1,393) |
| nginx | 17,448 (15,925–19,990) | 13,792 (12,939–16,132) | 13,530 (12,828–13,644) | 10,352 (10,192–10,366) | 1,107 (997–1,109) |
| apache | 7,430 (7,345–7,908) | 6,027 (5,953–6,156) | 5,473 (4,646–5,914) | 4,418 (4,249–4,590) | 901 (663–911) |
| haproxy | – | – | 16,696 (12,479–17,986) | 10,488 (7,066–11,191) | 829 (493–837) |
| caddy | 4,524 (4,122–7,048) | 6,750 (6,293–6,912) | 4,045 (3,851–5,982) | 4,695 (4,248–5,129) | 1,026 (681–1,379) |
| traefik | – | – | 4,044 (3,724–4,112) | 3,622 (3,561–3,686) | 857 (705–893) |

Latency p99 in milliseconds, median of the rounds

| Server | static-http | static-https | proxy-http | proxy-https | proxy-https-new |
| --- | ---: | ---: | ---: | ---: | ---: |
| 3lisx | 18.6 | 17.9 | 18.6 | 21 | 90.1 |
| nginx | 12.1 | 13.1 | 12.4 | 13.3 | 120.9 |
| apache | 121.7 | 153.1 | 43.2 | 67.9 | 203.4 |
| haproxy | – | – | 11.8 | 12.4 | 146.6 |
| caddy | 42.4 | 30.8 | 43.9 | 42.4 | 158.2 |
| traefik | – | – | 43.5 | 49.5 | 205.2 |

Failed requests, median of the rounds

| Server | static-http | static-https | proxy-http | proxy-https | proxy-https-new |
| --- | ---: | ---: | ---: | ---: | ---: |
| 3lisx | 0 | 0 | 0 | 0 | 0 |
| nginx | 0 | 0 | 0 | 0 | 0 |
| apache | 23 | 25 | 3 | 4 | 0 |
| haproxy | – | – | 0 | 0 | 0 |
| caddy | 0 | 0 | 0 | 0 | 0 |
| traefik | – | – | 0 | 0 | 0 |

Memory after the measurements in MiB

| Server | Resident |
| --- | ---: |
| 3lisx | 21 |
| nginx | 29 |
| apache | 132 |
| haproxy | 96 |
| caddy | 63 |
| traefik | 144 |
