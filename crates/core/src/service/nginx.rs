//! Nginx server-block management (the original panel's `NginxConfigurationManager`).
//!
//! Supports both Debian-style `sites-available`/`sites-enabled` and
//! `conf.d`-based layouts.

use crate::error::{Error, Result};
use crate::exec::{CommandBuilder, FILE_SEPARATOR, sh_quote};
use crate::service::is_safe_component;
use crate::ssh::SshSession;

pub const BASE: &str = "/etc/nginx";

fn check_name(name: &str) -> Result<()> {
    if !is_safe_component(name) {
        return Err(Error::Invalid(format!("invalid site name: {name}")));
    }
    Ok(())
}

async fn exists(session: &mut SshSession, path: &str) -> Result<bool> {
    let out = session
        .sudo(&format!(
            "if [ -f {path} ]; then echo yes; else echo no; fi",
            path = sh_quote(path)
        ))
        .await?;
    Ok(out.stdout.trim() == "yes")
}

pub async fn list_vhosts(session: &mut SshSession) -> Result<Vec<String>> {
    let mut names: Vec<String> = Vec::new();
    for dir in [format!("{BASE}/sites-available"), format!("{BASE}/conf.d")] {
        let out = session.sudo(&format!("ls -1 {}", sh_quote(&dir))).await?;
        if !out.ok() {
            // A missing directory is fine; a real error is not.
            if out.exit_code != 2 {
                return Err(Error::Command {
                    exit_code: out.exit_code,
                    stderr: format!("list nginx sites in {dir}: {}", out.detail()),
                });
            }
            continue;
        }
        for name in out.stdout.lines().map(str::trim) {
            if !name.is_empty() && !name.ends_with('~') && !names.iter().any(|n| n == name) {
                names.push(name.to_string());
            }
        }
    }
    Ok(names)
}

/// Resolve the on-disk file for a site, checking both layouts.
async fn vhost_path(session: &mut SshSession, name: &str) -> Result<String> {
    check_name(name)?;
    for path in [
        format!("{BASE}/sites-available/{name}"),
        format!("{BASE}/conf.d/{name}"),
    ] {
        if exists(session, &path).await? {
            return Ok(path);
        }
    }
    Err(Error::NotFound(format!("nginx site {name}")))
}

pub async fn read_vhost(session: &mut SshSession, name: &str) -> Result<String> {
    let path = vhost_path(session, name).await?;
    let cmd = CommandBuilder::new().read_file(&path);
    let out = session.sudo(&cmd).await?;
    if !out.ok() {
        return Err(Error::Command {
            exit_code: out.exit_code,
            stderr: format!("read nginx site {name}: {}", out.detail()),
        });
    }
    out.decode_base64_block(FILE_SEPARATOR)
}

pub async fn write_vhost(session: &mut SshSession, name: &str, content: &str) -> Result<()> {
    check_name(name)?;
    // Update an existing file in either layout; otherwise create a new
    // Debian-style site.
    let path = if exists(session, &format!("{BASE}/conf.d/{name}")).await? {
        format!("{BASE}/conf.d/{name}")
    } else {
        format!("{BASE}/sites-available/{name}")
    };
    // A read failure aborts here; treating it as "no previous file" would
    // delete the real vhost if the configuration test fails.
    let old = super::read_existing(session, &path).await?;
    if let Some(old) = old.as_ref().filter(|s| !s.is_empty()) {
        session.record_config_backup("nginx", &path, old);
    }
    session
        .write_file_root(&path, content.as_bytes(), 0o644)
        .await?;
    if let Err(err) = test_config(session).await {
        if let Some(old) = old {
            let _ = session.write_file_root(&path, old.as_bytes(), 0o644).await;
        } else {
            let _ = session.sudo(&format!("rm -f {}", sh_quote(&path))).await;
        }
        return Err(Error::Invalid(format!(
            "nginx configuration test failed; change rolled back: {err}"
        )));
    }
    Ok(())
}

pub async fn enable_vhost(session: &mut SshSession, name: &str) -> Result<()> {
    check_name(name)?;
    let available = format!("{BASE}/sites-available/{name}");
    if !exists(session, &available).await? {
        if exists(session, &format!("{BASE}/conf.d/{name}")).await? {
            return Err(Error::Invalid(format!(
                "{name} lives in conf.d and is enabled by its presence; move it to sites-available to manage it"
            )));
        }
        return Err(Error::NotFound(format!("nginx site {name}")));
    }
    let cmd = format!(
        "ln -sf ../sites-available/{name} {BASE}/sites-enabled/{name}",
        name = sh_quote(name),
        BASE = sh_quote(BASE),
    );
    SshSession::expect_ok(session.sudo(&cmd).await?, "enable nginx site")?;
    Ok(())
}

pub async fn disable_vhost(session: &mut SshSession, name: &str) -> Result<()> {
    check_name(name)?;
    if exists(session, &format!("{BASE}/conf.d/{name}")).await?
        && !exists(session, &format!("{BASE}/sites-available/{name}")).await?
    {
        return Err(Error::Invalid(format!(
            "{name} lives in conf.d and is enabled by its presence; move it to sites-available to manage it"
        )));
    }
    let cmd = format!(
        "rm -f {BASE}/sites-enabled/{name}",
        name = sh_quote(name),
        BASE = sh_quote(BASE),
    );
    SshSession::expect_ok(session.sudo(&cmd).await?, "disable nginx site")?;
    Ok(())
}

/// Validate the whole nginx configuration (`nginx -t`).
pub async fn test_config(session: &mut SshSession) -> Result<String> {
    let out = session.sudo("nginx -t 2>&1").await?;
    if !out.ok() {
        return Err(Error::Command {
            exit_code: out.exit_code,
            stderr: format!("nginx configtest: {}", out.detail()),
        });
    }
    Ok(out.stdout)
}

pub async fn reload(session: &mut SshSession) -> Result<()> {
    SshSession::expect_ok(session.sudo("nginx -s reload").await?, "reload nginx")?;
    Ok(())
}

pub async fn restart(session: &mut SshSession) -> Result<()> {
    super::restart_service(session, "nginx").await
}
