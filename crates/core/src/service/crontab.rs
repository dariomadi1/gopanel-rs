//! Crontab management (the original panel's `CrontabController`, `CrontabTasksManager`).
//!
//! Jobs are installed by writing the full crontab to a mode-0600 temp file and
//! calling `crontab -u <user> <file>` — avoids feeding a password and content
//! on the same stdin as `sudo -S`.
//!
//! Read-modify-write preserves comments, blank lines, and environment lines
//! such as `MAILTO=` by operating on the raw crontab rather than the filtered
//! display list.

use crate::error::{Error, Result};
use crate::exec::sh_quote;
use crate::service::{is_safe_schedule, is_safe_token, temp_suffix};
use crate::ssh::SshSession;

fn check_user(user: &str) -> Result<()> {
    if !is_safe_token(user) {
        return Err(Error::Invalid(format!("invalid cron user: {user}")));
    }
    Ok(())
}

/// Read the raw crontab, preserving every line.
async fn read_raw(session: &mut SshSession, user: &str) -> Result<Vec<String>> {
    check_user(user)?;
    let out = session
        .sudo(&format!("crontab -l -u {}", sh_quote(user)))
        .await?;
    // `crontab -l` exits 1 when the user has no crontab.
    if !out.ok() {
        if out.exit_code == 1 {
            return Ok(Vec::new());
        }
        return Err(Error::Command {
            exit_code: out.exit_code,
            stderr: format!("read crontab for {user}: {}", out.detail()),
        });
    }
    Ok(out.stdout.lines().map(str::to_string).collect())
}

/// Display list (comments and blank lines removed).
pub async fn list(session: &mut SshSession, user: &str) -> Result<Vec<String>> {
    Ok(read_raw(session, user)
        .await?
        .into_iter()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect())
}

/// Install a full crontab for a user.
pub async fn install(session: &mut SshSession, user: &str, entries: &[String]) -> Result<()> {
    check_user(user)?;
    let content = entries.join("\n") + "\n";
    let tmp = format!("/tmp/gopanel-cron-{}", temp_suffix());
    session.write_file(&tmp, content.as_bytes(), 0o600).await?;
    let apply = format!(
        "crontab -u {user} {tmp}; rc=$?; rm -f {tmp}; exit $rc",
        user = sh_quote(user),
        tmp = sh_quote(&tmp),
    );
    SshSession::expect_ok(session.sudo(&apply).await?, "install crontab")?;
    Ok(())
}

/// Add a single job (`<schedule> <command>`).
pub async fn add(
    session: &mut SshSession,
    user: &str,
    schedule: &str,
    command: &str,
) -> Result<()> {
    if !is_safe_schedule(schedule) {
        return Err(Error::Invalid(format!("invalid cron schedule: {schedule}")));
    }
    if command.trim().is_empty()
        || command.contains(['\n', '\r'])
        || command.chars().any(|c| c.is_control() && c != '\t')
    {
        return Err(Error::Invalid(
            "cron command must be non-empty and single-line".into(),
        ));
    }
    let mut entries = read_raw(session, user).await?;
    entries.push(format!("{} {}", schedule.trim(), command.trim()));
    install(session, user, &entries).await
}

/// Remove every non-comment job whose line contains `needle`.
pub async fn remove_matching(session: &mut SshSession, user: &str, needle: &str) -> Result<usize> {
    if needle.is_empty() {
        return Err(Error::Invalid("empty removal needle".into()));
    }
    let entries = read_raw(session, user).await?;
    let before = entries.len();
    let kept: Vec<String> = entries
        .into_iter()
        .filter(|e| e.trim_start().starts_with('#') || !e.contains(needle))
        .collect();
    let removed = before - kept.len();
    if removed > 0 {
        install(session, user, &kept).await?;
    }
    Ok(removed)
}

/// List accounts with a crontab (`/var/spool/cron{,/crontabs}`).
pub async fn list_users(session: &mut SshSession) -> Result<Vec<String>> {
    // The spool directory is root-only on Debian (mode 1730), so an
    // unprivileged listing silently returns nothing.
    let out = session
        .sudo(
            "if [ -d /var/spool/cron/crontabs ]; then ls -1 /var/spool/cron/crontabs; \
             elif [ -d /var/spool/cron ]; then ls -1 /var/spool/cron; fi",
        )
        .await?;
    Ok(out
        .stdout
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && is_safe_token(l))
        .map(str::to_string)
        .collect())
}
