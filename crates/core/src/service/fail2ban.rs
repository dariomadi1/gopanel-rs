//! Fail2ban management (the original panel's `Fail2BanController`,
//! `Fail2BanRecentAttacksTableHelper`).

use crate::error::{Error, Result};
use crate::exec::sh_quote;
use crate::service::{ensure_not_own_address, is_ip, is_safe_token};
use crate::ssh::SshSession;

fn check(jail: &str, ip: &str) -> Result<()> {
    if !is_safe_token(jail) {
        return Err(Error::Invalid(format!("invalid jail: {jail}")));
    }
    if !is_ip(ip) {
        return Err(Error::Invalid(format!("invalid address: {ip}")));
    }
    Ok(())
}

/// List configured jails (`fail2ban-client status` → "Jail list:").
pub async fn list_jails(session: &mut SshSession) -> Result<Vec<String>> {
    let out = session.sudo("fail2ban-client status").await?;
    let out = SshSession::expect_ok(out, "fail2ban status")?;
    let mut jails = Vec::new();
    for line in out.stdout.lines() {
        if let Some((key, val)) = line.split_once(':')
            && key.trim().eq_ignore_ascii_case("Jail list")
        {
            jails = val
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
    }
    Ok(jails)
}

/// Detailed status for one jail (banned IP list, totals).
pub async fn jail_status(session: &mut SshSession, jail: &str) -> Result<String> {
    if !is_safe_token(jail) {
        return Err(Error::Invalid(format!("invalid jail: {jail}")));
    }
    let out = session
        .sudo(&format!("fail2ban-client status {}", sh_quote(jail)))
        .await?;
    SshSession::expect_ok(out, "fail2ban status").map(|o| o.stdout)
}

pub async fn ban(session: &mut SshSession, jail: &str, ip: &str) -> Result<()> {
    check(jail, ip)?;
    ensure_not_own_address(session, ip).await?;
    SshSession::expect_ok(
        session
            .sudo(&format!(
                "fail2ban-client set {} banip {}",
                sh_quote(jail),
                sh_quote(ip)
            ))
            .await?,
        "fail2ban ban",
    )
    .map(|_| ())
}

pub async fn unban(session: &mut SshSession, jail: &str, ip: &str) -> Result<()> {
    check(jail, ip)?;
    SshSession::expect_ok(
        session
            .sudo(&format!(
                "fail2ban-client set {} unbanip {}",
                sh_quote(jail),
                sh_quote(ip)
            ))
            .await?,
        "fail2ban unban",
    )
    .map(|_| ())
}
