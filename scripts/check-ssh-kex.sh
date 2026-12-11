#!/bin/sh
# Diagnose an SSH key-exchange (KEX) mismatch without using a password.
# Usage: ./scripts/check-ssh-kex.sh <host> [user] [port]
set -eu

HOST=${1:?usage: check-ssh-kex.sh <host> [user] [port]}
USER=${2:-root}
PORT=${3:-22}

echo "== local OpenSSH =="
ssh -V 2>&1

echo
echo "== server KEX proposal (no password; auth may fail after KEX) =="
# BatchMode avoids any password prompt. The KEX negotiation happens before auth.
ssh -vv -p "$PORT" \
    -o BatchMode=yes \
    -o ConnectTimeout=10 \
    -o StrictHostKeyChecking=accept-new \
    -o UserKnownHostsFile=/dev/null \
    "$USER@$HOST" true 2>&1 |
    grep -E 'peer server KEXINIT|kex: algorithm|no matching key exchange method|Unable to negotiate' || true

echo
echo "== test curve25519-sha256 explicitly =="
if ssh -p "$PORT" \
    -o BatchMode=yes \
    -o ConnectTimeout=10 \
    -o StrictHostKeyChecking=accept-new \
    -o UserKnownHostsFile=/dev/null \
    -o KexAlgorithms=curve25519-sha256 \
    "$USER@$HOST" true 2>&1; then
    echo "curve25519-sha256: OK (authentication also succeeded)"
else
    echo "curve25519-sha256: FAILED (either the server does not offer it, or key auth is unavailable)"
    echo "If the error above says 'no matching key exchange method', the server still needs"
    echo "curve25519-sha256 added to KexAlgorithms. See docs/SSH_TROUBLESHOOTING.md."
fi
