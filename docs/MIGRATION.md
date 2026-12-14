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
The same happens with settings that the import does not know.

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
