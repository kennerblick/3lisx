# Migration

## Before the move: look at the running site

```console
3lisx-migrate survey https://example.com/
```

Reads the site like a visitor: at most 200 pages, one request per second and 15 minutes, without
forms or logins, and nothing that `robots.txt` excludes. It stays at the scheme and port of the
address; only if the first page leads from HTTP to HTTPS, it goes on there. The report lists:

| Section | Meaning |
| --- | --- |
| Obstacles | Does not work with 3lisx as it is: a login by the web server, client certificates |
| Notes | Works, but differs or needs a look: PHP, redirects to other paths, HTTP/3, cookies, server errors |
| Supported | Works with 3lisx, some with a setting: WebSocket, server-sent events, compression, answers marked for caching |

Each finding says how certain it is (`certain`, `likely`, `hint`) and where it was seen.
`--json` prints the same as JSON. The exit status is 1 if there is an obstacle, 2 if the site
cannot be read at all. Sites that offer no TLS 1.3 cannot be read, because the survey speaks
only what 3lisx speaks.

A survey cannot see rules inside the configuration, such as address rules, regular
expressions or `.htaccess`, nor internal backends. The import of the configuration, below,
is the reliable part. Only survey sites that you run.

The survey looks up the name of the site for each request. If its DNS entry changes meanwhile, it
can ask another machine, also one in your own network, and report what that one answers
(DNS rebinding). It sends nothing but ordinary requests for pages and reads no secrets, but run it
where internal services do not trust every request from that machine.

## With the assistant

```console
sudo 3lisx-migrate
```

Finds NGINX, Apache, Caddy, HAProxy and Traefik as systemd knows them, with their state and
configuration, and the programs that listen on ports 80 and 443. If there are several, it
asks which one to take over. Then it imports its configuration as described below, shows
every note and asks before it writes the result:

- to `/etc/3lisx/config.toml` if there is none yet,
- otherwise to `/etc/3lisx/config.migrated.toml`, and the existing file stays as it is.

It checks the result before it writes it. One that 3lisx would refuse is only written to
`config.migrated.toml`, for you to correct. Up to here the old server keeps running. Traefik and servers in
containers are only reported: name their files with `3lisx-migrate import`.

If the old server runs, it then offers a trial next to it. 3lisx starts as a temporary unit
`3lisx-trial`, with the user and the restrictions of the service, its own state and every
listener on its port plus 10000: 80 becomes 10080, 443 becomes 10443. Only this machine reaches
it, unless you answer the question about other machines with yes. Then everybody who reaches the
listeners of the configuration also reaches the trial, as far as the firewall lets them. It
compares every host with the old server and shows the differences. Try the site in a browser, for example
`https://example.com:10443/`, then press Enter: the trial stops and leaves nothing behind.
Links and redirects to the usual ports lead back to the old server. Configurations with
automatic certificates get no trial, because the CA only asks on port 80.

If it wrote `/etc/3lisx/config.toml` and the old server runs, it offers the switch:

1. It asks every host on this machine and notes the status of each answer.
2. It records whether the old server and 3lisx are enabled and running, in
   `/var/lib/3lisx-migrate/record`. Only root can read and change it. A record that others could
   have changed, or that names other services, is refused
   ([ADR-0054](DECISIONS.md#adr-0054-what-the-migration-assistant-trusts)).
3. It stops and disables the old server, then enables and starts 3lisx.
4. It asks every host again, for up to ten seconds. If a host that answered before answers
   with another status or not at all, it switches back at once.

Hosts that did not answer the old server, for example because their certificate is not
trusted here, cannot be compared; check them yourself. Run `sudo 3lisx-migrate` again to
switch back: both services return to the recorded state. The files of the old server are
never changed, and `/etc/3lisx/config.toml` stays for the next attempt.

With a configuration of 3lisx already in place, combine the two by hand and see
[Afterwards](#afterwards).

## From NGINX

```console
3lisx-migrate import nginx /etc/nginx/nginx.conf > config.toml
```

The command reads the file with everything that it includes, prints a configuration for
3lisx and changes nothing. NGINX does not have to be installed or stopped. It needs read
access to the configuration, but not to private keys.

It reads regular files of up to 16 MiB, 64 MiB in total, and follows links as NGINX does. Pipes and
devices are refused, and so are files that include each other without end and more than a million
words. The same counts for all other servers below.

The notes appear separately, each with file and line:

| Note | Meaning |
| --- | --- |
| `left out` | Missing in the result |
| `differs` | Translated, or left out without consequences for access, but visitors or backends may notice |
| `not needed` | 3lisx does this anyway or has no use for it |

### Sites that are commented out

3lisx has no passwords, address rules, conditions or regular expressions except for
[endings](#php), and for a login it needs a [server such as Authelia](ARCHITECTURE.md#login).
A location that needs something else is left out. If another route would then answer its
requests, for example `/` for a protected `/admin`, the whole site is commented out, and the
reason is written above it.
The same happens with settings that the import does not know, and with a wildcard such as
`*.example.com` if `admin.example.com` is missing in the result.

Remove the `#` only after you have found another solution, for example a login in the
application itself.

### What is translated

| NGINX | 3lisx |
| --- | --- |
| `listen`, `server_name` | Listeners and hosts. Sites without a host name are left out |
| `ssl_certificate`, `ssl_certificate_key` | Certificate from files |
| `location` with a path, also with `=` and `^~` | Route |
| `location ~ \.php$` and similar | Route for an [ending](#php) |
| `fastcgi_pass`, `fastcgi_param` | [PHP](#php) |
| `index` | `index`, without the programs that no route runs |
| `proxy_pass`, `upstream` | Upstream. The path must stay the same |
| `root`, `alias`, `try_files $uri $uri/ =404` | Directory with files. With `alias`, it must end with the path of the location |
| `return` and `rewrite` that redirect | Redirect with status 307 |
| `client_max_body_size` | `max_body_mib`, also the 1 MiB that NGINX uses without an entry |
| `limit_req` | `limit`, for a whole site; add it by hand for a single route |
| `add_header`, `proxy_hide_header` | `headers`, for a whole site |
| `auth_request`, `auth_request_set`, `error_page 401` | [Login](ARCHITECTURE.md#login), see below |
| `access_log`, `error_log` | [Logs](ARCHITECTURE.md#logs) in `/var/log/3lisx`, see below |

### PHP

`location ~ \.php$` becomes a route with `ending = ".php"`. This also works for other endings,
several such as `\.(php|phtml)$`, `\.php(/|$)`, `~*`, and for a directory, `^/app/.*\.php$`.

- In NGINX, a regular expression wins against a path without `^~`. In 3lisx the longest path
  always wins. The import therefore repeats the route for each of these paths.
- With the same ending, the first location counts, and those inside another one before those
  around it.
- 3lisx finds more than most expressions: `/a.PHP` and `/a.php/b`, and of several endings the
  first. If such a request needs a login in NGINX that it would not need any more, the site is
  commented out.
- NGINX shows the source code of files that no location runs, such as `a.php.bak`. 3lisx never
  does.

`fastcgi_pass` is translated for a single script and for an ending if scripts see the same as
before. The files `fastcgi_params`, `fastcgi.conf` and `snippets/fastcgi-php.conf` of Debian and
Ubuntu are possible. Reasons for commenting out the site are

- other values of `fastcgi_param`, such as `PHP_ADMIN_VALUE` or a `SCRIPT_FILENAME` outside of
  `root`,
- `\.php(/|$)` with `fastcgi_pass`, because 3lisx does not run `/a.php/b`,
- a script that answers for missing files: `try_files $uri $uri/ /index.php`.

3lisx needs the right to use the socket, see [PHP](ARCHITECTURE.md#php).

### Logins

`auth_request` becomes a `[[login]]` if 3lisx asks the same question: its location may only
contain `proxy_pass` with a fixed address, settings without influence on the answer, and the
usual headers such as `X-Original-URL $scheme://$http_host$request_uri`. Backends must get the
names of users under the same name as from the login server. Everything else leaves the
location out.

NGINX compares paths as text: `location /admin` also protects `/admin.php`. 3lisx compares whole
parts of a path. If the route around it has another login or none, the site stays commented out.
`location /admin/` does not have this problem, but check who answers `/admin` itself.

The configuration from the documentation of Authelia contains

```nginx
auth_request_set $redirection_url $upstream_http_location;
error_page 401 =302 $redirection_url;
```

Only Authelia knows this address, but 3lisx needs it in the configuration. The site is
translated completely and stays commented out. Add
`redirect = "https://auth.example.com/?rd={url}"` with your address to the `[[login]]` and
remove the `#`. With a fixed address in `error_page`, nothing is missing.

### Logging

fail2ban, statistics and other programs read the logs of NGINX. They do not fail after the move,
they just see nothing any more, so check each of them.

| NGINX | 3lisx |
| --- | --- |
| `access_log /var/log/nginx/access.log` with the format `combined` or none | `format = "combined"` and `/var/log/3lisx/access.log` |
| A `log_format` that begins like `combined` | The same, but the lines end after the user agent |
| Another `log_format`, `syslog:`, `gzip` or a variable in the name | Not possible, so the site is commented out |
| `access_log off` | These sites are in no log if others have one |
| `access_log` in a location | Only `off`, and then the requests are logged anyway |
| `error_log` | `format = "errors"`, only for limits and TLS handshakes |

3lisx cannot write to `/var/log/nginx`. Give the programs the new names and the right to read
them: files belong to the group `adm`. The lines look like this, always in one line:

```text
192.0.2.1 - - [18/Dec/2026:09:05:00 +0100] "GET /?id=1'%20union%20select&token=*** HTTP/2.0" 404 10 "-" "Mozilla/5.0"
2026/12/18 09:05:00 [error] limiting requests, excess: 1.000 by zone "example.com", client: 192.0.2.1
2026/12/18 09:05:00 [info] SSL_do_handshake() failed (SSL: error:SSL routines::peer is incompatible: ...) while SSL handshaking, client: 192.0.2.1
```

- `excess` is always 1.000: the request was one more than the limit allows.
- The zone is the first host of the site.
- The user name, the second `-`, is always empty.
- Quotes, control characters and everything outside of ASCII become `\x22` and similar, as in
  NGINX. [Values of secrets](ARCHITECTURE.md#logs) become `***`.
- The query is there unless a site has `log_query = false`.

Filters for fail2ban, each a file in `/etc/fail2ban/filter.d/`. Filters that were made for
`combined` and `limit_req` work without a change:

```ini
# 3lisx-probes.conf, for access.log
[Definition]
failregex = ^<HOST> \S+ \S+ \[[^\]]*\] "\S+ \S*(?:/\.env|/\.git|/wp-login|/phpmyadmin|union\S*select|/etc/passwd)

# 3lisx-limit.conf, for error.log
[Definition]
failregex = limiting requests, excess: \S+ by zone "\S*", client: <HOST>$

# 3lisx-tls.conf, for error.log
[Definition]
failregex = SSL_do_handshake\(\) failed .*, client: <HOST>$
```

```ini
# /etc/fail2ban/jail.d/3lisx.local
[3lisx-probes]
enabled = true
port = http,https
logpath = /var/log/3lisx/access.log
maxretry = 3

[3lisx-limit]
enabled = true
port = http,https
logpath = /var/log/3lisx/error.log
maxretry = 5
findtime = 60

[3lisx-tls]
enabled = true
port = http,https
logpath = /var/log/3lisx/error.log
maxretry = 20
```

Keep the number for TLS high: old devices without TLS 1.3 fail as well, and several people can
share an address. Test a filter with
`fail2ban-regex /var/log/3lisx/access.log /etc/fail2ban/filter.d/3lisx-probes.conf`.

### Differences without a note

- Paths with `%2f`, `\`, `;` or double encoding are not forwarded, they get status 400.
- A host that no site has gets status 421. NGINX uses the first site instead.
- `/app/` also stands for `/app`.
- Backends also get headers whose names contain underscores. NGINX removes them.
- The header `Server` of a backend reaches the visitors, unless `headers` removes it.
- Backends receive the requested host with its port if the port is unusual.
- Hidden files are never delivered, and links that leave the directory do not work.

### Afterwards

1. Read the notes and the reasons above sites that are commented out.
2. Check the result on the server, as the user that runs 3lisx. This also judges the
   certificates: `3lisx check config.toml`. RSA keys need at least 3072 bits, see
   [profiles](SECURITY.md#profiles).
3. Try it on other ports while NGINX keeps running, by changing the addresses of the
   listeners.
4. Stop NGINX and start 3lisx. Keep the old configuration until everything works.

Certificates of Certbot stay in use, but Certbot needs a way to renew them without NGINX.
Usually it is easier to let 3lisx obtain them, see
[automatic certificates](ARCHITECTURE.md#automatic-certificates).

### Example: 3lis.de

[`examples/3lis.de.toml`](../examples/3lis.de.toml) is the finished configuration of a whole site:
two logs for fail2ban and a monitor, HTTPS with HSTS, a login for a part of the site, two PHP
scripts, a honeypot for all other ones, an API and a limit. A test asks a real NGINX and 3lisx with
this file for the same 20 addresses, with and without a login, and compares the answers, two
headers and the logs.

The import does not write this file by itself. It comments the HTTPS site out, with these reasons:

| Reason | Decision in the example |
| --- | --- |
| The address of the login page is missing | `redirect` in the `[[login]]` |
| NGINX also protects `/api/visitsx` | The API has no such path, so it may go to `/api/` without a login |
| `location ~ /\.ht`: a backend would get these requests | 3lisx never delivers hidden files, and the backends have none |

Three things are different on purpose: `Cache-Control: no-cache` is sent with everything and not only
with scripts and styles, the limit answers at once with status 429, and `tls_profile = "hybrid-p384"`
[locks out](SECURITY.md#profiles) clients with neither hybrid key exchange nor P-384.

The tests use the two public files of the site and a frame that was written from its
description, because the main file `/etc/nginx/sites-available/default` is not public.
**The import has to be repeated on the server with the real file**, see step 1 below.

### Before the move of 3lis.de

For every site with a login, bans or statistics, not only this one. Nothing here changes NGINX before
step 5.

**1. Import on the server.** This only reads:

```console
sudo 3lisx-migrate import nginx /etc/nginx/nginx.conf > 3lisx.toml 2> notes.txt
```

- [ ] Every site is either active or commented out with a reason. Compare the active and the commented
  ones with `nginx -T | grep server_name`.
- [ ] Every line `left out` and `differs` in `notes.txt` has a decision.
- [ ] The differences to the example above can be explained.

**2. Rights.** The service runs as `elisx`, not as root, so it cannot read what only root may:

- [ ] Certificates are copied to `/etc/3lisx/certs/`, keys with the group `elisx` and mode 640.
  Certbot keeps its keys for root only. A program in `/etc/letsencrypt/renewal-hooks/deploy/` has
  to copy them and run `3lisx reload` after each renewal.
- [ ] php-fpm lets `elisx` use its socket ([PHP](ARCHITECTURE.md#php)).
- [ ] `elisx` can read the files of the site.
- [ ] The programs that read logs are members of `adm`, or have another right to read `/var/log/3lisx`.
- [ ] `sudo -u elisx 3lisx check /etc/3lisx/config.toml` reports no error.

**3. Trial next to NGINX.** 3lisx runs as the usual service, but on ports 10080 and 10443, and NGINX
keeps 80 and 443. The [assistant](#with-the-assistant) does the same for a few minutes. For days,
change the addresses of the listeners by hand. Begin with a test host name that shows nothing that
needs a login. Open the port in the firewall only for the addresses that take part.

Compare for at least a week:

| What | How | Expected |
| --- | --- | --- |
| Answers | The same list of addresses to both servers, with and without a login | Same status and content, except for the known differences |
| Login | `/besucher/` and `/api/visits` without a login, also as `/besucher`, `//besucher/` and `/%62esucher/` | Never any content |
| Logs | `fail2ban-regex` with every filter on the logs of both servers, after the same requests | Same number of hits |
| Events | A request such as `/.env` and `/wp-login.php` to both | The monitor shows both with the right address |
| Bans | An address of your own breaks a rule on 3lisx | fail2ban bans it. Its port list contains 10443 during the trial |
| Visitors | The statistics read `3lis.access.log` of 3lisx in a second instance with its own database | The own test visits are counted, requests of programs are not |
| Memory and errors | `systemctl status 3lisx`, `error` in the JSON log, `elisx_limited_total` | Memory stays level, no limit hits ordinary visitors |

**4. Site by site, the main site last.** Two servers cannot share port 443 of one address:

- With a second address (also IPv6), 3lisx listens there on 443, and the DNS entry of one host after the
  other moves.
- With only one address, NGINX can pass single hosts on:
  `proxy_pass https://127.0.0.1:10443` with `proxy_set_header Host $host`,
  `proxy_ssl_server_name on` and `proxy_ssl_name $host`. 3lisx then sees only the address of NGINX.
  Bans and statistics stay with the logs of NGINX, and the [limits](ARCHITECTURE.md#limits) for each client
  have to be higher.

- [ ] Order: a test host, hosts with files only, hosts with a backend, hosts with a login, 3lis.de.
- [ ] At least a few days between two steps.

**5. The main site.**

- [ ] The [external review](SECURITY_REVIEW.md) is finished, and its findings are resolved.
- [ ] The programs that read logs, and the jails of fail2ban, know `/var/log/3lisx`.
- [ ] Renewals work without NGINX: with a route for `/.well-known/acme-challenge` on port 80 and the
  webroot method of Certbot, or with `acme = true`.
- [ ] A backup of `/etc/3lisx` and `/etc/nginx` exists, and somebody has time to watch.
- [ ] `sudo 3lisx-migrate` switches, compares all hosts and returns to NGINX by itself if one answers
  differently.

**6. Way back.** `sudo 3lisx-migrate` restores the recorded state. Without it:

```console
sudo systemctl disable --now 3lisx
sudo systemctl enable --now nginx
```

- [ ] This was tried once before the move.
- [ ] NGINX, its configuration and the renewal of its certificates stay for at least a month. Its
  certificate must not expire: browsers remember HSTS and accept nothing else.
- [ ] fail2ban and the monitor are set back to `/var/log/nginx`. Reading both directories all the
  time makes this step unnecessary.

Go back at once if pages with a login are visible without one, if ordinary visitors get status 429,
503 or 421, or if the monitor shows no events for an hour. Look for the cause afterwards.

## From Traefik

Releases contain the importers of Traefik, Caddy and HAProxy. A tool built without one of them refuses
its command ([ADR-0059](DECISIONS.md#adr-0059-importers-as-features)).

```console
3lisx-migrate import traefik traefik.yml dynamic.yml compose.yml > config.toml
```

Give the command all files that belong together, in any order: the static and the dynamic
configuration in YAML or TOML, and Compose files with labels. It must find the entry points
in one of them, also as arguments of the container that runs Traefik. Neither Traefik nor
Docker has to be installed, and running containers are not asked.

The notes and the reasons for [sites that are commented out](#sites-that-are-commented-out)
are the same as for NGINX. Passwords in labels and files are never repeated.

Compose replaces variables such as `${DOMAIN}` and can spread a service over several files.
In both cases, import its own output. It can contain passwords, so delete the file afterwards:

```console
docker compose config > all.yml
3lisx-migrate import traefik all.yml > config.toml
```

### What is translated

| Traefik | 3lisx |
| --- | --- |
| `entryPoints` | Listeners, for either HTTP or HTTPS. A redirect to another entry point becomes a site |
| Rules with `Host`, `Path`, `PathPrefix`, `&&`, `\|\|` and parentheses | Hosts and routes, also according to `priority` |
| `loadBalancer` with addresses or the port of a container, `healthCheck` | Upstream |
| `redirectScheme`, and `redirectRegex` if the path stays the same | Redirect with status 307 |
| `headers` | `headers`, for a whole site |
| `rateLimit`, `buffering.maxRequestBodyBytes` | `limit` and `max_body_mib`, for a whole site; add `limit` by hand for a single route |
| `certResolver` with ACME | Automatic certificate |
| `tls.certificates` with one certificate | Certificate from files |

Left out are, among others, passwords, address rules, `forwardAuth`, certificates of visitors,
changed paths such as `stripPrefix`, plugins, weighted services, TCP and UDP.

### Automatic certificates

The result contains the certificate authority with `terms_of_service_agreed = false`, so it is
not valid yet. Read the terms of the authority and write `true` if you agree. 3lisx obtains new
certificates over port 80, even if Traefik used DNS.

### Differences without a note

- Containers without a router are not mentioned, even if Traefik would make one up for them.
- `/app/` also stands for `/app`.
- The addresses are those inside the container of Traefik. If Docker forwards other ports to
  them, the listeners need these ports when 3lisx runs without a container.

Try the result on other ports while Traefik keeps running, as described in
[Afterwards](#afterwards). Names of containers only work as backends if 3lisx runs in the same
Docker network. Otherwise replace them by addresses.

## From Caddy

```console
3lisx-migrate import caddy /etc/caddy/Caddyfile > config.toml
```

The command reads the Caddyfile with everything that it imports. Caddy does not have to be
installed. A configuration in JSON cannot be imported.

If the Caddyfile contains variables such as `{$DOMAIN}`, start the command with the same
variables as Caddy. One that is missing and has no default ends the import. Their values
become part of the result.

The notes and the reasons for [sites that are commented out](#sites-that-are-commented-out)
are the same as for NGINX. Unknown directives, for example those of plugins, count as a
protection that 3lisx does not have.

### What is translated

| Caddy | 3lisx |
| --- | --- |
| Addresses, `bind`, `http_port`, `https_port`, `default_bind` | Listeners and hosts. Sites without a host name are left out, except for hosts in their matchers |
| HTTPS that Caddy turns on by itself | Automatic certificate and a redirect from HTTP |
| `tls` with two files | Certificate from files |
| `handle`, `handle_path`, `route`, `invoke`, matchers with `host` and `path` | Routes, in the order in which Caddy uses the directives |
| `reverse_proxy` with fixed addresses, `health_uri` | Upstream. The path must stay the same |
| `root` and `file_server` | Directory with files. With `handle_path`, it must end with the path that is removed |
| `redir` | Redirect with status 307 |
| `header`, `header_down`, `request_body` | `headers` and `max_body_mib`, for a whole site |

Left out are, among others, passwords, `respond`, changed paths, PHP, and certificates that
Caddy issues itself, for example for `localhost`.

`forward_auth` with `uri` and `copy_headers` becomes a [login](ARCHITECTURE.md#login), but the
site stays commented out: Caddy passes on the redirect of the login server, 3lisx needs the
address of the page in `redirect`.

`try_files {path} /index.html` is translated without its last part, which single-page
applications need: addresses that are no files lead to status 404. A note says so.

### Automatic certificates

They need your agreement in the result, as described for
[Traefik](#automatic-certificates). Certificates for wildcards need DNS, so 3lisx can only use
them from files.

### Differences without a note

- Caddy ignores upper and lower case in the paths of matchers, 3lisx does not.
- `/app/` also stands for `/app`.
- Hidden files are never delivered, and links that leave the directory do not work.
- A host that no site has gets status 421. Caddy answers with an empty page.

Try the result on other ports while Caddy keeps running, as described in
[Afterwards](#afterwards).

## From Apache

```console
3lisx-migrate import apache /etc/httpd/conf/httpd.conf > config.toml
```

On Debian and Ubuntu, the configuration needs the variables from `envvars`:

```console
sudo sh -c '. /etc/apache2/envvars && 3lisx-migrate import apache /etc/apache2/apache2.conf' > config.toml
```

The command reads the file with everything that it includes. Apache does not have to be
installed, but run the import where the websites are: it also looks at the names of the files
in their directories, not at their content.

The notes and the reasons for [sites that are commented out](#sites-that-are-commented-out)
are the same as for NGINX. If the same setting appears many times in a row, only the first one
has a note. A site is also commented out if its directory contains

- a `.htaccess` that Apache would read. Move its settings to the main configuration and import
  again, or translate them by hand.
- programs such as `index.php`. 3lisx can run [PHP](ARCHITECTURE.md#php), but this import does
  not translate it.
- files or directories that Apache protects.
- something that the import may not read.

### What is translated

| Apache | 3lisx |
| --- | --- |
| `Listen`, `<VirtualHost>`, `ServerName`, `ServerAlias` | Listeners and hosts. Sites without a host name are left out |
| `SSLEngine`, `SSLCertificateFile`, `SSLCertificateKeyFile` | Certificate from files |
| `MDomain` | Automatic certificate, see [Traefik](#automatic-certificates) |
| `DocumentRoot`, `Alias` | Directory with files. With `Alias`, it must end with the path |
| `ProxyPass`, also in `<Location>`, `<Proxy balancer://...>` | Upstream. The path must stay the same |
| `Redirect`, `RedirectMatch` and `RewriteRule` that redirect | Redirect with status 307 |
| `RewriteCond` about the host, the port and HTTPS | Decided for each host during the import |
| `Header set`, `Header unset`, `LimitRequestBody` | `headers` and `max_body_mib`, for a whole site |
| `<IfModule>`, `<IfDefine>`, `<IfVersion>`, `Define` | Decided during the import |

Left out are, among others, passwords and address rules, `<If>`, PHP, CGI, FastCGI and AJP, other
rules of `mod_rewrite`, ModSecurity, and macros.

### Differences without a note

- A host that no site has gets status 421. Apache uses the first site instead.
- Hidden files are never delivered, and links that leave the directory do not work.

Try the result on other ports while Apache keeps running, as described in
[Afterwards](#afterwards).

## From HAProxy

```console
3lisx-migrate import haproxy /etc/haproxy/haproxy.cfg > config.toml
```

If HAProxy gets several files with `-f`, name all of them in the same order. HAProxy does not
have to be installed. The command also reads lists and maps that conditions use, and looks at
the names of certificate files, not at their content.

The notes and the reasons for [sites that are commented out](#sites-that-are-commented-out)
are the same as for NGINX. Sections with `mode tcp` are only reported: 3lisx does not forward
TCP, so they still need HAProxy.

### Conditions

The import follows the requests for each host through all rules in the order of HAProxy. It
understands conditions for

- the host, such as `hdr(host)`, `hdr_dom(host)`, `hdr_end(host)` and `ssl_fc_sni`,
- the path, such as `path`, `path_beg` and simple expressions with `path_reg`,
- HTTPS and the port, with `ssl_fc` and `dst_port`,

also with `acl`, `!`, `or` and `unless`. Everything else counts as unknown, for example
addresses, methods, cookies and counters. If 3lisx would then answer requests that such a rule
could have refused or sent elsewhere, the site is commented out.

The names of the sites come from these conditions, too. A frontend without any host name is
left out.

### What is translated

| HAProxy | 3lisx |
| --- | --- |
| `bind`, also with `ssl` | Listeners |
| `crt`, `crt-list`, `crt-base` | Certificate from files. The chain and the key can be in the same file |
| `use_backend`, `default_backend`, also with a map of hosts | Routes |
| `server`, `default-server` | Upstream. Servers with `backup` are left out |
| `option httpchk`, `http-check` | Check of the servers |
| `redirect`, `http-request redirect` | Redirect with status 307 |
| `http-response set-header`, `http-response del-header` | `headers`, for a whole site |
| `defaults`, also with names and `from` | Counts for the sections that use them |

Left out are, among others, `deny`, passwords, changes of the path, the PROXY protocol, Lua,
`server-template` and certificates of visitors. If a directory contains several certificates,
the name of the file must say for which host it is, for example `example.com.pem` or
`_.example.com.pem` for `*.example.com`.

Conditions of the form `.if` are not possible. Remove them from a copy of the file first.

### Certificates from Certbot

If HAProxy sends requests for `/.well-known/acme-challenge/` to a program such as Certbot, 3lisx
does the same, and the program can still renew the certificates. 3lisx can also
[obtain them itself](#automatic-certificates) if you replace the files by `acme = true`.

### Differences without a note

- A host that no site has gets status 421. HAProxy uses `default_backend` instead.

Try the result on other ports while HAProxy keeps running, as described in
[Afterwards](#afterwards).
