//! Docker management. RemotePanel builds dedicated images/containers
//! (`gopanel_apache`, `gopanel_mysql`, …); this module provides the generic
//! container lifecycle used by those workflows.

use crate::error::{Error, Result};
use crate::exec::sh_quote;
use crate::service::is_safe_token;
use crate::ssh::SshSession;

#[derive(Debug, Clone)]
pub struct Container {
    pub name: String,
    pub image: String,
    pub status: String,
}

pub async fn list_containers(session: &mut SshSession) -> Result<Vec<Container>> {
    let out = session
        .sudo("docker ps -a --format '{{.Names}}|{{.Image}}|{{.Status}}'")
        .await?;
    SshSession::expect_ok(out, "list docker containers").map(|out| {
        out.stdout
            .lines()
            .filter_map(|l| {
                let mut it = l.split('|');
                Some(Container {
                    name: it.next()?.to_string(),
                    image: it.next().unwrap_or("").to_string(),
                    status: it.next().unwrap_or("").to_string(),
                })
            })
            .collect()
    })
}

pub async fn list_images(session: &mut SshSession) -> Result<Vec<String>> {
    let out = session
        .sudo("docker images --format '{{.Repository}}:{{.Tag}}'")
        .await?;
    SshSession::expect_ok(out, "list docker images").map(|out| {
        out.stdout
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && *l != "<none>:<none>")
            .map(str::to_string)
            .collect()
    })
}

async fn lifecycle(session: &mut SshSession, action: &str, name: &str) -> Result<()> {
    if !is_safe_token(name) {
        return Err(Error::Invalid(format!("invalid container: {name}")));
    }
    SshSession::expect_ok(
        session
            .sudo(&format!("docker {action} -- {name}", name = sh_quote(name)))
            .await?,
        "docker lifecycle",
    )
    .map(|_| ())
}

pub async fn start(session: &mut SshSession, name: &str) -> Result<()> {
    lifecycle(session, "start", name).await
}
pub async fn stop(session: &mut SshSession, name: &str) -> Result<()> {
    lifecycle(session, "stop", name).await
}
pub async fn restart(session: &mut SshSession, name: &str) -> Result<()> {
    lifecycle(session, "restart", name).await
}
pub async fn remove(session: &mut SshSession, name: &str) -> Result<()> {
    lifecycle(session, "rm -f", name).await
}
