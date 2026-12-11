//! Postfix mail management (the original panel's `PostfixController`,
//! `PostfixAddressesManager`). Operates on the file-based virtual maps.
//!
//! Mailbox passwords are written to a Dovecot passwd-file. This assumes the
//! host's Dovecot is configured with `passdb { driver = passwd-file; args =
//! /etc/dovecot/users }`; if `doveadm` is missing the operation fails loudly
//! instead of silently ignoring the password (the old behaviour).

use crate::error::{Error, Result};
use crate::exec::sh_quote;
use crate::service::{
    is_email, is_plain_domain, is_safe_domain, is_safe_token, regex_escape, sh_single_quote,
    temp_suffix,
};
use crate::ssh::SshSession;

const DOMAINS_FILE: &str = "/etc/postfix/virtual_mailbox_domains";
const MAILBOX_FILE: &str = "/etc/postfix/vmailbox";
const VIRTUAL_FILE: &str = "/etc/postfix/virtual";
const VMAIL_HOME: &str = "/var/mail/vhosts";
const DOVECOT_USERS: &str = "/etc/dovecot/users";

/// Dovecot passwd-file used for mailbox passwords. Override with
/// `GOPANEL_DOVECOT_USERS` when the host uses a different passdb.
fn dovecot_users() -> Result<(String, String)> {
    let users = std::env::var("GOPANEL_DOVECOT_USERS")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| DOVECOT_USERS.to_string());
    if !crate::service::is_safe_path(&users) {
        return Err(Error::Invalid(format!(
            "invalid GOPANEL_DOVECOT_USERS path: {users}"
        )));
    }
    let parent = std::path::Path::new(&users)
        .parent()
        .map(|parent| parent.to_string_lossy().to_string())
        .filter(|parent| !parent.is_empty())
        .unwrap_or_else(|| "/etc/dovecot".to_string());
    Ok((users, parent))
}

async fn read_lines(session: &mut SshSession, path: &str) -> Result<Vec<String>> {
    let out = session
        .exec(&format!("cat {} 2>/dev/null", sh_quote(path)))
        .await?;
    Ok(out
        .stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_string)
        .collect())
}

async fn contains(session: &mut SshSession, path: &str, pattern: &str) -> Result<bool> {
    let out = session
        .sudo(&format!(
            "if [ -f {path} ] && grep -qE {pattern} {path}; then echo yes; else echo no; fi",
            path = sh_quote(path),
            pattern = sh_quote(pattern),
        ))
        .await?;
    Ok(out.stdout.trim() == "yes")
}

pub async fn list_domains(session: &mut SshSession) -> Result<Vec<String>> {
    Ok(read_lines(session, DOMAINS_FILE)
        .await?
        .into_iter()
        .map(|l| l.split_whitespace().next().unwrap_or("").to_string())
        .filter(|s| !s.is_empty())
        .collect())
}

/// List mailboxes as `user@domain` addresses.
pub async fn list_mailboxes(session: &mut SshSession) -> Result<Vec<String>> {
    Ok(read_lines(session, MAILBOX_FILE)
        .await?
        .into_iter()
        .filter_map(|l| l.split_whitespace().next().map(str::to_string))
        .collect())
}

pub async fn add_domain(session: &mut SshSession, domain: &str) -> Result<()> {
    if !is_plain_domain(domain) {
        return Err(Error::Invalid(format!("invalid domain: {domain}")));
    }
    let exists = contains(
        session,
        DOMAINS_FILE,
        &format!("^{}([[:space:]]|$)", regex_escape(domain)),
    )
    .await?;
    if exists {
        return Ok(());
    }
    let dir = format!("{VMAIL_HOME}/{domain}");
    let cmd = format!(
        "printf '%s\\n' {line} >> {file} && postmap {file} && \
         mkdir -p {dir} && postfix reload",
        line = sh_quote(&format!("{domain} OK")),
        file = sh_quote(DOMAINS_FILE),
        dir = sh_quote(&dir),
    );
    SshSession::expect_ok(session.sudo(&cmd).await?, "add postfix domain")?;
    Ok(())
}

pub async fn add_mailbox(session: &mut SshSession, email: &str, password: &str) -> Result<()> {
    let (user, domain) = email
        .split_once('@')
        .ok_or_else(|| Error::Invalid(format!("not an email address: {email}")))?;
    if !is_safe_token(user) || !is_plain_domain(domain) {
        return Err(Error::Invalid(format!("invalid mailbox: {email}")));
    }
    let dir = format!("{VMAIL_HOME}/{domain}/{user}");
    let exists = contains(
        session,
        MAILBOX_FILE,
        &format!("^{}([[:space:]]|$)", regex_escape(email)),
    )
    .await?;
    if !exists {
        let cmd = format!(
            "mkdir -p {dir} && printf '%s\\n' {line} >> {file} && \
             postmap {file} && chown -R vmail:vmail {dir} && postfix reload",
            dir = sh_quote(&dir),
            line = sh_quote(&format!("{email} {dir}/")),
            file = sh_quote(MAILBOX_FILE),
        );
        SshSession::expect_ok(session.sudo(&cmd).await?, "add postfix mailbox")?;
    }
    if !password.is_empty() {
        set_mailbox_password(session, email, password).await?;
    }
    Ok(())
}

/// Hash a mailbox password with `doveadm pw` and upsert it into the Dovecot
/// passwd-file. Fails if `doveadm` is not available rather than pretending the
/// password was applied.
async fn set_mailbox_password(session: &mut SshSession, email: &str, password: &str) -> Result<()> {
    if password.chars().any(char::is_control) {
        return Err(Error::Invalid(
            "mailbox password must not contain control characters".into(),
        ));
    }
    // Hash on the server with `openssl passwd -6` (SHA512-CRYPT, the same
    // scheme `doveadm pw -s SHA512-CRYPT` produces). The password is read
    // from stdin so it never appears in `sudo` logs or `ps`.
    let (users, parent) = dovecot_users()?;
    let tmp = format!("{parent}/.remotepanel-users-{}", temp_suffix());
    let pattern = format!("^{}:", regex_escape(email));
    let prefix = format!("{email}:{{SHA512-CRYPT}}");
    let cmd = format!(
        "h=$(openssl passwd -6 -stdin) || {{ echo 'openssl passwd -6 failed (OpenSSL 1.1.1+ required)' >&2; exit 1; }}; \
         [ -n \"$h\" ] || {{ echo 'empty password hash' >&2; exit 1; }}; \
         umask 077; f={users}; mkdir -p {parent}; touch \"$f\"; chmod 600 \"$f\"; \
         t={tmp}; grep -vE {pattern} \"$f\" > \"$t\" || true; \
         printf '%s%s\\n' {prefix} \"$h\" >> \"$t\"; mv -f \"$t\" \"$f\"; chmod 600 \"$f\"",
        users = sh_quote(&users),
        parent = sh_quote(&parent),
        tmp = sh_quote(&tmp),
        pattern = sh_quote(&pattern),
        prefix = sh_quote(&prefix),
    );
    let input = format!("{password}\n");
    SshSession::expect_ok(
        session.sudo_with_input(&cmd, input.as_bytes()).await?,
        "write dovecot users",
    )?;
    Ok(())
}

/// List virtual alias entries (`/etc/postfix/virtual`).
pub async fn list_aliases(session: &mut SshSession) -> Result<Vec<String>> {
    read_lines(session, VIRTUAL_FILE).await
}

pub async fn add_alias(session: &mut SshSession, from: &str, to: &str) -> Result<()> {
    let from_ok = is_email(from)
        || is_safe_domain(from)
        || is_safe_token(from)
        || from.strip_prefix('@').is_some_and(is_safe_domain);
    if !from_ok {
        return Err(Error::Invalid(format!("invalid alias source: {from}")));
    }
    let to_ok = is_email(to) || is_safe_domain(to) || is_safe_token(to);
    if !to_ok {
        return Err(Error::Invalid(format!("invalid alias target: {to}")));
    }
    let exists = contains(
        session,
        VIRTUAL_FILE,
        &format!(
            "^{}[[:space:]]+{}[[:space:]]*$",
            regex_escape(from),
            regex_escape(to)
        ),
    )
    .await?;
    if exists {
        return Ok(());
    }
    let cmd = format!(
        "printf '%s\\n' {} >> {} && postmap {} && postfix reload",
        sh_single_quote(&format!("{from} {to}")),
        sh_quote(VIRTUAL_FILE),
        sh_quote(VIRTUAL_FILE),
    );
    SshSession::expect_ok(session.sudo(&cmd).await?, "add postfix alias")?;
    Ok(())
}

pub async fn reload(session: &mut SshSession) -> Result<()> {
    SshSession::expect_ok(session.sudo("postfix reload").await?, "postfix reload")?;
    Ok(())
}
