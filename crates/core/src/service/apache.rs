//! Apache virtual-host management (the original panel's `ApacheVhostsManager`).
//!
//! Handles both Debian (`/etc/apache2`) and RedHat (`/etc/httpd`) layouts.

use crate::error::{Error, Result};
use crate::exec::{CommandBuilder, FILE_SEPARATOR, sh_quote};
use crate::service::is_safe_component;
use crate::ssh::SshSession;

/// Resolve the Apache config root across Debian (`/etc/apache2`) and
/// RedHat (`/etc/httpd`) layouts. Returns `(base, is_debian)`.
async fn base(session: &mut SshSession) -> Result<(String, bool)> {
    let out = session
        .exec(
            "if [ -d /etc/apache2 ]; then echo /etc/apache2; \
             elif [ -d /etc/httpd ]; then echo /etc/httpd; else echo none; fi",
        )
        .await?;
    let base = out.stdout.trim().to_string();
    if base == "none" || base.is_empty() {
        return Err(Error::NotFound("apache config directory".into()));
    }
    let debian = base.ends_with("apache2");
    Ok((base, debian))
}

pub async fn base_dir(session: &mut SshSession) -> Result<String> {
    base(session).await.map(|(base, _)| base)
}

fn vhost_dir(base: &str, debian: bool) -> String {
    if debian {
        format!("{base}/sites-available")
    } else {
        format!("{base}/conf.d")
    }
}

fn check_name(name: &str) -> Result<()> {
    if !is_safe_component(name) {
        return Err(Error::Invalid(format!("invalid vhost name: {name}")));
    }
    Ok(())
}

pub async fn list_vhosts(session: &mut SshSession) -> Result<Vec<String>> {
    let (base, debian) = base(session).await?;
    let dir = vhost_dir(&base, debian);
    let out = session.sudo(&format!("ls -1 {}", sh_quote(&dir))).await?;
    if !out.ok() {
        return Err(Error::Command {
            exit_code: out.exit_code,
            stderr: format!("list apache vhosts: {}", out.detail()),
        });
    }
    Ok(out
        .stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.ends_with('~'))
        .map(str::to_string)
        .collect())
}

pub async fn read_vhost(session: &mut SshSession, name: &str) -> Result<String> {
    check_name(name)?;
    let (base, debian) = base(session).await?;
    let path = format!("{}/{}", vhost_dir(&base, debian), name);
    let cmd = CommandBuilder::new().read_file(&path);
    let out = session.sudo(&cmd).await?;
    if !out.ok() {
        return Err(Error::Command {
            exit_code: out.exit_code,
            stderr: format!("read apache vhost {name}: {}", out.detail()),
        });
    }
    out.decode_base64_block(FILE_SEPARATOR)
}

pub async fn write_vhost(session: &mut SshSession, name: &str, content: &str) -> Result<()> {
    check_name(name)?;
    let (base, debian) = base(session).await?;
    let path = format!("{}/{}", vhost_dir(&base, debian), name);
    // A read failure aborts here; treating it as "no previous file" would
    // delete the real vhost if the configuration test fails.
    let old = super::read_existing(session, &path).await?;
    if let Some(old) = old.as_ref().filter(|s| !s.is_empty()) {
        session.record_config_backup("apache", &path, old);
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
            "apache configuration test failed; change rolled back: {err}"
        )));
    }
    Ok(())
}

pub async fn enable_vhost(session: &mut SshSession, name: &str) -> Result<()> {
    check_name(name)?;
    let (base, debian) = base(session).await?;
    let cmd = if debian {
        format!(
            "if command -v a2ensite >/dev/null 2>&1; then \
               a2ensite {name}; \
             else ln -sf ../sites-available/{name} {base}/sites-enabled/{name}; fi",
            name = sh_quote(name),
            base = sh_quote(&base),
        )
    } else {
        // RedHat includes conf.d/*.conf automatically; re-enable a file that
        // was disabled by this module.
        let path = format!("{base}/conf.d/{name}");
        let disabled = format!("{path}.disabled");
        format!(
            "if [ -f {disabled} ]; then mv -f {disabled} {path}; \
             elif [ ! -f {path} ]; then echo 'missing vhost' >&2; exit 1; fi",
            path = sh_quote(&path),
            disabled = sh_quote(&disabled),
        )
    };
    SshSession::expect_ok(session.sudo(&cmd).await?, "enable apache vhost")?;
    Ok(())
}

pub async fn disable_vhost(session: &mut SshSession, name: &str) -> Result<()> {
    check_name(name)?;
    let (base, debian) = base(session).await?;
    let cmd = if debian {
        format!(
            "if command -v a2dissite >/dev/null 2>&1; then a2dissite {name} || true; fi; \
             rm -f {base}/sites-enabled/{name}",
            name = sh_quote(name),
            base = sh_quote(&base),
        )
    } else {
        let path = format!("{base}/conf.d/{name}");
        format!(
            "if [ -f {path} ]; then mv -f {path} {path}.disabled; \
             elif [ ! -f {path}.disabled ]; then echo 'missing vhost' >&2; exit 1; fi",
            path = sh_quote(&path),
        )
    };
    SshSession::expect_ok(session.sudo(&cmd).await?, "disable apache vhost")?;
    Ok(())
}

/// Validate the whole configuration (`apachectl configtest` / `httpd -t`).
pub async fn test_config(session: &mut SshSession) -> Result<String> {
    let (_, debian) = base(session).await?;
    let cmd = if debian {
        "apachectl configtest 2>&1 || apache2ctl configtest 2>&1"
    } else {
        "httpd -t 2>&1"
    };
    let out = session.sudo(cmd).await?;
    if !out.ok() {
        return Err(Error::Command {
            exit_code: out.exit_code,
            stderr: format!("apache configtest: {}", out.detail()),
        });
    }
    Ok(out.stdout)
}

/// Graceful reload: re-reads configuration and modules without dropping
/// in-flight connections (unlike [`restart`]).
pub async fn reload(session: &mut SshSession) -> Result<()> {
    let base = base_dir(session).await?;
    let svc = if base.contains("apache2") {
        "apache2"
    } else {
        "httpd"
    };
    super::reload_service(session, svc).await
}

pub async fn restart(session: &mut SshSession) -> Result<()> {
    let base = base_dir(session).await?;
    let svc = if base.contains("apache2") {
        "apache2"
    } else {
        "httpd"
    };
    super::restart_service(session, svc).await
}
