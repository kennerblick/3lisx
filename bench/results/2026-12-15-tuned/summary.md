
Requests per second, median (lowest–highest round)

| Server | static-http | static-https | proxy-http | proxy-https | proxy-https-new |
| --- | ---: | ---: | ---: | ---: | ---: |
| 3lisx | 9,016 (8,918–9,491) | 8,204 (8,007–8,715) | 8,161 (7,702–8,328) | 7,533 (7,255–7,635) | 1,536 (1,471–1,577) |
| nginx | 20,562 (17,573–20,610) | 15,444 (15,192–15,884) | 13,766 (13,496–13,804) | 10,034 (9,853–10,095) | 1,076 (1,073–1,078) |
| apache | – | – | – | – | – |
| haproxy | – | – | – | – | – |
| caddy | – | – | – | – | – |
| traefik | – | – | – | – | – |

Latency p99 in milliseconds, median of the rounds

| Server | static-http | static-https | proxy-http | proxy-https | proxy-https-new |
| --- | ---: | ---: | ---: | ---: | ---: |
| 3lisx | 14 | 15.6 | 13.5 | 15.9 | 75.8 |
| nginx | 5.7 | 7.6 | 8.3 | 12.3 | 97.6 |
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
| 3lisx | 20 |
| nginx | 30 |
