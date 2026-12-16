# 3lisx

3lisx is going to be a web server and reverse proxy for Linux that is secure by
default, offers post-quantum key exchange out of the box, and can be run from a
web GUI, an API or plain configuration files.

> **Status: early development, not for production.** 3lisx can forward requests
> and WebSocket connections to several backends, skip failed ones, serve static files,
> redirect, obtain certificates automatically, keep older configurations and show metrics.
> The GUI can set up sites, show certificates and restore earlier configurations. The
> [changelog](CHANGELOG.md) lists everything so far, the [roadmap](docs/ROADMAP.md) shows
> what comes next.

## Goals

- **Secure defaults.** TLS 1.3 only, hybrid post-quantum key exchange preferred,
  no silent downgrade. Weaker settings need an explicit choice and stay visible.
- **No surprises.** A configuration is checked completely before it is activated.
  If activation fails, the running configuration stays in place.
- **One source of truth.** GUI, API and CLI all work on the same readable
  configuration file.
- **Easy migration.** Importers for NGINX, Traefik, Caddy, Apache and HAProxy
  that report everything they cannot translate.

## Try it

Copy [`examples/reverse-proxy.toml`](examples/reverse-proxy.toml), adapt it to
your host names, certificates, backend and the directory with static files. Then start the server:

```console
cargo run --release -- run my-config.toml
```

It checks the configuration first and does not start if there are errors. Requests
are logged as JSON, one line each. `Ctrl+C` lets running requests finish and stops
the server.

For certificates from Let's Encrypt without manual steps, start with
[`examples/automatic-certificate.toml`](examples/automatic-certificate.toml).

To run 3lisx as a systemd service or in a container, see
[`INSTALLATION.md`](docs/INSTALLATION.md).

After a change of the configuration or a certificate, send the process `SIGHUP`:

```console
pkill -HUP 3lisx
```

The new configuration is checked and then replaces the old one without interrupting
requests. If it has errors, nothing changes. The log says which of the two happened.

## Check a configuration

You need [rustup](https://rustup.rs) and a C compiler (`build-essential` on Debian
and Ubuntu).

```console
$ cargo run -- check --no-files examples/reverse-proxy.toml
examples/reverse-proxy.toml: valid
not checked: upstream reachability, free ports
not checked: files and certificates (--no-files)
```

Without `--no-files`, the checker also examines the files on this machine:

- Static directories, certificates and keys exist, and private keys are not
  accessible to all users.
- Certificate and key belong together, and the chain is complete and valid.
- Certificates cover all host names of their sites and fit the TLS profile.


It exits with 0 for a valid configuration, 1 for an invalid one, and 2 for usage
or I/O errors.

## Documentation

| Document | Content |
| --- | --- |
| [Architecture](docs/ARCHITECTURE.md) | Components, data model, API, configuration activation |
| [Command line](docs/COMMANDS.md) | All commands |
| [Migration](docs/MIGRATION.md) | Import from NGINX, Traefik, Caddy, Apache and HAProxy |
| [API](docs/API.md) | First steps with the management API |
| [Security](docs/SECURITY.md) | Reporting vulnerabilities, threat model, TLS and post-quantum policy |
| [Decisions](docs/DECISIONS.md) | Architecture decision records |
| [Roadmap](docs/ROADMAP.md) | Milestones and the next task |
| [Testing](docs/TESTING.md) | Test strategy and CI |
| [Performance](docs/PERFORMANCE.md) | Benchmarks against NGINX, Apache, HAProxy, Caddy and Traefik |
| [Project analysis](docs/PROJECT_ANALYSIS.md) | Starting point of the project |

## Licence

[Apache License 2.0](LICENSE). Contributions are welcome, see
[CONTRIBUTING.md](CONTRIBUTING.md).
