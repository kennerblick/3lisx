# Command line

`3lisx --help` shows the same commands in short. Exit status: 0 success, 1 invalid
configuration or refused, 2 wrong usage, a file that cannot be read or a server that does
not run.

## Configuration

| Command | Purpose |
| --- | --- |
| `3lisx check <config.toml>` | Find mistakes, change nothing. `--no-files` skips files and certificates |
| `3lisx run <config.toml>` | Check and serve. Usually started by systemd or a container |

## Moving from another web server

`3lisx-migrate` is a program of its own, installed together with 3lisx but not part of the
container image. Exit status: 0 success, 1 nothing usable or something stands in the way,
2 wrong usage or a file that cannot be read.

| Command | Purpose |
| --- | --- |
| `sudo 3lisx-migrate` | Find web servers on this machine, import the configuration of one, write it, try it on other ports and switch to 3lisx, each after a confirmation; run again, switch back, see [Migration](MIGRATION.md#with-the-assistant) |
| `3lisx-migrate survey [--json] <url>` | Look at a running website from outside and report what matters for a move to 3lisx, see [Migration](MIGRATION.md#before-the-move-look-at-the-running-site) |
| `3lisx-migrate import nginx <nginx.conf>` | Translate a configuration of NGINX and print it, change nothing. The notes about differences go to the standard error, see [Migration](MIGRATION.md) |
| `3lisx-migrate import traefik <file> ...` | The same for all files of Traefik and Compose that belong together |
| `3lisx-migrate import caddy <Caddyfile>` | The same for a Caddyfile with everything that it imports |
| `3lisx-migrate import apache <httpd.conf>` | The same for a configuration of Apache. Also looks into the directories of the websites |
| `3lisx-migrate import haproxy <haproxy.cfg> ...` | The same for all files that HAProxy gets with `-f`, in the same order |

## Running server

These commands use the [control socket](ARCHITECTURE.md#control-socket), so they need its
rights, usually with `sudo`. No token is needed.

| Command | Purpose |
| --- | --- |
| `3lisx status` | Version, start, active configuration |
| `3lisx reload` | Activate the changed configuration file |
| `3lisx config` | Print the active configuration |
| `3lisx cache clear` | Empty the [cache](ARCHITECTURE.md#cache) of all sites |
| `3lisx rollback <config.toml> <version> [<comment>]` | Activate an earlier version and write it to the file |

`rollback` refuses to run if the file contains changes that are not active, because they
would be lost. The comment is one line of up to 200 characters and appears in the history.

What would a reload change?

```console
sudo 3lisx config | diff - /etc/3lisx/config.toml
```

## History

| Command | Purpose |
| --- | --- |
| `3lisx history` | When which version became active, by whom and why. The newest is last |
| `3lisx history <version>` | Print this version. The beginning of its name is enough |

## Management API

| Command | Purpose |
| --- | --- |
| `3lisx admin <config.toml>` | Serve the [API](API.md). Usually started by systemd or a container |
| `3lisx user create <name> <role>` | Create a user and print the first password once |
| `3lisx user list` | Names and roles of the users |
| `3lisx user reset-password <name>` | Print a new password once and end all sessions of the user |
| `3lisx user remove-second-factor <name>` | Let the password be enough again, for somebody who has lost the app and the recovery codes. Ends all sessions of the user |
| `3lisx user delete <name>` | End the access of a user at once |
| `3lisx token create <name> <role> [<days>]` | Create a token and print it once. Valid for 90 days without another number, more lead to a warning |
| `3lisx token list` | Names, roles, expiry and last use of the tokens |
| `3lisx token delete <name>` | End the access of a token at once |

The commands for users and tokens must run as the user of the management, with
`sudo -u elisx-admin`. A new password does not remove a second factor. Users are for people, tokens for programs. Both have one of the
[roles](API.md#roles), and no name can be used twice. A new operator or administrator gets a note
about what the role means, on the error output.
