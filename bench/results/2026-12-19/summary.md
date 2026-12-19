
Requests per second, median (lowest–highest round)

| Server | static-http | static-https | proxy-http | proxy-https | proxy-https-new |
| --- | ---: | ---: | ---: | ---: | ---: |
| 3lisx | 6,788 (6,377–7,240) | 6,121 (6,058–6,400) | 6,407 (6,325–6,481) | 5,970 (5,938–6,104) | 942 (936–1,143) |
| nginx | 18,044 (17,748–18,051) | 13,496 (13,421–13,665) | 11,971 (11,136–12,075) | 8,710 (8,505–8,754) | 841 (782–848) |
| apache | – | – | – | – | – |
| haproxy | – | – | – | – | – |
| caddy | – | – | – | – | – |
| traefik | – | – | – | – | – |

Latency p99 in milliseconds, median of the rounds

| Server | static-http | static-https | proxy-http | proxy-https | proxy-https-new |
| --- | ---: | ---: | ---: | ---: | ---: |
| 3lisx | 19.7 | 21.8 | 20 | 18.2 | 132.5 |
| nginx | 8.9 | 9.9 | 12.8 | 14.4 | 106.1 |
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
| 3lisx | 24 |
| nginx | 30 |
