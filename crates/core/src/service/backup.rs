//! Backup engine (the original panel's `BackupController`, `BackupDestinationsManager`,
//! `BackupTasksManager`, `BackupMenuDelegate`). Archives remote paths and ships
//! them to a local directory, an FTP server, or S3-compatible storage.

use crate::error::{Error, Result};
use crate::exec::sh_quote;
use crate::service::{
    crontab, is_ip, is_safe_component, is_safe_domain, is_safe_path, is_safe_token,
    sh_single_quote, temp_suffix,
};
use crate::ssh::SshSession;
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Destination {
    Local {
        path: String,
    },
    Ftp {
        host: String,
        port: u16,
        user: String,
        password: String,
        dir: String,
    },
    S3 {
        bucket: String,
        access_key: String,
        secret_key: String,
        region: String,
    },
}

impl fmt::Debug for Destination {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Destination::Local { path } => f.debug_struct("Local").field("path", path).finish(),
            Destination::Ftp {
                host,
                port,
                user,
                dir,
                ..
            } => f
                .debug_struct("Ftp")
                .field("host", host)
                .field("port", port)
                .field("user", user)
                .field("password", &"***")
                .field("dir", dir)
                .finish(),
            Destination::S3 { bucket, region, .. } => f
                .debug_struct("S3")
                .field("bucket", bucket)
                .field("access_key", &"***")
                .field("secret_key", &"***")
                .field("region", region)
                .finish(),
        }
    }
}

impl Destination {
    /// Human-readable target for reporting.
    pub fn describe(&self) -> String {
        match self {
            Destination::Local { path } => format!("local:{path}"),
            Destination::Ftp {
                host, port, dir, ..
            } => format!("ftp://{host}:{port}{dir}"),
            Destination::S3 { bucket, .. } => format!("s3://{bucket}"),
        }
    }
}

fn normalize_dir(dir: &str) -> String {
    let dir = dir.trim();
    if dir.is_empty() || dir == "/" {
        "/".to_string()
    } else if dir.starts_with('/') {
        dir.trim_end_matches('/').to_string()
    } else {
        format!("/{}", dir.trim_end_matches('/'))
    }
}

fn ftp_prefix(host: &str, port: u16, dir: &str) -> String {
    let dir = normalize_dir(dir);
    let base = dir.trim_end_matches('/');
    format!("ftp://{host}:{port}{base}/")
}

fn check_control(value: &str, what: &str) -> Result<()> {
    if value.chars().any(char::is_control) {
        return Err(Error::Invalid(format!(
            "{what} must not contain control characters"
        )));
    }
    Ok(())
}

fn validate_destination(dest: &Destination) -> Result<()> {
    match dest {
        Destination::Local { path } => {
            if !is_safe_path(path) {
                return Err(Error::Invalid(format!("unsafe local backup path: {path}")));
            }
        }
        Destination::Ftp {
            host,
            user,
            password,
            ..
        } => {
            if !(is_safe_domain(host) || is_ip(host)) {
                return Err(Error::Invalid(format!("invalid FTP host: {host}")));
            }
            if !is_safe_token(user) {
                return Err(Error::Invalid(format!("invalid FTP user: {user}")));
            }
            check_control(password, "FTP password")?;
        }
        Destination::S3 {
            bucket,
            access_key,
            secret_key,
            region,
        } => {
            if !is_safe_token(bucket) {
                return Err(Error::Invalid(format!("invalid S3 bucket: {bucket}")));
            }
            check_control(access_key, "S3 access key")?;
            check_control(secret_key, "S3 secret key")?;
            if !is_safe_token(region) {
                return Err(Error::Invalid(format!("invalid S3 region: {region}")));
            }
        }
    }
    Ok(())
}

fn archive_name(name: &str) -> String {
    let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
    format!("{name}-{stamp}.tar.gz")
}

fn check_archive(archive: &str) -> Result<()> {
    if !is_safe_component(archive) {
        return Err(Error::Invalid(format!("invalid archive name: {archive}")));
    }
    Ok(())
}

/// Create the archive on the server and return its temp path.
pub async fn create_archive(
    session: &mut SshSession,
    paths: &[String],
    archive: &str,
) -> Result<String> {
    check_archive(archive)?;
    if paths.is_empty() {
        return Err(Error::Invalid("no paths to back up".into()));
    }
    for p in paths {
        if !is_safe_path(p) {
            return Err(Error::Invalid(format!("unsafe path: {p}")));
        }
    }
    let list = paths
        .iter()
        .map(|p| sh_single_quote(p))
        .collect::<Vec<_>>()
        .join(" ");
    // mktemp: a predictable root-written path in /tmp could be pre-created as
    // a symlink by another local user. GNU tar exits 1 when a file changed
    // while it was read (normal for live logs/databases); the archive is
    // still complete, so only exit codes >= 2 are failures.
    let cmd = format!(
        "umask 077; t=$(mktemp /tmp/gopanel-backup.XXXXXXXXXX) || exit 1; \
         tar -czf \"$t\" {list}; rc=$?; \
         if [ $rc -le 1 ]; then chmod 600 \"$t\"; printf '%s\\n' \"$t\"; exit 0; fi; \
         rm -f \"$t\"; exit $rc",
        list = list,
    );
    let out = SshSession::expect_ok(session.sudo(&cmd).await?, "create archive")?;
    let tmp = out
        .stdout
        .lines()
        .map(str::trim)
        .rfind(|line| line.starts_with("/tmp/gopanel-backup."))
        .map(str::to_string)
        .ok_or_else(|| Error::Other("tar did not report the archive path".into()))?;
    Ok(tmp)
}

/// Upload an archive to its destination; returns the resolved location.
pub async fn upload(
    session: &mut SshSession,
    tmp: &str,
    archive: &str,
    dest: &Destination,
) -> Result<String> {
    check_archive(archive)?;
    validate_destination(dest)?;
    match dest {
        Destination::Local { path } => {
            let target = format!("{}/{}", path.trim_end_matches('/'), archive);
            let cmd = format!(
                "mkdir -p {} && cp {} {} && chmod 600 {}",
                sh_single_quote(path),
                sh_single_quote(tmp),
                sh_single_quote(&target),
                sh_single_quote(&target)
            );
            SshSession::expect_ok(session.sudo(&cmd).await?, "copy backup")?;
            Ok(target)
        }
        Destination::Ftp {
            host,
            port,
            user,
            password,
            dir,
        } => {
            let url = format!("{}{archive}", ftp_prefix(host, *port, dir));
            // Use a mode-0600 .netrc so the password is not exposed in `ps` on
            // the remote host.
            let netrc_path = format!("/tmp/gopanel-ftp-{}", temp_suffix());
            let netrc = format!(
                "machine {host}\n  login {user}\n  password \"{}\"\n",
                password.replace('\\', "\\\\").replace('"', "\\\"")
            );
            session
                .write_file(&netrc_path, netrc.as_bytes(), 0o600)
                .await?;
            let cmd = format!(
                "curl --fail --silent --show-error --netrc-file {} -T {} {}",
                sh_quote(&netrc_path),
                sh_quote(tmp),
                sh_quote(&url)
            );
            let result = session.sudo(&cmd).await;
            let _ = session
                .sudo(&format!("rm -f {}", sh_quote(&netrc_path)))
                .await;
            SshSession::expect_ok(result?, "upload to ftp")?;
            Ok(url)
        }
        Destination::S3 {
            bucket,
            access_key,
            secret_key,
            region,
        } => {
            let key = format!("s3://{bucket}/{}", archive);
            // Credentials are sourced from stdin so they never appear in the
            // command line that `sudo` logs.
            let cmd = format!(
                "set -a; . /dev/stdin; set +a; \
                 if command -v aws >/dev/null 2>&1; then \
                   aws s3 cp {tmp} {key} --region {region}; \
                 elif command -v s3cmd >/dev/null 2>&1; then \
                   s3cmd --access_key=\"$AWS_ACCESS_KEY_ID\" --secret_key=\"$AWS_SECRET_ACCESS_KEY\" put {tmp} {key}; \
                 else echo 'no aws/s3cmd client installed' >&2; exit 1; fi",
                tmp = sh_single_quote(tmp),
                key = sh_single_quote(&key),
                region = sh_single_quote(region),
            );
            let env = s3_env(access_key, secret_key, region);
            SshSession::expect_ok(
                session.sudo_with_input(&cmd, env.as_bytes()).await?,
                "upload to s3",
            )?;
            Ok(key)
        }
    }
}

/// Full one-shot backup: archive, upload, clean up the temp archive.
pub async fn run(
    session: &mut SshSession,
    name: &str,
    paths: &[String],
    dest: &Destination,
) -> Result<String> {
    if !is_safe_token(name) {
        return Err(Error::Invalid(format!("invalid backup name: {name}")));
    }
    validate_destination(dest)?;
    let archive = archive_name(name);
    let tmp = create_archive(session, paths, &archive).await?;
    let result = upload(session, &tmp, &archive, dest).await;
    let _ = session
        .sudo(&format!("rm -f {}", sh_single_quote(&tmp)))
        .await;
    result
}

/// List local `.tar.gz` backup archives, newest first.
pub async fn list_local(session: &mut SshSession, dir: &str) -> Result<Vec<String>> {
    if !is_safe_path(dir) {
        return Err(Error::Invalid(format!("unsafe backup directory: {dir}")));
    }
    let cmd = format!(
        "if [ -d {dir} ]; then ls -1t {dir}/*.tar.gz 2>/dev/null || true; fi",
        dir = sh_quote(dir)
    );
    SshSession::expect_ok(session.sudo(&cmd).await?, "list local backups").map(|out| {
        out.stdout
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect()
    })
}

/// Delete all but the newest `keep` local `.tar.gz` archives; returns the count
/// removed. Refuses `keep == 0` so a typo cannot wipe the backup directory.
pub async fn prune_local(session: &mut SshSession, dir: &str, keep: usize) -> Result<usize> {
    if !is_safe_path(dir) {
        return Err(Error::Invalid(format!("unsafe backup directory: {dir}")));
    }
    if keep == 0 {
        return Err(Error::Invalid("keep must be at least 1".into()));
    }
    let cmd = format!(
        "d={dir}; if [ -d \"$d\" ]; then \
           ls -1t \"$d\"/*.tar.gz 2>/dev/null | tail -n +{next} \
             | while IFS= read -r f; do rm -f \"$f\"; echo x; done | wc -l; \
         else echo 0; fi",
        dir = sh_quote(dir),
        next = keep + 1,
    );
    let out = SshSession::expect_ok(session.sudo(&cmd).await?, "prune local backups")?;
    Ok(out.stdout.trim().parse().unwrap_or(0))
}

/// Extract a local archive into `target`. For archives created by this module
/// (absolute paths, stored without the leading `/`), use `target = "/"`.
/// Existing files are overwritten; callers must confirm with the user.
pub async fn restore_local(session: &mut SshSession, archive: &str, target: &str) -> Result<()> {
    if !is_safe_path(archive) {
        return Err(Error::Invalid(format!("unsafe archive path: {archive}")));
    }
    if !is_safe_path(target) {
        return Err(Error::Invalid(format!("unsafe restore target: {target}")));
    }
    let cmd = format!(
        "if [ ! -f {archive} ]; then echo 'archive not found' >&2; exit 1; fi; \
         mkdir -p {target} && tar -xzf {archive} -C {target}",
        archive = sh_quote(archive),
        target = sh_quote(target),
    );
    SshSession::expect_ok(session.sudo(&cmd).await?, "restore local backup")?;
    Ok(())
}

/// Install a remote script plus a root crontab entry that runs the backup.
pub async fn schedule(
    session: &mut SshSession,
    name: &str,
    schedule: &str,
    paths: &[String],
    dest: &Destination,
) -> Result<String> {
    if !is_safe_token(name) {
        return Err(Error::Invalid(format!("invalid backup name: {name}")));
    }
    validate_destination(dest)?;
    for p in paths {
        if !is_safe_path(p) {
            return Err(Error::Invalid(format!("unsafe path: {p}")));
        }
    }
    if !crate::service::is_safe_schedule(schedule) {
        return Err(Error::Invalid(format!("invalid cron schedule: {schedule}")));
    }
    let script_path = format!("/usr/local/bin/gopanel-backup-{name}.sh");
    // Credentials live in separate root-only files instead of the script
    // body or the command line.
    if let Some((path, content)) = credentials_file(name, dest) {
        SshSession::expect_ok(
            session
                .sudo(&format!("install -d -m 700 {}", sh_quote(CREDENTIALS_DIR)))
                .await?,
            "create credentials directory",
        )?;
        session
            .write_file_root(&path, content.as_bytes(), 0o600)
            .await?;
    }
    let body = build_script(name, paths, dest);
    session
        .write_file_root(&script_path, body.as_bytes(), 0o700)
        .await?;
    crontab::add(session, "root", schedule, &script_path).await?;
    Ok(script_path)
}

/// Root-only directory holding credentials for scheduled backups.
const CREDENTIALS_DIR: &str = "/etc/remotepanel";

/// Shell-sourceable AWS environment for S3 uploads.
fn s3_env(access_key: &str, secret_key: &str, region: &str) -> String {
    format!(
        "AWS_ACCESS_KEY_ID={}\nAWS_SECRET_ACCESS_KEY={}\nAWS_DEFAULT_REGION={}\n",
        sh_single_quote(access_key),
        sh_single_quote(secret_key),
        sh_single_quote(region)
    )
}

/// Escape a value for a double-quoted `.netrc` token.
fn netrc_value(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

/// The credentials file (path, content) a scheduled backup needs, if any.
fn credentials_file(name: &str, dest: &Destination) -> Option<(String, String)> {
    match dest {
        Destination::Local { .. } => None,
        Destination::Ftp {
            host,
            user,
            password,
            ..
        } => Some((
            format!("{CREDENTIALS_DIR}/backup-{name}.netrc"),
            format!(
                "machine {host}\n  login {user}\n  password \"{}\"\n",
                netrc_value(password)
            ),
        )),
        Destination::S3 {
            access_key,
            secret_key,
            region,
            ..
        } => Some((
            format!("{CREDENTIALS_DIR}/backup-{name}.env"),
            s3_env(access_key, secret_key, region),
        )),
    }
}

fn build_script(name: &str, paths: &[String], dest: &Destination) -> String {
    let archive = format!("{name}-$(date +%Y%m%d-%H%M%S).tar.gz");
    let list = paths
        .iter()
        .map(|p| sh_single_quote(p))
        .collect::<Vec<_>>()
        .join(" ");
    let mut s = String::from("#!/bin/sh\nset -eu\numask 077\n");
    s.push_str(&format!("ARCHIVE=\"{archive}\"\n"));
    s.push_str("TMP=$(mktemp \"/tmp/gopanel-backup-$ARCHIVE.XXXXXX\") || exit 1\n");
    s.push_str("trap 'rm -f \"$TMP\"' EXIT\n");
    // GNU tar exits 1 when files changed while being read; the archive is
    // still usable, so do not let `set -e` abort on it.
    s.push_str(&format!("tar -czf \"$TMP\" {list} || [ $? -eq 1 ]\n"));
    match dest {
        Destination::Local { path } => {
            s.push_str(&format!(
                "mkdir -p {p} && cp \"$TMP\" {p}/\"$ARCHIVE\" && chmod 600 {p}/\"$ARCHIVE\"\n",
                p = sh_single_quote(path)
            ));
        }
        Destination::Ftp {
            host, port, dir, ..
        } => {
            let prefix = ftp_prefix(host, *port, dir);
            let netrc = format!("{CREDENTIALS_DIR}/backup-{name}.netrc");
            s.push_str(&format!(
                "curl --fail --silent --show-error --netrc-file {} -T \"$TMP\" {}\"$ARCHIVE\"\n",
                sh_single_quote(&netrc),
                sh_single_quote(&prefix)
            ));
        }
        Destination::S3 { bucket, .. } => {
            let env = format!("{CREDENTIALS_DIR}/backup-{name}.env");
            s.push_str(&format!("set -a; . {}; set +a\n", sh_single_quote(&env)));
            let prefix = format!("s3://{bucket}/");
            s.push_str(&format!(
                "if command -v aws >/dev/null 2>&1; then aws s3 cp \"$TMP\" {}\"$ARCHIVE\"; \
                 elif command -v s3cmd >/dev/null 2>&1; then \
                   s3cmd --access_key=\"$AWS_ACCESS_KEY_ID\" --secret_key=\"$AWS_SECRET_ACCESS_KEY\" put \"$TMP\" {}\"$ARCHIVE\"; \
                 else echo 'no aws/s3cmd client installed' >&2; exit 1; fi\n",
                sh_single_quote(&prefix),
                sh_single_quote(&prefix),
            ));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ftp_dir_is_normalized() {
        assert_eq!(normalize_dir(""), "/");
        assert_eq!(normalize_dir("/"), "/");
        assert_eq!(normalize_dir("backups"), "/backups");
        assert_eq!(normalize_dir("/backups/"), "/backups");
    }

    #[test]
    fn scheduled_scripts_expand_archive_name() {
        let ftp = Destination::Ftp {
            host: "example.com".into(),
            port: 21,
            user: "u".into(),
            password: "p".into(),
            dir: "backups".into(),
        };
        let script = build_script("db", &["/var/www".to_string()], &ftp);
        assert!(script.contains("mktemp"));
        assert!(script.contains(r#"'ftp://example.com:21/backups/'"$ARCHIVE""#));

        let s3 = Destination::S3 {
            bucket: "bucket".into(),
            access_key: "AK".into(),
            secret_key: "SK".into(),
            region: "us-east-1".into(),
        };
        let script = build_script("db", &["/var/www".to_string()], &s3);
        assert!(script.contains(r#"'s3://bucket/'"$ARCHIVE""#));
        // Credentials are kept out of the script body.
        assert!(!script.contains("'AK'"));
        assert!(!script.contains("'SK'"));
        assert!(script.contains("/etc/remotepanel/backup-db.env"));
        let (path, env) = credentials_file("db", &s3).unwrap();
        assert_eq!(path, "/etc/remotepanel/backup-db.env");
        assert!(env.contains("AWS_SECRET_ACCESS_KEY='SK'"));

        let script = build_script("db", &["/var/www".to_string()], &ftp);
        assert!(!script.contains("u:p"));
        assert!(script.contains("--netrc-file '/etc/remotepanel/backup-db.netrc'"));
        let (_, netrc) = credentials_file("db", &ftp).unwrap();
        assert!(netrc.contains("password \"p\""));
        assert!(script.contains("|| [ $? -eq 1 ]"));
    }

    #[test]
    fn destination_debug_redacts_secrets() {
        let dest = Destination::Ftp {
            host: "example.com".into(),
            port: 21,
            user: "u".into(),
            password: "hunter2".into(),
            dir: "/".into(),
        };
        let text = format!("{dest:?}");
        assert!(!text.contains("hunter2"));
        assert!(text.contains("***"));

        let dest = Destination::S3 {
            bucket: "b".into(),
            access_key: "AKIA".into(),
            secret_key: "SECRET".into(),
            region: "us-east-1".into(),
        };
        let text = format!("{dest:?}");
        assert!(!text.contains("AKIA"));
        assert!(!text.contains("SECRET"));
    }

    #[test]
    fn archive_names_are_validated() {
        assert!(check_archive("db-20240101-120000.tar.gz").is_ok());
        assert!(check_archive("../etc/passwd").is_err());
    }
}
