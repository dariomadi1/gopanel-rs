//! PHP / PHP-FPM management (the original panel's `PhpController`, `PhpConfigurationManager`).

use crate::error::{Error, Result};
use crate::exec::{CommandBuilder, FILE_SEPARATOR, sh_quote};
use crate::service::is_safe_token;
use crate::ssh::SshSession;

/// List installed PHP major.minor versions (from `/etc/php` or Remi/Sury).
pub async fn list_versions(session: &mut SshSession) -> Result<Vec<String>> {
    let out = session
        .exec("ls -1 /etc/php 2>/dev/null; ls -1 /etc/opt/remi 2>/dev/null | sed 's/^php//'")
        .await?;
    let mut versions: Vec<String> = out
        .stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && l.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .map(normalize_version)
        .filter(|v| is_safe_token(v))
        .collect();
    versions.sort_by_key(|v| version_key(v));
    versions.dedup();
    Ok(versions)
}

/// Remi installs `php81`; present it as `8.1` like Debian does.
fn normalize_version(v: &str) -> String {
    if v.len() == 2 && v.chars().all(|c| c.is_ascii_digit()) {
        format!("{}.{}", &v[..1], &v[1..])
    } else {
        v.to_string()
    }
}

fn version_key(v: &str) -> (u32, u32) {
    let mut parts = v.split('.');
    let major = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let minor = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    (major, minor)
}

/// Resolve the Debian, Remi, or system RHEL php.ini path for a version/SAPI.
async fn ini_path(session: &mut SshSession, version: &str, sapi: &str) -> Result<String> {
    let debian = format!("/etc/php/{version}/{sapi}/php.ini");
    let compact = version.replace('.', "");
    let remi = format!("/etc/opt/remi/php{compact}/php.ini");
    let system = "/etc/php.ini".to_string();
    let cmd = format!(
        "for p in {d} {r} {s}; do if [ -f \"$p\" ]; then printf '%s\\n' \"$p\"; exit 0; fi; done; exit 1",
        d = sh_quote(&debian),
        r = sh_quote(&remi),
        s = sh_quote(&system),
    );
    let out = session.sudo(&cmd).await?;
    let found = out.stdout.trim();
    if out.ok() && !found.is_empty() {
        return Ok(found.to_string());
    }
    Err(Error::NotFound(format!(
        "php.ini for PHP {version} ({sapi})"
    )))
}

/// Read the entire `php.ini` file for a version/SAPI, returning `(path, content)`.
pub async fn read_ini_file(
    session: &mut SshSession,
    version: &str,
    sapi: &str,
) -> Result<(String, String)> {
    if !is_safe_token(version) || !is_safe_token(sapi) {
        return Err(Error::Invalid("unsafe php.ini selector".into()));
    }
    let path = ini_path(session, version, sapi).await?;
    let out = session
        .sudo(&CommandBuilder::new().read_file(&path))
        .await?;
    if !out.ok() {
        return Err(Error::Command {
            exit_code: out.exit_code,
            stderr: format!("read {path}: {}", out.detail()),
        });
    }
    let content = out.decode_base64_block(FILE_SEPARATOR)?;
    Ok((path, content))
}

/// Extract a directive value from `php.ini` content.
/// Prefers the last active (uncommented) assignment; falls back to the last
/// commented `; key = value` default only when no active line exists.
pub fn parse_ini_value(content: &str, key: &str) -> Option<String> {
    let mut active: Option<String> = None;
    let mut commented: Option<String> = None;
    for line in content.lines() {
        let trimmed = line.trim();
        let is_comment = trimmed.starts_with(';');
        let body = if is_comment {
            trimmed.trim_start_matches(';').trim_start()
        } else {
            trimmed
        };
        let Some((k, v)) = body.split_once('=') else {
            continue;
        };
        if k.trim().eq_ignore_ascii_case(key) {
            // Strip inline comments only outside quotes.
            let val = v.trim();
            let val =
                if let Some(unquoted) = val.strip_prefix('"').and_then(|s| s.split('"').next()) {
                    unquoted.to_string()
                } else {
                    val.split(';').next().unwrap_or(val).trim().to_string()
                };
            if is_comment {
                commented = Some(val);
            } else {
                active = Some(val);
            }
        }
    }
    active.or(commented)
}

/// Update one or more directives in `php.ini` content.
/// For each key, replaces the first active occurrence if present, otherwise
/// replaces the first commented `; key = ...` occurrence, otherwise appends.
pub fn update_ini_values(content: &str, updates: &[(&str, &str)]) -> String {
    let mut lines: Vec<String> = content.lines().map(str::to_string).collect();
    for (key, value) in updates {
        let replacement = format!("{key} = {value}");
        let mut active_idx = None;
        let mut commented_idx = None;
        for (i, line) in lines.iter().enumerate() {
            let trimmed = line.trim();
            let is_comment = trimmed.starts_with(';');
            let body = if is_comment {
                trimmed.trim_start_matches(';').trim_start()
            } else {
                trimmed
            };
            if let Some((k, _)) = body.split_once('=')
                && k.trim().eq_ignore_ascii_case(key)
            {
                if is_comment {
                    if commented_idx.is_none() {
                        commented_idx = Some(i);
                    }
                } else if active_idx.is_none() {
                    active_idx = Some(i);
                    break;
                }
            }
        }
        if let Some(idx) = active_idx.or(commented_idx) {
            lines[idx] = replacement;
        } else {
            lines.push(replacement);
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn check_selector(version: &str, sapi: &str, key: &str) -> Result<()> {
    if !is_safe_token(version) || !is_safe_token(sapi) || !is_safe_token(key) {
        return Err(Error::Invalid("unsafe php.ini selector".into()));
    }
    Ok(())
}

/// Read a single `php.ini` directive value for a version/SAPI.
pub async fn get_ini(
    session: &mut SshSession,
    version: &str,
    sapi: &str,
    key: &str,
) -> Result<String> {
    check_selector(version, sapi, key)?;
    let (path, content) = read_ini_file(session, version, sapi).await?;
    parse_ini_value(&content, key).ok_or_else(|| Error::NotFound(format!("{key} in {path}")))
}

/// Set one or more `php.ini` directives in a single read-modify-write,
/// taking one config backup snapshot.
pub async fn set_ini_batch(
    session: &mut SshSession,
    version: &str,
    sapi: &str,
    updates: &[(&str, &str)],
) -> Result<()> {
    for (key, value) in updates {
        check_selector(version, sapi, key)?;
        if value.chars().any(char::is_control) {
            return Err(Error::Invalid(
                "php.ini value must not contain control characters".into(),
            ));
        }
    }
    let (path, old) = read_ini_file(session, version, sapi).await?;
    if !old.is_empty() {
        session.record_config_backup("php", &path, &old);
    }
    let updated = update_ini_values(&old, updates);
    session
        .write_file_root(&path, updated.as_bytes(), 0o644)
        .await
}

/// Set a `php.ini` directive, replacing the first matching line or appending it.
pub async fn set_ini(
    session: &mut SshSession,
    version: &str,
    sapi: &str,
    key: &str,
    value: &str,
) -> Result<()> {
    set_ini_batch(session, version, sapi, &[(key, value)]).await
}

/// List PHP-FPM pools for a version.
pub async fn list_fpm_pools(session: &mut SshSession, version: &str) -> Result<Vec<String>> {
    if !is_safe_token(version) {
        return Err(Error::Invalid(format!("invalid PHP version: {version}")));
    }
    let compact = version.replace('.', "");
    let cmd = format!(
        "ls -1 /etc/php/{version}/fpm/pool.d/*.conf \
               /etc/opt/remi/php{compact}/php-fpm.d/*.conf 2>/dev/null \
         | xargs -n1 basename 2>/dev/null"
    );
    let out = session.exec(&cmd).await?;
    Ok(out
        .stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect())
}

/// Restart the PHP-FPM service for a version, trying Debian, Remi, and system RHEL unit names.
pub async fn restart(session: &mut SshSession, version: &str) -> Result<()> {
    if !is_safe_token(version) {
        return Err(Error::Invalid(format!("invalid PHP version: {version}")));
    }
    let compact = version.replace('.', "");
    let debian = format!("php{version}-fpm");
    let remi = format!("php{compact}-php-fpm");
    super::restart_first(session, &[debian.as_str(), remi.as_str(), "php-fpm"]).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ini_prefers_active_over_commented() {
        let ini = "; memory_limit = 64M\nmemory_limit = 256M\n; memory_limit = 512M\n";
        assert_eq!(
            parse_ini_value(ini, "memory_limit").as_deref(),
            Some("256M")
        );
        assert_eq!(
            parse_ini_value("; upload_tmp_dir = /tmp\n", "upload_tmp_dir").as_deref(),
            Some("/tmp")
        );
    }

    #[test]
    fn update_ini_preserves_slashes_and_only_changes_one_line() {
        let ini = "; upload_tmp_dir = /var/tmp\nupload_tmp_dir = /tmp\n; upload_tmp_dir = /other\n";
        let updated = update_ini_values(ini, &[("upload_tmp_dir", "/var/www/tmp")]);
        assert!(updated.contains("upload_tmp_dir = /var/www/tmp"));
        assert!(!updated.contains(r"\/"));
        assert!(updated.contains("; upload_tmp_dir = /var/tmp"));
        assert!(updated.contains("; upload_tmp_dir = /other"));
    }
}
