//! `/etc/hosts` management (the original panel's `HostsManager`).

use crate::error::{Error, Result};
use crate::exec::sh_quote;
use crate::service::{is_ip, is_safe_domain, is_safe_token, regex_escape};
use crate::ssh::SshSession;

pub async fn list(session: &mut SshSession) -> Result<Vec<String>> {
    let out = session.exec("cat /etc/hosts").await?;
    SshSession::expect_ok(out, "read /etc/hosts").map(|out| {
        out.stdout
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(str::to_string)
            .collect()
    })
}

pub async fn add(session: &mut SshSession, ip: &str, hostname: &str) -> Result<()> {
    if !is_ip(ip) {
        return Err(Error::Invalid(format!("invalid ip: {ip}")));
    }
    if !is_safe_domain(hostname) && !is_safe_token(hostname) {
        return Err(Error::Invalid(format!("invalid hostname: {hostname}")));
    }
    let pattern = format!("[[:space:]]{}([[:space:]]|$)", regex_escape(hostname));
    let cmd = format!(
        "if grep -qE {pattern} /etc/hosts; then :; else printf '%s\\n' {line} >> /etc/hosts; fi",
        pattern = sh_quote(&pattern),
        line = sh_quote(&format!("{ip} {hostname}")),
    );
    SshSession::expect_ok(session.sudo(&cmd).await?, "add host")?;
    Ok(())
}

pub async fn remove(session: &mut SshSession, hostname: &str) -> Result<()> {
    if !is_safe_domain(hostname) && !is_safe_token(hostname) {
        return Err(Error::Invalid(format!("invalid hostname: {hostname}")));
    }
    // Remove only the matching name. A line such as
    // `127.0.0.1 localhost myhost` keeps `localhost`; a line is dropped only
    // when no names remain. Untouched lines are printed verbatim.
    let script = r#"{
  if ($0 ~ /^[[:space:]]*#/ || NF < 2) { print; next }
  found = 0
  for (i = 2; i <= NF; i++) { if ($i ~ /^#/) break; if ($i == name) found = 1 }
  if (!found) { print; next }
  out = $1; kept = 0
  for (i = 2; i <= NF; i++) {
    if ($i ~ /^#/) { for (j = i; j <= NF; j++) out = out " " $j; break }
    if ($i == name) continue
    out = out " " $i; kept++
  }
  if (kept > 0) print out
}"#;
    let cmd = format!(
        "f=/etc/hosts; umask 077; t=$(mktemp /tmp/gopanel-hosts.XXXXXX) || exit 1; \
         if [ ! -f \"$f\" ]; then rm -f \"$t\"; echo 'missing /etc/hosts' >&2; exit 1; fi; \
         awk -v name={name} {script} \"$f\" > \"$t\"; rc=$?; \
         if [ $rc -eq 0 ]; then cat \"$t\" > \"$f\"; fi; \
         rm -f \"$t\"; exit $rc",
        name = sh_quote(hostname),
        script = sh_quote(script),
    );
    SshSession::expect_ok(session.sudo(&cmd).await?, "remove host")?;
    Ok(())
}
