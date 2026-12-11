# SSH troubleshooting

## `No common Kex algorithm`

Typical error:

```text
ssh error: No common Kex algorithm - ours: ["mlkem768x25519-sha256", "curve25519-sha256", ...],
theirs: ["sntrup761x25519-sha512@openssh.com", "ext-info-s", "kex-strict-s-v00@openssh.com"]
```

### What it means

The SSH server and the client have no key-exchange (KEX) algorithm in common.
In this specific case the server offers only:

- `sntrup761x25519-sha512@openssh.com` (the post-quantum hybrid KEX used by modern OpenSSH)

The Rust SSH library used by RemotePanel (`russh` 0.64) implements
`mlkem768x25519-sha256`, `curve25519-sha256`, and the DH group-exchange families,
but **not** `sntrup761x25519-sha512@openssh.com`. The connection therefore fails
before authentication; the username/password are irrelevant.

This is a server configuration issue, not a wrong password. Servers that offer
only this KEX usually have an explicit `KexAlgorithms` line, a hardening script,
or an appliance/NAS SSH setting that removed the classical algorithms.

### Current build: automatic OpenSSH fallback

Current RemotePanel builds detect this KEX mismatch and retry with the system
OpenSSH client (`ssh`), which supports
`sntrup761x25519-sha512@openssh.com`. The fallback:

- uses `known_hosts.openssh` next to the database (TOFU; strict mode is honored),
- stores the password/passphrase in a mode-0600 `SSH_ASKPASS` file inside a
  mode-0700 temp directory that is removed when the session ends,
- ignores `~/.ssh/config` (`-F /dev/null`) so unexpected options cannot leak in.

Control it with:

```sh
GOPANEL_SSH_TRANSPORT=auto      # default: native, then OpenSSH on KEX mismatch
GOPANEL_SSH_TRANSPORT=openssh   # force the system OpenSSH client
GOPANEL_SSH_TRANSPORT=russh     # never fall back
GOPANEL_SSH_BIN=/usr/bin/ssh    # override the client path
```

If the fallback cannot be used (no `ssh`, restricted environment), or if you
want the native client to work, apply the server-side fix below.

### Fix: add a common KEX on the server

Keep the post-quantum algorithm and add `curve25519-sha256` (best choice) and a
DH fallback.

1. Check the effective configuration:

   ```sh
   sudo sshd -T | grep -i '^kexalgorithms'
   ```

2. Find the active config:

   ```sh
   ls -l /etc/ssh/sshd_config /etc/ssh/sshd_config.d/ 2>/dev/null
   ```

3. Add or edit the `KexAlgorithms` line in `/etc/ssh/sshd_config` or a file in
   `/etc/ssh/sshd_config.d/` (for example `99-remotepanel-kex.conf`):

   ```text
   KexAlgorithms +curve25519-sha256,curve25519-sha256@libssh.org,diffie-hellman-group-exchange-sha256
   ```

   `+` appends to the defaults. If there is already a restrictive
   `KexAlgorithms` line, replace it with an explicit list instead:

   ```text
   KexAlgorithms sntrup761x25519-sha512@openssh.com,curve25519-sha256,curve25519-sha256@libssh.org,diffie-hellman-group-exchange-sha256
   ```

4. Validate and reload:

   ```sh
   # Debian / Ubuntu
   sudo sshd -t && sudo systemctl reload ssh

   # RHEL / Fedora / Rocky / Alma
   sudo sshd -t && sudo systemctl reload sshd

   # macOS (Remote Login)
   sudo sshd -t && sudo launchctl kickstart -k system/com.openssh.sshd
   ```

5. Verify from the client machine:

   ```sh
   ssh -o KexAlgorithms=curve25519-sha256 <user>@<host>
   ```

   Then retry RemotePanel.

### If the server cannot be changed

Use the system OpenSSH client, which supports
`sntrup761x25519-sha512@openssh.com`:

```sh
ssh <user>@<host>
```

RemotePanel uses an in-process `russh` client by default and falls back to the
system OpenSSH client when the KEX does not match. Native support for
`sntrup761x25519-sha512@openssh.com` depends on the upstream `russh` library
adding the algorithm.

### Notes

- Keep `sntrup761x25519-sha512@openssh.com` in the list; adding `curve25519-sha256`
  does not remove the post-quantum option.
- If the server is a NAS/appliance, look for an SSH setting named
  “Key exchange”, “KexAlgorithms”, or “Crypto policy” and enable
  `curve25519-sha256` / `ecdh` / `diffie-hellman-group14-sha256`.
- RemotePanel now detects this specific failure and prints the same guidance in
  the error message.
