//! Varnish management (the original panel's Varnish front-end support).

use crate::error::Result;
use crate::ssh::SshSession;

pub async fn status(session: &mut SshSession) -> Result<String> {
    let out = session
        .sudo("varnishadm status 2>/dev/null || systemctl status varnish --no-pager 2>/dev/null || service varnish status 2>/dev/null")
        .await?;
    Ok(out.stdout)
}

pub async fn version(session: &mut SshSession) -> Result<String> {
    let out = session.exec("varnishd -V 2>&1 | head -1").await?;
    Ok(out.stdout.trim().to_string())
}

pub async fn backends(session: &mut SshSession) -> Result<String> {
    let out = session.sudo("varnishadm backend.list 2>&1").await?;
    SshSession::expect_ok(out, "varnish backends").map(|out| out.stdout)
}

/// Purge the entire cache (`ban req.url ~ .`).
pub async fn purge_all(session: &mut SshSession) -> Result<()> {
    SshSession::expect_ok(
        session.sudo("varnishadm 'ban req.url ~ .' 2>&1").await?,
        "varnish purge",
    )?;
    Ok(())
}

pub async fn restart(session: &mut SshSession) -> Result<()> {
    super::restart_service(session, "varnish").await
}
