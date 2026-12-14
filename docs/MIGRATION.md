# Migration

## From NGINX

```console
3lisx import nginx /etc/nginx/nginx.conf > config.toml
```

The command reads the file with everything that it includes, prints a configuration for
3lisx and changes nothing. NGINX does not have to be installed or stopped. It needs read
access to the configuration, but not to private keys.

The notes appear separately, each with file and line:

| Note | Meaning |
| --- | --- |
| `left out` | Missing in the result |
| `differs` | Translated, or left out without consequences for access, but visitors or backends may notice |
| `not needed` | 3lisx does this anyway or has no use for it |

### Sites that are commented out

3lisx has no passwords, address rules, conditions or regular expressions. A location that
needs them is left out. If another route would then answer its requests, for example `/` for
a protected `/admin`, the whole site is commented out, and the reason is written above it.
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
| `proxy_pass`, `upstream` | Upstream. The path must stay the same |
| `root`, `alias`, `try_files $uri $uri/ =404` | Directory with files. With `alias`, it must end with the path of the location |
| `return` and `rewrite` that redirect | Redirect with status 307 |
| `client_max_body_size` | `max_body_mib`, also the 1 MiB that NGINX uses without an entry |
| `limit_req` | `limit`, for a whole site |
| `add_header`, `proxy_hide_header` | `headers`, for a whole site |

### Differences without a note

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

## From Traefik

```console
3lisx import traefik traefik.yml dynamic.yml compose.yml > config.toml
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
3lisx import traefik all.yml > config.toml
```

### What is translated

| Traefik | 3lisx |
| --- | --- |
| `entryPoints` | Listeners, for either HTTP or HTTPS. A redirect to another entry point becomes a site |
| Rules with `Host`, `Path`, `PathPrefix`, `&&`, `\|\|` and parentheses | Hosts and routes, also according to `priority` |
| `loadBalancer` with addresses or the port of a container, `healthCheck` | Upstream |
| `redirectScheme`, and `redirectRegex` if the path stays the same | Redirect with status 307 |
| `headers` | `headers`, for a whole site |
| `rateLimit`, `buffering.maxRequestBodyBytes` | `limit` and `max_body_mib`, for a whole site |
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
- The header `X-Real-Ip` does not reach the backend.
- The addresses are those inside the container of Traefik. If Docker forwards other ports to
  them, the listeners need these ports when 3lisx runs without a container.

Try the result on other ports while Traefik keeps running, as described in
[Afterwards](#afterwards). Names of containers only work as backends if 3lisx runs in the same
Docker network. Otherwise replace them by addresses.
