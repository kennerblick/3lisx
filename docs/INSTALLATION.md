# Installation

> 3lisx is in early development. Use it on test systems, not for production.

There are no finished packages yet, so you build 3lisx yourself. It runs on Linux, either
as a [systemd service](#systemd-service) or in a [container](#container). Both are tested
in CI with every change.

## systemd service

You need a Linux system with systemd, a C compiler and [Rust](https://rustup.rs).

**1. Check that the ports are free.** 3lisx stops or replaces no other web server. If
this shows a program on port 80 or 443, decide first what should happen to it:

```console
sudo ss --listening --tcp --numeric --processes 'sport = :80 or sport = :443'
```

**2. Build and install.**

```console
git clone https://github.com/kennerblick/3lisx.git
cd 3lisx
cargo build --release --locked
sudo packaging/install.sh
```

The script installs the program, creates the user `elisx` and sets up the service. It
does not start anything.

**3. Write the configuration.** Start with an example and adapt it:

```console
sudo install --mode 640 --group elisx examples/automatic-certificate.toml /etc/3lisx/config.toml
sudoedit /etc/3lisx/config.toml
sudo -u elisx 3lisx check /etc/3lisx/config.toml
```

The check runs as `elisx`, so it also finds files that the service could not read. Before
the first start, it warns that there is no certificate yet.

| Files | Place | Rights |
| --- | --- | --- |
| Own certificates | `/etc/3lisx/certs/` | Keys: owner `root`, group `elisx`, mode 640 |
| Static files | `/var/www/` or `/srv/`, not `/home` or `/tmp` | Readable for `elisx` |
| Automatic certificates | `/var/lib/3lisx/` | Created by 3lisx |

**4. Start.**

```console
sudo systemctl enable --now 3lisx
sudo journalctl --unit 3lisx --follow
```

### Operation

| Task | Command |
| --- | --- |
| Activate a changed configuration without interruption | `sudo systemctl reload 3lisx` |
| Show whether it runs, and with which configuration | `sudo 3lisx status` |
| Read the log | `sudo journalctl --unit 3lisx` |
| Stop | `sudo systemctl stop 3lisx` |
| Change settings of the service | `sudo systemctl edit 3lisx` |

A reload that cannot be completed fails with an error, for example because of a mistake or
an occupied port. The old configuration then stays in force. The log contains the reason,
`sudo 3lisx reload` shows it directly.

### Return to an older configuration

3lisx keeps every configuration that has been active. List them, the newest is last:

```console
sudo 3lisx history
```

Save the wanted version under another name, compare and check it:

```console
sudo 3lisx history 1a2b3c4d5e6f > old.toml
sudo diff old.toml /etc/3lisx/config.toml
sudo install --mode 640 --group elisx old.toml /etc/3lisx/old.toml
sudo -u elisx 3lisx check /etc/3lisx/old.toml
```

Then activate it:

```console
sudo mv /etc/3lisx/old.toml /etc/3lisx/config.toml
sudo systemctl reload 3lisx
```

This replaces the current file. Changes in it that were never activated are not in the
history. Certificates are not part of it either, only their paths.

### Update

```console
git pull
cargo build --release --locked
sudo packaging/install.sh
sudo -u elisx 3lisx check /etc/3lisx/config.toml
sudo systemctl restart 3lisx
```

The configuration and certificates stay. A restart interrupts the service for a moment.

### Removal

```console
sudo systemctl disable --now 3lisx
sudo rm /etc/systemd/system/3lisx.service /etc/sysusers.d/3lisx.conf /usr/local/bin/3lisx
sudo systemctl daemon-reload
```

`/etc/3lisx` and `/var/lib/3lisx` contain your configuration, certificates and private
keys. Delete them only if you no longer need them.

## Container

```console
docker build --file packaging/Dockerfile --tag 3lisx .
docker run --detach --name 3lisx --restart unless-stopped \
  --read-only --cap-drop ALL --security-opt no-new-privileges \
  --tmpfs /run/3lisx:uid=65532,mode=0700 \
  --volume /etc/3lisx:/etc/3lisx:ro \
  --volume 3lisx-state:/var/lib/3lisx \
  --publish 80:80 --publish 443:443 \
  3lisx
```

- 3lisx runs as user 65532. This user must be able to read the configuration, the keys and
  static files.
- The volume `3lisx-state` contains automatic certificates, their keys and the history of
  the configuration, shown by `docker exec 3lisx 3lisx history`. Without it, every
  new container requests new certificates and soon reaches the limits of the authority.
- The image contains no shell. Check a configuration with
  `docker run --rm --volume /etc/3lisx:/etc/3lisx:ro 3lisx check /etc/3lisx/config.toml`.
- Reload with `docker exec 3lisx 3lisx reload`. It says whether the configuration was
  accepted. Mount the directory as shown, not the single file: editors often replace a
  file, and the container would keep the old one.
- 3lisx may see the address of the container network instead of that of the client. Then all
  clients share one [limit for connections](ARCHITECTURE.md#limits). Raise it, or use
  `--network host`.
- Docker allows ports below 1024 without special rights. Other platforms may not. Then
  use higher ports in the configuration.
- The health endpoint must listen on `0.0.0.0` so that the platform can reach it. Do not
  publish its port.
