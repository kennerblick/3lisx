
Requests per second, median (lowest–highest round)

| Server | static-http | static-https | proxy-http | proxy-https | proxy-https-new |
| --- | ---: | ---: | ---: | ---: | ---: |
| 3lisx | 10,829 (10,743–11,652) | 10,353 (8,616–10,430) | 9,371 (9,243–9,379) | 7,658 (7,362–8,649) | 1,437 (1,242–1,476) |
| nginx | 24,418 (21,586–24,492) | 17,410 (16,761–17,749) | 15,184 (15,034–15,436) | 10,973 (10,668–11,676) | 1,119 (1,114–1,309) |
| apache | – | – | – | – | – |
| haproxy | – | – | – | – | – |
| caddy | – | – | – | – | – |
| traefik | – | – | – | – | – |

Latency p99 in milliseconds, median of the rounds

| Server | static-http | static-https | proxy-http | proxy-https | proxy-https-new |
| --- | ---: | ---: | ---: | ---: | ---: |
| 3lisx | 11.5 | 11.9 | 11 | 14.6 | 77.4 |
| nginx | 5.1 | 7.7 | 7.8 | 10.7 | 77.7 |
| apache | – | – | – | – | – |
| haproxy | – | – | – | – | – |
| caddy | – | – | – | – | – |
| traefik | – | – | – | – | – |

Failed requests, median of the rounds

| Server | static-http | static-https | proxy-http | proxy-https | proxy-https-new |
| --- | ---: | ---: | ---: | ---: | ---: |
| 3lisx | 0 | 0 | 0 | 0 | 0 |
| nginx | 0 | 0 | 0 | 0 | 0 |
| apache | – | – | – | – | – |
| haproxy | – | – | – | – | – |
| caddy | – | – | – | – | – |
| traefik | – | – | – | – | – |

Memory after the measurements in MiB

| Server | Resident |
| --- | ---: |
| 3lisx | 23 |
| nginx | 30 |
