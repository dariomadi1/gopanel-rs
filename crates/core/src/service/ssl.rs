//! SSL certificate management via Let's Encrypt / certbot (the original panel's
//! `SSLAlertController`, `WildcardCertificateController`, `CertificateDetails`).

use crate::error::{Error, Result};
use crate::exec::sh_quote;
use crate::service::{is_email, is_safe_component, is_safe_domain};
use crate::ssh::SshSession;

#[derive(Debug, Clone)]
pub struct Certificate {
    pub name: String,
    pub domains: Vec<String>,
    pub expiry: String,
    /// Days until expiry, when `notAfter` could be parsed.
    pub days_left: Option<i64>,
}

/// List certificates under `/etc/letsencrypt/live`.
pub async fn list_certificates(session: &mut SshSession) -> Result<Vec<Certificate>> {
    let names = session
        .sudo(
            "if [ -d /etc/letsencrypt/live ]; then                ls -1 /etc/letsencrypt/live | grep -v '^README$' || true; fi",
        )
        .await?;
    if !names.ok() {
        return Err(Error::Command {
            exit_code: names.exit_code,
            stderr: format!("list certificates: {}", names.detail()),
        });
    }
    let mut certs = Vec::new();
    for name in names
        .stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
    {
        // Lineage names are normally domain-like; refuse anything that is not
        // a plain component rather than interpolating it into a shell command.
        if !is_safe_component(name) {
            continue;
        }
        let path = format!("/etc/letsencrypt/live/{name}/cert.pem");
        let meta = session
            .sudo(&format!(
                "openssl x509 -in {path} -noout -enddate -ext subjectAltName 2>/dev/null",
                path = sh_quote(&path)
            ))
            .await?;
        if !meta.ok() {
            continue;
        }
        let expiry = meta
            .stdout
            .lines()
            .find_map(|l| {
                l.strip_prefix("notAfter=")
                    .map(str::trim)
                    .map(str::to_string)
            })
            .unwrap_or_default();
        let days_left = days_until(&expiry);
        let mut domains: Vec<String> = meta
            .stdout
            .lines()
            .filter_map(|line| {
                let line = line.trim();
                if !line.starts_with("DNS:") {
                    return None;
                }
                Some(
                    line.split(',')
                        .filter_map(|part| part.trim().strip_prefix("DNS:"))
                        .map(str::trim)
                        .filter(|d| !d.is_empty())
                        .map(str::to_string)
                        .collect::<Vec<_>>(),
                )
            })
            .flatten()
            .collect();
        if domains.is_empty() {
            domains = vec![name.to_string()];
        }
        certs.push(Certificate {
            name: name.to_string(),
            domains,
            expiry,
            days_left,
        });
    }
    Ok(certs)
}

fn days_until(not_after: &str) -> Option<i64> {
    // OpenSSL prints e.g. "Mar  1 12:00:00 2026 GMT".
    let without_zone = not_after.trim().trim_end_matches(" GMT").trim();
    let parsed = chrono::NaiveDateTime::parse_from_str(without_zone, "%b %e %H:%M:%S %Y").ok()?;
    let expires = parsed.and_utc();
    Some((expires - chrono::Utc::now()).num_days())
}

/// Issue (or expand) a certificate for the given domains.
pub async fn issue(
    session: &mut SshSession,
    domains: &[String],
    email: &str,
    webserver: &str,
) -> Result<()> {
    if domains.is_empty() || !domains.iter().all(|d| is_safe_domain(d)) {
        return Err(Error::Invalid("invalid or empty domain list".into()));
    }
    if !is_email(email) {
        return Err(Error::Invalid(format!("invalid email address: {email}")));
    }
    let plugin = match webserver {
        "nginx" => "--nginx",
        "apache" | "apache2" => "--apache",
        "standalone" => "--standalone",
        _ => {
            return Err(Error::Invalid(format!(
                "unsupported webserver for certbot: {webserver}"
            )));
        }
    };
    let dflags: String = domains
        .iter()
        .map(|d| format!(" -d {}", sh_quote(d)))
        .collect();
    let cmd = format!(
        "certbot {plugin}{dflags} --expand --non-interactive --agree-tos -m {email} \
         --server https://acme-v02.api.letsencrypt.org/directory",
        email = sh_quote(email)
    );
    SshSession::expect_ok(session.sudo(&cmd).await?, "certbot issue")?;
    Ok(())
}

/// Revoke and delete a certificate lineage.
pub async fn revoke(session: &mut SshSession, name: &str) -> Result<()> {
    if !is_safe_component(name) {
        return Err(Error::Invalid(format!("invalid certificate name: {name}")));
    }
    let cert_path = format!("/etc/letsencrypt/live/{name}/cert.pem");
    let cmd = format!(
        "certbot revoke --cert-path {cert_path} --non-interactive --reason superseded && \
         certbot delete --cert-name {name} --non-interactive",
        cert_path = sh_quote(&cert_path),
        name = sh_quote(name),
    );
    SshSession::expect_ok(session.sudo(&cmd).await?, "certbot revoke")?;
    Ok(())
}

/// Renew all certificates whose hooks reload the given webserver.
pub async fn renew(session: &mut SshSession, webserver: &str) -> Result<()> {
    let hook = match webserver {
        "nginx" => "systemctl reload nginx 2>/dev/null || service nginx reload || nginx -s reload",
        "apache" | "apache2" | "httpd" => {
            "systemctl reload apache2 2>/dev/null || systemctl reload httpd 2>/dev/null || service apache2 reload 2>/dev/null || service httpd reload"
        }
        _ => {
            return Err(Error::Invalid(format!(
                "unsupported webserver: {webserver}"
            )));
        }
    };
    let cmd = format!("certbot renew --quiet --post-hook {}", sh_quote(hook));
    SshSession::expect_ok(session.sudo(&cmd).await?, "certbot renew")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_expiry_days() {
        // A fixed point in the past should be negative; the parser is the
        // important part.
        assert!(days_until("Jan  1 00:00:00 2000 GMT").unwrap() < 0);
        assert!(days_until("not-a-date").is_none());
    }
}
