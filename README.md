# RemotePanel

A local-first, SSH-driven server control panel written in Rust. It consists of
a CLI (`remotepanel`) and a native desktop app (`remotepanel-gui`, egui/eframe).

RemotePanel does **not** install an agent or a web panel on the server. It stores
managed servers locally, connects over SSH, and runs privileged commands through
`sudo` to manage common Linux services.

## Features

| Area | Operations |
|---|---|
| Servers | Add/edit/delete/test hosts; password, PEM key, or SSH-agent auth; `~/.ssh/config` import; OS detection |
| Web | Apache/nginx vhosts: list, read, write, enable/disable, config test, restart |
| Data | MySQL/MariaDB databases/users/grants; PostgreSQL databases/roles/grants; MongoDB list/drop |
| PHP | Versions, php.ini get/set, FPM pools, restart (Debian and Remi layouts) |
| Mail/files | Postfix domains/mailboxes/aliases; Pure-FTPd accounts |
| Security | CSF/UFW/firewalld allow/deny; Fail2ban jails/ban/unban; certbot issue/renew/revoke/list |
| Platform | Docker lifecycle; Varnish; `/etc/hosts`; `resolv.conf` nameservers |
| Automation | tar backups to local/FTP/S3, one-shot or cron, local list/prune; community scripts with checksums; installers/packages |
| System | Info, updates, upgrade, reboot-required |
| App | SQLite store, import/export, audit log, config backups, confirmations, remotepanel.conf preview |

## Security model (important)

- **SSH host keys** are pinned on first use in `known_hosts` next to the
  database (TOFU). Later connections must present the same key. Set
  `GOPANEL_STRICT_HOST_KEYS=1` to reject unknown hosts instead of pinning them.
- **Credentials** are stored in the local SQLite database. On Unix the data
  directory is created `0700` and the database/export files `0600`. They are
  still plaintext at rest; use full-disk encryption and a protected account.
  Exports (`.remotepanel`) contain passwords and keys — handle them accordingly.
- **sudo**: a `sudo_password` can be stored per host. If it is empty, the SSH
  password is used. RemotePanel first probes `sudo -n`; NOPASSWD hosts do not
  receive a password. Key-only/agent hosts need a sudo password or NOPASSWD.
- **SSH auth**: password, PEM key, SSH agent (`SSH_AUTH_SOCK`), and a
  keyboard-interactive fallback (password prompts use the stored password;
  OTP/token prompts use `GOPANEL_OTP`). `~/.ssh/config` can be imported for
  `HostName`, `User`, `Port`, and `IdentityFile`.
- **SSH transport fallback**: if the native `russh` client and the server have
  no common KEX (for example a server that only offers
  `sntrup761x25519-sha512@openssh.com`), the app automatically retries with the
  system OpenSSH client (`ssh`). It uses a separate
  `known_hosts.openssh` file next to the DB and a mode-0600 `SSH_ASKPASS`
  secret, both removed when the session ends. Set
  `GOPANEL_SSH_TRANSPORT=russh` to disable the fallback or `openssh` to force it.
- **Remote writes** are streamed to a mode-0600 temp file owned by the SSH user
  and then moved into place with sudo, so file contents do not appear in the
  remote command line.
- **Audit log**: remote commands are recorded with secrets redacted in the local
  `logs` table; vhost/php.ini changes are snapshotted in `config_backups`.
- **Scripts catalog**: plain `http://` catalogs are refused unless
  `GOPANEL_ALLOW_INSECURE_SCRIPTS=1` is set. Deployment requires the script's
  `review_status` to be empty or `approved`. If a catalog script includes a
  `sha256`, it is verified before writing/execution.
- **Downloads**: WP-CLI is verified against the published SHA-512; Roundcube
  can be pinned with `GOPANEL_ROUNDCUBE_SHA256`.

No inbound port is opened by RemotePanel. The only outbound traffic is SSH and,
if you use the community catalog, HTTPS to the configured scripts base.

## Build

Requires Rust 1.88 or newer (edition 2024 + let-chains).

```sh
cargo build --release
# CLI
./target/release/remotepanel --help
# GUI
./target/release/remotepanel-gui
```

On macOS you can build an app bundle:

```sh
./scripts/bundle-macos.sh
open "dist/RemotePanel.app"
```

## CLI quickstart

```sh
# Add a server (prompts for the SSH password)
remotepanel server add web1 192.0.2.10 --user root

# Key auth + a separate sudo password
# The key-auth path prompts for the sudo password; press Enter for NOPASSWD.
remotepanel server add db1 192.0.2.11 --user admin --auth key \
  --key ~/.ssh/id_ed25519

# Resolve an alias through ~/.ssh/config (HostName/User/Port/IdentityFile)
remotepanel server add staging staging --ssh-config

# SSH agent
remotepanel server add prod prod.example.com --auth agent

# Read a secret from stdin instead of argv
printf '%s\n' "$SSH_PASSWORD" | remotepanel server add web2 192.0.2.12 --password-stdin

remotepanel server test web1

remotepanel system web1 info
remotepanel apache web1 list
remotepanel apache web1 show example.com
remotepanel nginx web1 test

remotepanel mysql web1 databases
remotepanel mysql web1 create-db app --charset utf8mb4
remotepanel postgres web1 databases

remotepanel cron web1 list root
remotepanel cron web1 add root "0 3 * * *" /usr/local/bin/backup.sh
remotepanel backup web1 run --name www --paths /var/www --local /var/backups
remotepanel backup web1 list-local /var/backups
remotepanel backup web1 prune-local /var/backups --keep 7
remotepanel backup web1 restore-local /var/backups/site-20260101-030000.tar.gz --target /
remotepanel ssl web1 issue example.com www.example.com --email admin@example.com
remotepanel ssl web1 revoke example.com
remotepanel install web1 package htop,git
remotepanel install web1 service apache,mysql,php,certbot

remotepanel logs --limit 20
```

Run `remotepanel <command> --help` for the full surface.

## GUI

The desktop app opens on a server connection screen. Choose a saved SSH
server and click Connect; the sidebar and control panels appear only after the
SSH connection succeeds. The top-bar Log out action closes the workspace and
returns to the server list.
The desktop app uses a polished dark/light control-plane shell with a grouped,
collapsible icon sidebar, server status bar, command palette (`⌘K` / `Ctrl+K`),
dashboard gauges, status pills, and modal dialogs for server setup and
confirmations. Use the chevron at the top-left or `⌘B` / `Ctrl+B` to collapse
the sidebar to an icon rail; tooltips identify each icon.
It exposes the same operations across screens for servers, the dashboard,
a **Site Wizard** for creating static, PHP, and Node websites with a
self-signed or Let's Encrypt HTTPS certificate, a **Manage Site** page for
browsing/uploading/downloading/deleting site files and reconfiguring SSL, the
**Configuration** hub (Apache, nginx, PHP, PHP modules, Fail2Ban, and
system updates), a **Web Server** page that auto-detects Apache or nginx and
shows only the active server's virtual hosts, settings, lifecycle controls,
and switch action, **Services** (install/uninstall with Apache/nginx conflict prevention, prerequisite checks, and an **Installed Services** tab strip; installed phpMyAdmin, Redis, Node.js, Composer, and WP-CLI open dedicated configuration pages; mutually exclusive Apache/nginx plus
MySQL, PHP, certbot, fail2ban, Composer, NodeJS, WP-CLI, phpMyAdmin, and
Redis),
databases, mail/FTP, cron, security, Docker, Varnish, hosts/DNS, backups,
scripts, installers, logs, and settings. phpMyAdmin has a dedicated page with
its connection URL, browser launch, web-server integration controls, config
path, links to MySQL/PHP/SSL, and generated login details. Service credentials
are stored locally per host; phpMyAdmin can create/reset a dedicated MySQL admin
login, and logins created through the MySQL, PostgreSQL, and MongoDB screens are
saved and shown with reveal/copy controls.

## Environment variables

| Variable | Purpose |
|---|---|
| `REMOTEPANEL_DB` | Path to the SQLite database (defaults to the per-user data dir; `GOPANEL_DB` is still accepted) |
| `REMOTEPANEL_THEME` | `light` or `dark` to choose the initial theme |
| `GOPANEL_STRICT_HOST_KEYS` | `1`/`true` rejects unknown host keys instead of TOFU |
| `REMOTEPANEL_SCRIPTS_BASE` | Script catalog URL or local JSON file (no built-in upstream) |
| `GOPANEL_ALLOW_INSECURE_SCRIPTS` | Allow an `http://` catalog (not recommended) |
| `GOPANEL_OTP` | OTP/token answer for keyboard-interactive 2FA prompts |
| `GOPANEL_SSH_CONFIG` | Override the `~/.ssh/config` path used for alias import |
| `GOPANEL_DOVECOT_USERS` | Dovecot passwd-file for Postfix mailbox passwords |
| `GOPANEL_ROUNDCUBE_SHA256` | Pin the Roundcube release tarball digest |
| `GOPANEL_SSH_TRANSPORT` | `auto` (default), `russh`, or `openssh` fallback |
| `GOPANEL_SSH_BIN` | Path to the OpenSSH client used by the fallback |

Default data locations:

- macOS: `~/Library/Application Support/io.remotepanel.RemotePanel/remotepanel.sqlite`
- Linux: `~/.local/share/remotepanel/remotepanel.sqlite`

## Remote requirements

- Linux with a POSIX shell and `sudo`.
- Per-service tools: `apachectl`/`httpd`, `nginx`, `mysql`, `psql`, `mongosh`/`mongo`,
  `postfix` + `doveadm`/Dovecot for mailbox passwords, `pure-pw`, `csf`/`ufw`/
  `firewall-cmd`, `fail2ban-client`, `certbot`, `docker`, `varnishadm`, `tar`,
  `base64`, `curl`, `sha256sum`/`sha512sum` for verified downloads.
- Mailbox passwords are written to `/etc/dovecot/users` (SHA512-CRYPT) by default
  and assume Dovecot uses that passwd-file. Set `GOPANEL_DOVECOT_USERS` for a
  different passdb file.

## Known limitations

- Managed sites are stored in the local SQLite database and listed per selected
  host. The Manage Site page can browse a site directory, upload/download files,
  delete files, change SSL mode, and delete the website (optionally with its
  files). Domain, directory, and type are fixed after provisioning; delete and
  recreate a site to change those.
- Site Wizard SSL: self-signed certificates are generated immediately with
  OpenSSL. Let's Encrypt uses certbot's Apache/nginx plugin, requires a public
  domain, inbound ports 80/443, and an email; certbot's timer renews the
  90-day certificate automatically.
- Apache and nginx are treated as mutually exclusive. The Web Server page
  detects the installed server, routes to its page, and offers a switch action
  that removes the old packages while keeping configuration files.
- The Services screen installs distribution packages and the supported
  add-ons. The Configuration screen edits Apache/nginx/PHP/Fail2Ban settings via
  managed includes (nginx worker directives are written to `nginx.conf`), runs
  config tests, and rolls back failed changes. Older PHP versions may require
  an additional distribution repository. DNS-zone management is not
  implemented.
- `~/.ssh/config` import covers `HostName`/`User`/`Port`/`IdentityFile` only;
  `Include`, `Match`, `CanonicalizeHostname`, and `ProxyJump` are not implemented.
- The native `russh` client does not implement
  `sntrup761x25519-sha512@openssh.com`; the app auto-falls back to the system
  OpenSSH client. If `ssh` is unavailable, add `curve25519-sha256` on the
  server (see the troubleshooting guide).
- Backup restore is a raw `tar -xzf` into a chosen directory; it is confirmed but overwrites files and does not understand per-service layouts.
- Remote commands are bounded at 120s and 8 MiB of output; very large operations
  should be run from a terminal.
- A few settings writes (e.g. php.ini via the CLI) still do not prompt; the main
  drop/delete/remove/purge/upgrade/vhost-overwrite actions are confirmed.
- Signature verification is not implemented for the community catalog; only
  optional SHA-256 pinning.
- Scheduled FTP/S3 backup scripts keep their credentials in a root-only `0700`
  script (one-shot FTP uses a mode-`0600` netrc); prefer a dedicated credential
  file if local root is not trusted.

## Troubleshooting

If SSH fails with `No common Kex algorithm` (for example a server that only
offers `sntrup761x25519-sha512@openssh.com`), see
[`docs/SSH_TROUBLESHOOTING.md`](docs/SSH_TROUBLESHOOTING.md) for the server-side
fix and verification steps. To diagnose from your Mac without a password:

```sh
./scripts/check-ssh-kex.sh <host> <user>
```

## Development

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The full review that drove the current hardening pass is in
[`CODE_REVIEW.md`](CODE_REVIEW.md).

## License

MIT — see [`LICENSE`](LICENSE).
