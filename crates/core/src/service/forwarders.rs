//! DNS forwarder management (the original panel's `ForwardersManager`) — manipulates the
//! `nameserver` entries in `/etc/resolv.conf`.
//!
//! Note: on hosts using systemd-resolved or NetworkManager, prefer configuring
//! upstream DNS there; this module matches the original panel's resolv.conf behavior.

use crate::error::{Error, Result};
use crate::exec::sh_quote;
use crate::service::{is_ip, regex_escape};
use crate::ssh::SshSession;

pub async fn list(session: &mut SshSession) -> Result<Vec<String>> {
    let out = session
        .exec("grep -E '^[[:space:]]*nameserver' /etc/resolv.conf")
        .await?;
    SshSession::expect_ok(out, "read nameservers").map(|out| {
        out.stdout
            .lines()
            .filter_map(|l| l.split_whitespace().nth(1).map(str::to_string))
            .collect()
    })
}

pub async fn add(session: &mut SshSession, ip: &str) -> Result<()> {
    if !is_ip(ip) {
        return Err(Error::Invalid(format!("invalid nameserver: {ip}")));
    }
    let pattern = format!(
        "^[[:space:]]*nameserver[[:space:]]+{}([[:space:]]|$)",
        regex_escape(ip)
    );
    let cmd = format!(
        "if grep -qE {pattern} /etc/resolv.conf; then :; \
         else printf '%s\\n' {line} >> /etc/resolv.conf; fi",
        pattern = sh_quote(&pattern),
        line = sh_quote(&format!("nameserver {ip}")),
    );
    SshSession::expect_ok(session.sudo(&cmd).await?, "add nameserver")?;
    Ok(())
}

pub async fn remove(session: &mut SshSession, ip: &str) -> Result<()> {
    if !is_ip(ip) {
        return Err(Error::Invalid(format!("invalid nameserver: {ip}")));
    }
    let pattern = format!(
        "^[[:space:]]*nameserver[[:space:]]+{}([[:space:]]|$)",
        regex_escape(ip)
    );
    let cmd = format!(
        "f=/etc/resolv.conf; umask 077; t=$(mktemp /tmp/gopanel-resolv.XXXXXX) || exit 1; \
         if [ ! -f \"$f\" ]; then echo 'missing /etc/resolv.conf' >&2; exit 1; fi; \
         grep -vE {pattern} \"$f\" > \"$t\"; rc=$?; \
         if [ $rc -le 1 ]; then cat \"$t\" > \"$f\"; rc=0; fi; \
         rm -f \"$t\"; exit $rc",
        pattern = sh_quote(&pattern),
    );
    SshSession::expect_ok(session.sudo(&cmd).await?, "remove nameserver")?;
    Ok(())
}
