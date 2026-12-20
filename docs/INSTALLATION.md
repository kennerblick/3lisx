# Installation

> 3lisx is in early development. Use it on test systems, not for production.

Build 3lisx yourself as described below, or take an executable or image of a
[release](#releases), once there is one. It runs on Linux, either as a
[systemd service](#systemd-service) or in a [container](#container). Both are tested in CI
with every change.

## Releases

Each [release](https://github.com/kennerblick/3lisx/releases) has executables for x86_64
and aarch64, which need Debian 13 or a system with a C library at least as new, and the
image `ghcr.io/kennerblick/3lisx:<version>`. Check that they were built here before you use
them:

```console
gh attestation verify 3lisx-<version>-x86_64-linux.tar.gz --repo kennerblick/3lisx
gh attestation verify oci://ghcr.io/kennerblick/3lisx:<version> --repo kennerblick/3lisx
```

On Debian 13, Ubuntu 26.04 and newer, one line installs the package of a release:

```console
curl -fsSL https://github.com/kennerblick/3lisx/releases/download/v<version>/get.sh | sudo sh
```

It needs `gh` (`sudo apt install gh`, no login), and shows each step before it runs it: download,
checksum, who built the package, `apt-get install`. It installs nothing if one of them fails
([what this promises](DECISIONS.md#adr-0049-what-the-installer-promises)). It starts no service. In a terminal it then opens
[`3lisx-migrate`](MIGRATION.md#with-the-assistant), which takes over an existing web server
only after your confirmation. The same line later installs an update; run
`sudo 3lisx-migrate` again to switch back to the old server. Read the script first if you
prefer: it is a release file like the others.

The package installs everything that the
[steps below](#systemd-service) do with `install.sh`, but below `/usr`:

```console
sudo apt install ./3lisx_<version>_amd64.deb
```

It starts nothing. Write `/etc/3lisx/config.toml`, then
`sudo systemctl enable --now 3lisx`. The package does not restart the service on an update; on
Ubuntu, `needrestart` usually does, otherwise `sudo systemctl restart 3lisx`. Removing it stops the services
and keeps configuration, certificates and history, also with `--purge`.

Otherwise, `packaging/install.sh` takes the extracted `3lisx` as its argument and
installs `3lisx-migrate` next to it. Until
1.0.0, every release is a pre-release.

## systemd service

You need a Linux system with systemd, a C compiler, [Rust](https://rustup.rs) and
[Node.js](https://nodejs.org) 24 or later for the GUI.

**1. Check that the ports are free.** 3lisx stops or replaces no other web server. If
this shows a program on port 80 or 443, decide first what should happen to it:

```console
sudo ss --listening --tcp --numeric --processes 'sport = :80 or sport = :443'
```

**2. Build and install.**

```console
git clone https://github.com/kennerblick/3lisx.git
cd 3lisx
(cd web && npm ci && npm run build)
cargo build --release --locked
sudo packaging/install.sh
```

Without the line that begins with `(cd web`, 3lisx has no GUI but works otherwise.

The script installs the program, creates the users `elisx` and `elisx-admin` and sets up
the services. It does not start anything.

**3. Write the configuration.** Start with an example and adapt it:

```console
sudo install --mode 644 examples/automatic-certificate.toml /etc/3lisx/config.toml
sudoedit /etc/3lisx/config.toml
sudo -u elisx 3lisx check /etc/3lisx/config.toml
```

The check runs as `elisx`, so it also finds files that the service could not read. Before
the first start, it warns that there is no certificate yet.

| Files | Place | Rights |
| --- | --- | --- |
| Configuration | `/etc/3lisx/` | Owner `elisx-admin`, group `elisx`, mode 750, set by the installation |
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
| Read the log | `sudo journalctl --unit 3lisx`, or the [files](ARCHITECTURE.md#logs) in `/var/log/3lisx` |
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

Compare the wanted version with the current file, then return to it:

```console
sudo 3lisx history 1a2b3c4d5e6f | sudo diff - /etc/3lisx/config.toml
sudo 3lisx rollback /etc/3lisx/config.toml 1a2b3c4d5e6f "new backend is too slow"
```

The version is checked like any other configuration. If it is refused, nothing changes. The
command also refuses if the file contains changes that were never activated, because they
are not in the history. Certificates are not part of it either, only their paths.

All commands are listed in [`COMMANDS.md`](COMMANDS.md).

### Management API

Optional. The GUI and the [API](API.md) can show, check and activate configurations. Add
its address to the configuration, then start its service:

```toml
[admin]
address = "127.0.0.1:9443"
```

```console
sudo systemctl reload 3lisx
sudo systemctl enable --now 3lisx-admin
sudo -u elisx-admin 3lisx token create laptop administrator
```

The last command prints a token, valid for 90 days. Another number of days can follow the role. Anyone who has it can change the
configuration and publish every file that 3lisx can read, so store it like a password. The
roles [`read-only` and `operator`](API.md#roles) cannot change the configuration.

The service creates its own certificate. Programs on the same machine can use a copy of it:

```console
sudo cat /var/lib/3lisx-admin/certificate.pem > management.pem
curl --cacert management.pem --header "Authorization: Bearer <token>" \
  https://127.0.0.1:9443/api/v1/status
```

If a program shows a warning instead, compare the fingerprint with the one in
`sudo journalctl --unit 3lisx-admin`. To use another certificate, replace
`certificate.pem` and `key.pem` in `/var/lib/3lisx-admin`, owned by `elisx-admin` and the
key with mode 600, then restart the service. The key must not be a link.

People can also get a name and a password. The command prints the password once:

```console
sudo -u elisx-admin 3lisx user create kim administrator
```

Then open `https://127.0.0.1:9443` on the same machine and log in. The browser warns at the
first visit, because it does not know the certificate. Compare the fingerprint as described
above before you continue. From another computer, forward the port:

```console
ssh -L 9443:127.0.0.1:9443 server.example.com
```

Under "Change password" you can see where you are logged in, end other sessions and add the code of an
authenticator app to your login. Store the
recovery codes that it shows. If both are lost, an administrator of the server helps with
`sudo -u elisx-admin 3lisx user remove-second-factor kim`.

The GUI shows the state and the configuration. With the role `administrator`, sites can
be created, changed and removed, and earlier versions restored. Every change is shown as a
comparison before it becomes active. With the role `operator`, changes can be prepared and saved
for an administrator.

`sudo -u elisx-admin 3lisx token list` shows all tokens and when they were last used, `token delete
<name>` ends the access of one at once. `GET /audit` shows administrators who changed what.

### Update

```console
git pull
(cd web && npm ci && npm run build)
cargo build --release --locked
sudo packaging/install.sh
sudo -u elisx 3lisx check /etc/3lisx/config.toml
sudo systemctl restart 3lisx
sudo systemctl try-restart 3lisx-admin
```

The configuration and certificates stay. A restart interrupts the service for a moment.

### Backup and restore

Everything of 3lisx is in three directories: the configuration with its keys, the
certificates and history of the server, and the users, tokens and audit log of the
management.

```console
sudo systemctl stop 3lisx 3lisx-admin
sudo tar --create --file 3lisx-backup.tar /etc/3lisx /var/lib/3lisx /var/lib/3lisx-admin
sudo systemctl start 3lisx 3lisx-admin
```

The file contains private keys and password hashes: keep it like them. On a new machine,
[install](#systemd-service) 3lisx first, then:

```console
sudo tar --extract --file 3lisx-backup.tar --directory /
sudo systemctl start 3lisx 3lisx-admin
```

`tar` restores owners by name, so the users of 3lisx may have other numbers there.

### Removal

```console
sudo systemctl disable --now 3lisx 3lisx-admin
sudo rm /etc/systemd/system/3lisx.service /etc/systemd/system/3lisx-admin.service \
  /etc/sysusers.d/3lisx.conf /etc/tmpfiles.d/3lisx.conf /etc/logrotate.d/3lisx \
  /usr/local/bin/3lisx /usr/local/bin/3lisx-migrate
sudo systemctl daemon-reload
```

`/etc/3lisx`, `/var/lib/3lisx` and `/var/lib/3lisx-admin` contain your configuration,
certificates and private keys, `/var/log/3lisx` your log files. Delete them only if you no
longer need them.

## Container

```console
docker build --file packaging/Dockerfile --tag 3lisx .
docker run --detach --name 3lisx --restart unless-stopped \
  --read-only --cap-drop ALL --security-opt no-new-privileges --ulimit core=0 \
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
- The [management API](#management-api-in-a-container) runs in a second container.
- The image contains no shell. Check a configuration with
  `docker run --rm --volume /etc/3lisx:/etc/3lisx:ro 3lisx check /etc/3lisx/config.toml`.
- Reload with `docker exec 3lisx 3lisx reload`. It says whether the configuration was
  accepted. Mount the directory as shown, not the single file: editors often replace a
  file, and the container would keep the old one.
- 3lisx may see the address of the container network instead of that of the client. Then all
  clients share the [limits for one client](ARCHITECTURE.md#limits). Raise them, or use
  `--network host`.
- Docker allows ports below 1024 without special rights. Other platforms may not. Then
  use higher ports in the configuration.
- Publish a port under its own number, or under the usual one: `--publish 10443:10443` or
  `--publish 443:8443`, but not `--publish 10443:443`. Browsers name the port in the address, and
  3lisx answers requests for a port that it does not know with status 421
  ([ADR-0051](DECISIONS.md#adr-0051-port-in-the-host)).
- The health endpoint must listen on `0.0.0.0` so that the platform can reach it. Do not
  publish its port.
- The executable lists its crates for scanners such as Grype or Trivy. The versions of
  `aws-lc-sys` and `libsqlite3-sys` tell which AWS-LC and SQLite are inside. CI also writes a
  [bill of materials](DECISIONS.md#adr-0033-software-bill-of-materials) of the image, of the
  GUI and of everything that takes part in the build, in the artifact `sbom` of each run of the workflow Packaging.

### Management API in a container

Optional. The [API](API.md) runs in a container of its own, from the same image but as
user 65533. It cannot read private keys and shares only two things with the server: the
directory of the control socket and the configuration.

1. Add the address to the configuration. It has to be `0.0.0.0`, because Docker forwards
   connections from outside of the container. 3lisx warns about that. The command below
   publishes the port only on the same machine.

   ```toml
   [admin]
   address = "0.0.0.0:9443"
   ```

2. Let user 65533 replace the configuration file. It must not be able to
   read private keys there, so keep them readable for user 65532 only:

   ```console
   sudo chown 65533:65532 /etc/3lisx
   sudo chmod 750 /etc/3lisx
   sudo chmod 644 /etc/3lisx/config.toml
   ```

3. Start the server as above, but with `--volume 3lisx-run:/run/3lisx` instead of
   `--tmpfs …`. Then start the management:

   ```console
   docker run --detach --name 3lisx-admin --restart unless-stopped \
     --user 65533:65533 \
     --read-only --cap-drop ALL --security-opt no-new-privileges --ulimit core=0 \
     --volume 3lisx-run:/run/3lisx \
     --volume /etc/3lisx:/etc/3lisx \
     --volume 3lisx-admin-state:/var/lib/3lisx-admin \
     --publish 127.0.0.1:9443:9443 \
     3lisx admin /etc/3lisx/config.toml
   ```

4. Create a token and copy the certificate for programs that use the API:

   ```console
   docker exec 3lisx-admin 3lisx token create laptop administrator
   docker cp 3lisx-admin:/var/lib/3lisx-admin/certificate.pem management.pem
   ```

Whoever can write to the volume `3lisx-run` as user 65532 or 65533 controls 3lisx, so do
not share it with other containers. Other numbers for these users are only possible if both containers
run as the same one, because the server listens to nobody else
([ADR-0047](DECISIONS.md#adr-0047-who-may-use-the-control-socket)).
