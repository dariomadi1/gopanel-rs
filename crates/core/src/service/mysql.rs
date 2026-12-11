//! MySQL / MariaDB management (the original panel's `MysqlDatabasesManager`,
//! `MysqlUsersManager`). Commands run through `sudo mysql` by default.

use crate::error::{Error, Result};
use crate::service::is_safe_token;
use crate::ssh::SshSession;

pub async fn list_databases(session: &mut SshSession) -> Result<Vec<String>> {
    let out = session.sudo("mysql -N -B -e 'SHOW DATABASES'").await?;
    SshSession::expect_ok(out, "list mysql databases").map(|out| {
        out.stdout
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect()
    })
}

pub async fn create_database(session: &mut SshSession, name: &str, charset: &str) -> Result<()> {
    let name = sanitize_ident(name)?;
    if !is_safe_token(charset) {
        return Err(Error::Invalid(format!("invalid charset: {charset}")));
    }
    let sql = format!("CREATE DATABASE `{name}` CHARACTER SET {charset}");
    run_sql(session, &sql).await
}

pub async fn drop_database(session: &mut SshSession, name: &str) -> Result<()> {
    let name = sanitize_ident(name)?;
    run_sql(session, &format!("DROP DATABASE `{name}`")).await
}

pub async fn list_users(session: &mut SshSession) -> Result<Vec<(String, String)>> {
    let out = session
        .sudo("mysql -N -B -e 'SELECT user,host FROM mysql.user'")
        .await?;
    SshSession::expect_ok(out, "list mysql users").map(|out| {
        out.stdout
            .lines()
            .filter_map(|l| {
                let mut it = l.split_whitespace();
                Some((it.next()?.to_string(), it.next().unwrap_or("%").to_string()))
            })
            .collect()
    })
}

pub async fn create_user(
    session: &mut SshSession,
    user: &str,
    host: &str,
    password: &str,
) -> Result<()> {
    let user = sanitize_ident(user)?;
    let host = sanitize_host(host)?;
    if password.chars().any(char::is_control) {
        return Err(Error::Invalid(
            "password must not contain control characters".into(),
        ));
    }
    let sql = format!(
        "CREATE USER '{user}'@'{host}' IDENTIFIED BY '{}'",
        sql_string(password)
    );
    run_sql(session, &sql).await
}

/// Create (or update) a user and grant a privilege set on one or more
/// databases in a single operation.
pub async fn create_user_with_grants(
    session: &mut SshSession,
    user: &str,
    host: &str,
    password: &str,
    databases: &[String],
    privilege: &str,
) -> Result<()> {
    let user = sanitize_ident(user)?;
    let host = sanitize_host(host)?;
    if password.chars().any(char::is_control) {
        return Err(Error::Invalid(
            "password must not contain control characters".into(),
        ));
    }
    let privileges = privilege_sql(privilege)?;
    let mut dbs = Vec::new();
    for db in databases {
        let db = db.trim();
        if db.is_empty() {
            continue;
        }
        let db = sanitize_ident(db)?;
        if !dbs.contains(&db) {
            dbs.push(db);
        }
    }
    let literal = sql_string(password);
    run_sql(
        session,
        &format!("CREATE USER IF NOT EXISTS '{user}'@'{host}' IDENTIFIED BY '{literal}'"),
    )
    .await?;
    run_sql(
        session,
        &format!("ALTER USER '{user}'@'{host}' IDENTIFIED BY '{literal}'"),
    )
    .await?;
    for db in &dbs {
        run_sql(
            session,
            &format!("GRANT {privileges} ON `{db}`.* TO '{user}'@'{host}'"),
        )
        .await?;
    }
    run_sql(session, "FLUSH PRIVILEGES").await
}

fn privilege_sql(privilege: &str) -> Result<&'static str> {
    match privilege {
        "read" => Ok("SELECT, SHOW VIEW, EXECUTE"),
        "readwrite" => Ok(
            "SELECT, INSERT, UPDATE, DELETE, CREATE, DROP, ALTER, INDEX, CREATE TEMPORARY TABLES, LOCK TABLES, SHOW VIEW, EXECUTE",
        ),
        "all" => Ok("ALL PRIVILEGES"),
        _ => Err(Error::Invalid("invalid MySQL privilege set".into())),
    }
}

/// Create or update a full administrative MySQL/MariaDB account.
///
/// This is intentionally limited to dedicated panel-generated accounts such
/// as the phpMyAdmin login. The generated password is stored by the GUI only
/// after the remote statement succeeds.
pub async fn create_admin_user(
    session: &mut SshSession,
    user: &str,
    host: &str,
    password: &str,
) -> Result<()> {
    let user = sanitize_ident(user)?;
    let host = sanitize_host(host)?;
    if password.chars().any(char::is_control) {
        return Err(Error::Invalid(
            "password must not contain control characters".into(),
        ));
    }
    let literal = sql_string(password);
    run_sql(
        session,
        &format!(
            "CREATE USER IF NOT EXISTS '{user}'@'{host}' IDENTIFIED BY '{literal}';
             ALTER USER '{user}'@'{host}' IDENTIFIED BY '{literal}';
             GRANT ALL PRIVILEGES ON *.* TO '{user}'@'{host}' WITH GRANT OPTION;
             FLUSH PRIVILEGES"
        ),
    )
    .await
}

pub async fn grant_all(session: &mut SshSession, user: &str, host: &str, db: &str) -> Result<()> {
    let user = sanitize_ident(user)?;
    let host = sanitize_host(host)?;
    let db = sanitize_ident(db)?;
    let sql = format!("GRANT ALL PRIVILEGES ON `{db}`.* TO '{user}'@'{host}'; FLUSH PRIVILEGES");
    run_sql(session, &sql).await
}

/// Run one SQL statement. The statement is shell-quoted as a single word, so
/// quotes/`$`/backticks inside it cannot reach the remote shell.
/// Run SQL through the `mysql` client. The statement is fed on stdin, never
/// on the command line: `sudo` logs command lines to the server's auth log
/// and `ps` exposes them, and these statements can contain passwords.
async fn run_sql(session: &mut SshSession, sql: &str) -> Result<()> {
    let script = format!("{};\n", sql.trim_end().trim_end_matches(';'));
    SshSession::expect_ok(
        session.sudo_with_input("mysql", script.as_bytes()).await?,
        "mysql",
    )
    .map(|_| ())
}

/// Escape a value for a MySQL single-quoted string literal.
fn sql_string(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "''")
}

fn sanitize_ident(s: &str) -> Result<String> {
    if s.is_empty()
        || !s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        return Err(Error::Invalid(format!("invalid identifier: {s}")));
    }
    Ok(s.to_string())
}

fn sanitize_host(s: &str) -> Result<String> {
    if s.is_empty()
        || !s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '%' | '.' | '_' | '-' | ':'))
    {
        return Err(Error::Invalid(format!("invalid host: {s}")));
    }
    Ok(s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sql_string_escapes_quotes_and_backslashes() {
        assert_eq!(sql_string("pa'ss"), "pa''ss");
        assert_eq!(sql_string(r"pa\ss"), r"pa\\ss");
    }

    #[test]
    fn privilege_sets_are_allowlisted() {
        assert_eq!(privilege_sql("read").unwrap(), "SELECT, SHOW VIEW, EXECUTE");
        assert!(privilege_sql("all").unwrap().contains("ALL PRIVILEGES"));
        assert!(privilege_sql("drop everything").is_err());
    }

    #[test]
    fn charset_is_validated() {
        assert!(is_safe_token("utf8mb4"));
        assert!(!is_safe_token("utf8mb4; DROP DATABASE x"));
    }
}
