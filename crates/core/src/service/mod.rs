//! Per-service managers. Each module operates on a live [`SshSession`] and
//! issues standard Linux commands, mirroring the original panel's service controllers.

pub mod addons;
pub mod apache;
pub mod backup;
pub mod crontab;
pub mod docker;
pub mod fail2ban;
pub mod firewall;
pub mod forwarders;
pub mod hosts;
pub mod installers;
pub mod mongodb;
pub mod mysql;
pub mod nginx;
pub mod php;
pub mod postfix;
pub mod postgresql;
pub mod pureftpd;
pub mod scripts;
pub mod settings;
pub mod site;
pub mod ssl;
pub mod system;
pub mod varnish;
pub mod webserver;

use crate::ssh::SshSession;

/// True for identifiers safe to interpolate into a command unquoted and safe
/// as a filename/user/container component.
///
/// Leading `-` is rejected so a value cannot be mistaken for an option by the
/// remote command (`docker rm`, `crontab -u`, `pure-pw`, …).
pub fn is_safe_token(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '@'))
}

/// True for plausible domain names and wildcard names (`*.example.com`).
pub fn is_safe_domain(s: &str) -> bool {
    if s.is_empty() || s.len() > 253 || s.starts_with('-') {
        return false;
    }
    let body = s.strip_prefix("*.").unwrap_or(s);
    !body.is_empty()
        && body.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        })
}

/// True for a non-wildcard domain or hostname (rejects `*.example.com`).
pub fn is_plain_domain(s: &str) -> bool {
    !s.contains('*') && is_safe_domain(s)
}

/// True for a conservative email address. Deliberately stricter than RFC 5322:
/// this is used for certbot's `-m` argument and similar shell-facing values.
pub fn is_email(s: &str) -> bool {
    if s.is_empty() || s.len() > 254 || s.chars().any(char::is_whitespace) {
        return false;
    }
    let Some((local, domain)) = s.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && local.len() <= 64
        && !local.contains('@')
        && local
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-'))
        && is_safe_domain(domain)
}

/// True for a bare IPv4/IPv6 address.
pub fn is_ip(s: &str) -> bool {
    s.parse::<std::net::IpAddr>().is_ok()
}

/// True for a valid IPv4/IPv6 CIDR block.
pub fn is_cidr(s: &str) -> bool {
    let Some((addr, prefix)) = s.split_once('/') else {
        return false;
    };
    let Ok(ip) = addr.parse::<std::net::IpAddr>() else {
        return false;
    };
    let Ok(prefix) = prefix.parse::<u8>() else {
        return false;
    };
    match ip {
        std::net::IpAddr::V4(_) => prefix <= 32,
        std::net::IpAddr::V6(_) => prefix <= 128,
    }
}

/// True for a bare address or CIDR block.
pub fn is_ip_or_cidr(s: &str) -> bool {
    is_ip(s) || is_cidr(s)
}

/// True when `ip` equals the address `target`, or lies inside the CIDR block
/// `target`. Both must be the same address family.
pub fn address_matches(target: &str, ip: &str) -> bool {
    use std::net::IpAddr;
    let Ok(ip) = ip.trim().parse::<IpAddr>() else {
        return false;
    };
    let (addr, prefix) = match target.trim().split_once('/') {
        Some((addr, prefix)) => (addr, prefix.parse::<u32>().ok()),
        None => (target.trim(), None),
    };
    let Ok(net) = addr.parse::<IpAddr>() else {
        return false;
    };
    match (net, ip) {
        (IpAddr::V4(net), IpAddr::V4(ip)) => {
            let bits = prefix.unwrap_or(32).min(32);
            let mask = if bits == 0 {
                0
            } else {
                u32::MAX << (32 - bits)
            };
            (u32::from(net) & mask) == (u32::from(ip) & mask)
        }
        (IpAddr::V6(net), IpAddr::V6(ip)) => {
            let bits = prefix.unwrap_or(128).min(128);
            let mask = if bits == 0 {
                0
            } else {
                u128::MAX << (128 - bits)
            };
            (u128::from(net) & mask) == (u128::from(ip) & mask)
        }
        _ => false,
    }
}

/// Refuse to block the address this SSH session is connected from, which
/// would lock the operator out (and `ss -K` would kill this very session).
pub async fn ensure_not_own_address(session: &mut SshSession, target: &str) -> crate::Result<()> {
    let out = session
        .exec("printf '%s' \"${SSH_CONNECTION%% *}\"")
        .await?;
    let client = out.stdout.trim();
    if !client.is_empty() && address_matches(target, client) {
        return Err(crate::Error::Invalid(format!(
            "refusing to block {target}: it matches the address you are connected from ({client}). \
             Blocking it would lock you out of this server."
        )));
    }
    Ok(())
}

/// True for a five-field cron expression or an `@daily`-style macro.
pub fn is_safe_schedule(s: &str) -> bool {
    let s = s.trim();
    if s.is_empty() || s.len() > 128 || s.chars().any(char::is_control) {
        return false;
    }
    if s.starts_with('@') {
        return s.chars().all(|c| c.is_ascii_alphanumeric() || c == '@');
    }
    let fields: Vec<&str> = s.split_whitespace().collect();
    fields.len() == 5
        && fields.iter().all(|f| {
            f.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '*' | '/' | ',' | '-'))
        })
}

/// Escape a value for a `sed s/.../.../` replacement.
pub fn sed_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('/', "\\/")
        .replace('&', "\\&")
        .replace('|', "\\|")
}

/// Escape a value so it is literal inside a `sed` regular expression.
pub fn sed_re_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(
            c,
            '\\' | '.' | '*' | '[' | ']' | '^' | '$' | '+' | '?' | '(' | ')' | '{' | '}' | '|'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Escape a value so it is literal inside a POSIX/grep extended regex.
pub fn regex_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(
            c,
            '\\' | '.' | '^' | '$' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Escape a value for a single-quoted shell string.
pub fn sh_single_quote(s: &str) -> String {
    crate::exec::sh_quote(s)
}

/// A short unique suffix for remote temp paths.
pub fn temp_suffix() -> String {
    crate::exec::random_suffix()
}

/// True for absolute paths containing only conservative characters.
pub fn is_safe_path(s: &str) -> bool {
    s.starts_with('/')
        && s.len() <= 4096
        && !s.contains("..")
        && !s.chars().any(char::is_control)
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '.' | ' '))
}

/// True for a value that is safe as one path component (no `/`).
pub fn is_safe_component(s: &str) -> bool {
    is_safe_token(s) && !s.contains('/')
}

/// The full set of services RemotePanel can manage. Used to track
/// `configured_services` on a [`crate::Host`] and to drive the CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceKind {
    Apache,
    Nginx,
    Php,
    Mysql,
    Postgresql,
    Mongodb,
    Postfix,
    PureFtpd,
    Csf,
    Fail2ban,
    Varnish,
    Docker,
    Crontab,
    Ssl,
    Backup,
}

impl ServiceKind {
    pub const ALL: [ServiceKind; 15] = [
        ServiceKind::Apache,
        ServiceKind::Nginx,
        ServiceKind::Php,
        ServiceKind::Mysql,
        ServiceKind::Postgresql,
        ServiceKind::Mongodb,
        ServiceKind::Postfix,
        ServiceKind::PureFtpd,
        ServiceKind::Csf,
        ServiceKind::Fail2ban,
        ServiceKind::Varnish,
        ServiceKind::Docker,
        ServiceKind::Crontab,
        ServiceKind::Ssl,
        ServiceKind::Backup,
    ];

    pub fn id(&self) -> &'static str {
        match self {
            ServiceKind::Apache => "apache",
            ServiceKind::Nginx => "nginx",
            ServiceKind::Php => "php",
            ServiceKind::Mysql => "mysql",
            ServiceKind::Postgresql => "postgresql",
            ServiceKind::Mongodb => "mongodb",
            ServiceKind::Postfix => "postfix",
            ServiceKind::PureFtpd => "pureftpd",
            ServiceKind::Csf => "csf",
            ServiceKind::Fail2ban => "fail2ban",
            ServiceKind::Varnish => "varnish",
            ServiceKind::Docker => "docker",
            ServiceKind::Crontab => "crontab",
            ServiceKind::Ssl => "ssl",
            ServiceKind::Backup => "backup",
        }
    }

    pub fn display(&self) -> &'static str {
        match self {
            ServiceKind::Apache => "Apache",
            ServiceKind::Nginx => "Nginx",
            ServiceKind::Php => "PHP",
            ServiceKind::Mysql => "MySQL / MariaDB",
            ServiceKind::Postgresql => "PostgreSQL",
            ServiceKind::Mongodb => "MongoDB",
            ServiceKind::Postfix => "Postfix",
            ServiceKind::PureFtpd => "Pure-FTPd",
            ServiceKind::Csf => "CSF Firewall",
            ServiceKind::Fail2ban => "Fail2ban",
            ServiceKind::Varnish => "Varnish",
            ServiceKind::Docker => "Docker",
            ServiceKind::Crontab => "Crontab",
            ServiceKind::Ssl => "SSL Certificates",
            ServiceKind::Backup => "Backups",
        }
    }

    /// Candidate init-system unit names. Empty for things that are not
    /// long-running services (`crontab`, `ssl`, `backup`), so the UI does not
    /// offer a restart button that cannot work.
    pub fn restart_units(&self) -> &'static [&'static str] {
        match self {
            ServiceKind::Apache => &["apache2", "httpd"],
            ServiceKind::Nginx => &["nginx"],
            ServiceKind::Php => &[],
            ServiceKind::Mysql => &["mysql", "mariadb"],
            ServiceKind::Postgresql => &["postgresql"],
            ServiceKind::Mongodb => &["mongod", "mongodb"],
            ServiceKind::Postfix => &["postfix"],
            ServiceKind::PureFtpd => &["pure-ftpd"],
            ServiceKind::Csf => &["lfd"],
            ServiceKind::Fail2ban => &["fail2ban"],
            ServiceKind::Varnish => &["varnish"],
            ServiceKind::Docker => &["docker"],
            ServiceKind::Crontab | ServiceKind::Ssl | ServiceKind::Backup => &[],
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        ServiceKind::ALL.into_iter().find(|s| s.id() == id)
    }
}

/// A service's install/restart command set, derived from the detected distro.
pub struct ServiceCommands {
    pub install: String,
    pub restart: String,
}

const MISSING_MARKER: &str = "__REMOTEPANEL_MISSING__";

/// Read a remote file as root, distinguishing "does not exist" from "could
/// not be read".
///
/// Returns `Ok(None)` only when the file is absent and `Ok(Some(""))` for an
/// empty file. Any other failure is an error, so a caller never mistakes a
/// failed read for a missing file and deletes or blanks a real config on
/// rollback.
pub async fn read_existing(session: &mut SshSession, path: &str) -> crate::Result<Option<String>> {
    use crate::exec::{FILE_SEPARATOR, sh_quote};
    let cmd = format!(
        "if [ -e {p} ]; then echo {sep}; base64 -w 0 {p} || exit 1; echo; echo {sep}; \
         else echo {missing}; fi",
        p = sh_quote(path),
        sep = sh_quote(FILE_SEPARATOR),
        missing = MISSING_MARKER,
    );
    let out = session.sudo(&cmd).await?;
    if !out.ok() {
        return Err(crate::Error::Command {
            exit_code: out.exit_code,
            stderr: format!("read {path}: {}", out.detail()),
        });
    }
    parse_read_existing(&out.stdout)
        .map(|bytes| bytes.map(|bytes| String::from_utf8_lossy(&bytes).to_string()))
        .map_err(|err| crate::Error::Other(format!("read {path}: {err}")))
}

fn parse_read_existing(stdout: &str) -> std::result::Result<Option<Vec<u8>>, String> {
    use base64::Engine;
    if stdout.trim() == MISSING_MARKER {
        return Ok(None);
    }
    let sep = crate::exec::FILE_SEPARATOR;
    let start = stdout
        .find(sep)
        .ok_or_else(|| "remote output did not contain the file block".to_string())?;
    let rest = &stdout[start + sep.len()..];
    let end = rest
        .rfind(sep)
        .ok_or_else(|| "remote output was truncated".to_string())?;
    let b64: String = rest[..end].split_whitespace().collect();
    if b64.is_empty() {
        return Ok(Some(Vec::new()));
    }
    base64::engine::general_purpose::STANDARD
        .decode(b64.as_bytes())
        .map(Some)
        .map_err(|err| format!("base64 decode failed: {err}"))
}

/// Restart a system service using whichever init system is present.
pub async fn restart_service(session: &mut SshSession, name: &str) -> crate::Result<()> {
    if !is_safe_token(name) {
        return Err(crate::Error::Invalid(format!(
            "invalid service name: {name}"
        )));
    }
    let cmd = format!(
        "if command -v systemctl >/dev/null 2>&1; then systemctl restart {name}; \
         elif command -v service >/dev/null 2>&1; then service {name} restart; \
         else /etc/init.d/{name} restart; fi"
    );
    let out = session.sudo(&cmd).await?;
    if !out.ok() {
        return Err(crate::Error::Command {
            exit_code: out.exit_code,
            stderr: out.detail(),
        });
    }
    Ok(())
}

/// Try a list of candidate unit names, stopping at the first success. Used by
/// the dashboard where the unit name is distro-dependent (`apache2`/`httpd`).
pub async fn start_service(session: &mut SshSession, name: &str) -> crate::Result<()> {
    service_action(session, name, "start").await
}

pub async fn stop_service(session: &mut SshSession, name: &str) -> crate::Result<()> {
    service_action(session, name, "stop").await
}

/// Reload a service's configuration without dropping connections
/// (`apache2`/`httpd` reload performs a graceful restart).
pub async fn reload_service(session: &mut SshSession, name: &str) -> crate::Result<()> {
    service_action(session, name, "reload").await
}

async fn service_action(session: &mut SshSession, name: &str, action: &str) -> crate::Result<()> {
    if !is_safe_token(name) {
        return Err(crate::Error::Invalid(format!(
            "invalid service name: {name}"
        )));
    }
    let cmd = format!(
        "if command -v systemctl >/dev/null 2>&1; then systemctl {action} {name}; \
         elif command -v service >/dev/null 2>&1; then service {name} {action}; \
         else /etc/init.d/{name} {action}; fi"
    );
    let out = session.sudo(&cmd).await?;
    if !out.ok() {
        return Err(crate::Error::Command {
            exit_code: out.exit_code,
            stderr: out.detail(),
        });
    }
    Ok(())
}

pub async fn restart_first(session: &mut SshSession, units: &[&str]) -> crate::Result<String> {
    service_action_first(session, units, "restart").await
}

pub async fn start_first(session: &mut SshSession, units: &[&str]) -> crate::Result<String> {
    service_action_first(session, units, "start").await
}

pub async fn stop_first(session: &mut SshSession, units: &[&str]) -> crate::Result<String> {
    service_action_first(session, units, "stop").await
}

async fn service_action_first(
    session: &mut SshSession,
    units: &[&str],
    action: &str,
) -> crate::Result<String> {
    if units.is_empty() {
        return Err(crate::Error::Invalid("no service unit".into()));
    }
    let mut last: Option<(u32, String)> = None;
    for unit in units {
        let cmd = format!(
            "if command -v systemctl >/dev/null 2>&1; then systemctl {action} {unit}; \
             elif command -v service >/dev/null 2>&1; then service {unit} {action}; \
             else /etc/init.d/{unit} {action}; fi"
        );
        let out = session.sudo(&cmd).await?;
        if out.ok() {
            return Ok((*unit).to_string());
        }
        last = Some((out.exit_code, out.detail()));
    }
    let (exit_code, stderr) = last.unwrap_or((1, "no candidate unit succeeded".into()));
    Err(crate::Error::Command { exit_code, stderr })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_rejects_leading_dash_and_metachars() {
        assert!(is_safe_token("nginx"));
        assert!(is_safe_token("php8.1-fpm"));
        assert!(is_safe_token("user@host"));
        assert!(!is_safe_token("-f"));
        assert!(!is_safe_token("a b"));
        assert!(!is_safe_token("$(id)"));
        assert!(!is_safe_token(""));
    }

    #[test]
    fn domain_validation() {
        assert!(is_safe_domain("example.com"));
        assert!(is_safe_domain("*.example.com"));
        assert!(!is_safe_domain("-example.com"));
        assert!(!is_safe_domain("example..com"));
        assert!(!is_safe_domain("example.com; id"));
    }

    #[test]
    fn email_validation() {
        assert!(is_email("admin@example.com"));
        assert!(!is_email("admin@example.com; id"));
        assert!(!is_email("admin"));
        assert!(!is_email("a b@example.com"));
    }

    #[test]
    fn ip_and_cidr_validation() {
        assert!(is_ip("192.0.2.1"));
        assert!(is_ip("2001:db8::1"));
        assert!(!is_ip("999.1.1.1"));
        assert!(!is_ip("abc"));
        assert!(is_cidr("192.0.2.0/24"));
        assert!(is_cidr("2001:db8::/32"));
        assert!(!is_cidr("192.0.2.0/33"));
        assert!(is_ip_or_cidr("10.0.0.0/8"));
    }

    #[test]
    fn read_existing_parsing() {
        use base64::Engine;
        let sep = crate::exec::FILE_SEPARATOR;
        assert_eq!(parse_read_existing(MISSING_MARKER).unwrap(), None);
        assert_eq!(
            parse_read_existing(&format!("{sep}\n\n{sep}\n")).unwrap(),
            Some(Vec::new())
        );
        let b64 = base64::engine::general_purpose::STANDARD.encode(b"listen 80;");
        assert_eq!(
            parse_read_existing(&format!("{sep}\n{b64}\n{sep}\n")).unwrap(),
            Some(b"listen 80;".to_vec())
        );
        assert!(parse_read_existing("garbage").is_err());
    }

    #[test]
    fn address_matching() {
        assert!(address_matches("192.0.2.10", "192.0.2.10"));
        assert!(!address_matches("192.0.2.10", "192.0.2.11"));
        assert!(address_matches("192.0.2.0/24", "192.0.2.77"));
        assert!(!address_matches("192.0.2.0/24", "192.0.3.1"));
        assert!(address_matches("0.0.0.0/0", "203.0.113.5"));
        assert!(address_matches("2001:db8::/32", "2001:db8:1::1"));
        assert!(!address_matches("2001:db8::/32", "192.0.2.1"));
        assert!(!address_matches("192.0.2.1", "not-an-ip"));
    }

    #[test]
    fn schedule_validation() {
        assert!(is_safe_schedule("0 3 * * *"));
        assert!(is_safe_schedule("*/5 * * * 1-5"));
        assert!(is_safe_schedule("@daily"));
        assert!(!is_safe_schedule("0 3 * *"));
        assert!(!is_safe_schedule("0 3 * * *\nrm -rf /"));
    }

    #[test]
    fn regex_and_sed_escaping() {
        assert_eq!(regex_escape("a.b"), r"a\.b");
        assert_eq!(sed_re_escape("a.b"), r"a\.b");
        assert_eq!(sed_escape("a/b&c"), r"a\/b\&c");
        assert_eq!(sh_single_quote("a'b"), r"'a'\''b'");
    }
}
