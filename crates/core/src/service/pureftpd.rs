//! Pure-FTPd account management (the original panel's `PureFtpdAccountsManager`).
//! Uses the `pure-pw` tool and its database.

use crate::error::{Error, Result};
use crate::exec::sh_quote;
use crate::service::{is_safe_path, is_safe_token};
use crate::ssh::SshSession;

fn check_password(password: &str) -> Result<()> {
    if password.chars().any(char::is_control) {
        return Err(Error::Invalid(
            "FTP password must not contain control characters".into(),
        ));
    }
    Ok(())
}

/// List FTP accounts (`pure-pw list`).
pub async fn list_accounts(session: &mut SshSession) -> Result<Vec<String>> {
    let out = session.sudo("pure-pw list").await?;
    SshSession::expect_ok(out, "list ftp accounts").map(|out| {
        out.stdout
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect()
    })
}

/// Create an FTP account whose virtual user maps to an OS uid/gid.
#[allow(clippy::too_many_arguments)]
pub async fn add_account(
    session: &mut SshSession,
    user: &str,
    uid: u32,
    gid: u32,
    home: &str,
    password: &str,
) -> Result<()> {
    if !is_safe_token(user) {
        return Err(Error::Invalid(format!("invalid ftp user: {user}")));
    }
    if !is_safe_path(home) {
        return Err(Error::Invalid(format!("unsafe ftp home: {home}")));
    }
    check_password(password)?;
    // The password (entered twice) is fed on stdin, never on the command line.
    let cmd = format!(
        "pure-pw useradd {user} -u {uid} -g {gid} -d {home} -m && pure-pw mkdb",
        user = sh_quote(user),
        home = sh_quote(home),
    );
    let input = format!("{password}\n{password}\n");
    SshSession::expect_ok(
        session.sudo_with_input(&cmd, input.as_bytes()).await?,
        "add ftp account",
    )?;
    Ok(())
}

pub async fn delete_account(session: &mut SshSession, user: &str) -> Result<()> {
    if !is_safe_token(user) {
        return Err(Error::Invalid(format!("invalid ftp user: {user}")));
    }
    SshSession::expect_ok(
        session
            .sudo(&format!(
                "pure-pw userdel {user} -m && pure-pw mkdb",
                user = sh_quote(user)
            ))
            .await?,
        "delete ftp account",
    )?;
    Ok(())
}

pub async fn set_password(session: &mut SshSession, user: &str, password: &str) -> Result<()> {
    if !is_safe_token(user) {
        return Err(Error::Invalid(format!("invalid ftp user: {user}")));
    }
    check_password(password)?;
    let cmd = format!(
        "pure-pw passwd {user} -m && pure-pw mkdb",
        user = sh_quote(user),
    );
    let input = format!("{password}\n{password}\n");
    SshSession::expect_ok(
        session.sudo_with_input(&cmd, input.as_bytes()).await?,
        "set ftp password",
    )?;
    Ok(())
}
