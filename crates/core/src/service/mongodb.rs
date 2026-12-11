//! MongoDB management (the original panel's `MongoDbController`). Uses `mongosh` when
//! present, falling back to the legacy `mongo` shell.

use crate::error::{Error, Result};
use crate::exec::sh_quote;
use crate::ssh::SshSession;

const SHELL_PICK: &str = "if command -v mongosh >/dev/null 2>&1; then S=mongosh; elif command -v mongo >/dev/null 2>&1; then S=mongo; else echo 'no mongo shell installed' >&2; exit 1; fi; ";

fn shell_cmd(eval: &str) -> String {
    format!(
        "{SHELL_PICK} \"$S\" --quiet --eval {eval}",
        eval = sh_quote(eval)
    )
}

pub async fn list_databases(session: &mut SshSession) -> Result<Vec<String>> {
    let eval = "db.adminCommand({listDatabases:1}).databases.forEach(function(d){print(d.name)})";
    let out = session.sudo(&shell_cmd(eval)).await?;
    SshSession::expect_ok(out, "list mongo databases").map(|out| {
        out.stdout
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect()
    })
}

pub async fn list_users(session: &mut SshSession) -> Result<Vec<String>> {
    let eval = "db.getSiblingDB('admin').system.users.find({},{user:1}).forEach(function(u){print(u.user)})";
    let out = session.sudo(&shell_cmd(eval)).await?;
    SshSession::expect_ok(out, "list mongo users").map(|out| {
        out.stdout
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect()
    })
}

/// Create a database with a small bootstrap collection (MongoDB has no
/// explicit "CREATE DATABASE" statement).
pub async fn create_database(session: &mut SshSession, name: &str) -> Result<()> {
    if !crate::service::is_safe_token(name) {
        return Err(Error::Invalid(format!("invalid database: {name}")));
    }
    let eval = format!(
        "try {{ db.getSiblingDB('{db}').createCollection('_gopanel_init') }} catch (e) {{ if (e.codeName !== 'NamespaceExists') throw e }}",
        db = js_escape(name)
    );
    SshSession::expect_ok(
        session.sudo(&shell_cmd(&eval)).await?,
        "mongo createDatabase",
    )
    .map(|_| ())
}

/// Create a user with a read/readWrite/dbOwner role on one or more databases.
pub async fn create_user(
    session: &mut SshSession,
    user: &str,
    password: &str,
    databases: &[String],
    privilege: &str,
) -> Result<()> {
    if !crate::service::is_safe_token(user) {
        return Err(Error::Invalid(format!("invalid user: {user}")));
    }
    if password.chars().any(char::is_control) {
        return Err(Error::Invalid(
            "password must not contain control characters".into(),
        ));
    }
    let role = match privilege {
        "read" => "read",
        "readwrite" => "readWrite",
        "all" => "dbOwner",
        _ => return Err(Error::Invalid("invalid MongoDB privilege set".into())),
    };
    let mut dbs = Vec::new();
    for db in databases {
        let db = db.trim();
        if db.is_empty() {
            continue;
        }
        if !crate::service::is_safe_token(db) {
            return Err(Error::Invalid(format!("invalid database: {db}")));
        }
        if !dbs.iter().any(|existing| existing == db) {
            dbs.push(db.to_string());
        }
    }
    if dbs.is_empty() {
        return Err(Error::Invalid(
            "select at least one database for the new user".into(),
        ));
    }
    let roles = dbs
        .iter()
        .map(|db| format!("{{role:'{role}',db:'{}'}}", js_escape(db)))
        .collect::<Vec<_>>()
        .join(",");
    let eval = format!(
        "db.getSiblingDB('admin').createUser({{user:'{}',pwd:'{}',roles:[{roles}]}})\n",
        js_escape(user),
        js_escape(password)
    );
    // The script contains the password, so it is piped on stdin instead of
    // passed with `--eval` (which would land in `sudo` logs and `ps`).
    let cmd = format!("{SHELL_PICK} \"$S\" --quiet");
    SshSession::expect_ok(
        session.sudo_with_input(&cmd, eval.as_bytes()).await?,
        "mongo createUser",
    )
    .map(|_| ())
}

fn js_escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\'', "\\'")
}

/// Drop a database.
pub async fn drop_database(session: &mut SshSession, name: &str) -> Result<()> {
    if !crate::service::is_safe_token(name) {
        return Err(Error::Invalid(format!("invalid database: {name}")));
    }
    let eval = format!("db.getSiblingDB('{name}').dropDatabase()");
    SshSession::expect_ok(session.sudo(&shell_cmd(&eval)).await?, "mongo dropDatabase").map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::js_escape;

    #[test]
    fn escapes_js_single_quoted_strings() {
        assert_eq!(js_escape("pa'ss"), "pa\\'ss");
        assert_eq!(js_escape(r"a\b"), r"a\\b");
    }
}
