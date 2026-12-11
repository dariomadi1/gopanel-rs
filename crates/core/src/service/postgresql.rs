//! PostgreSQL management (the original panel's `PostgreSqlDbManager`,
//! `PostgreSqlUsersManager`). Commands run as the `postgres` OS user via
//! `sudo -u postgres`, matching the original panel's `sudo -S -u postgres psql` pattern.

use crate::error::{Error, Result};
use crate::exec::sh_quote;
use crate::service::is_safe_token;
use crate::ssh::SshSession;

/// Run SQL as the `postgres` user. The SQL travels on stdin rather than in a
/// `-c` argument so role passwords never appear in `sudo` logs or `ps`.
async fn psql(session: &mut SshSession, sql: &str, db: Option<&str>) -> Result<String> {
    // `cd /` avoids "could not change directory" warnings when the caller's
    // working directory is not readable by `postgres`.
    let mut inner = String::from("cd / && psql -X -q -A -t -P pager=off -v ON_ERROR_STOP=1");
    if let Some(db) = db {
        if !is_safe_token(db) {
            return Err(Error::Invalid(format!("invalid database name: {db}")));
        }
        inner.push_str(&format!(" -d {}", sh_quote(db)));
    }
    let script = format!("{};\n", sql.trim_end().trim_end_matches(';'));
    let out = session
        .sudo_with_input_as(Some("postgres"), &inner, script.as_bytes())
        .await?;
    SshSession::expect_ok(out, "psql").map(|o| o.stdout)
}

pub async fn list_databases(session: &mut SshSession) -> Result<Vec<String>> {
    let sql = "SELECT datname FROM pg_database WHERE NOT datistemplate ORDER BY datname";
    Ok(psql(session, sql, None)
        .await?
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect())
}

pub async fn list_roles(session: &mut SshSession) -> Result<Vec<String>> {
    let sql = "SELECT rolname FROM pg_roles WHERE rolname NOT LIKE 'pg\\_%' ORDER BY rolname";
    Ok(psql(session, sql, None)
        .await?
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect())
}

pub async fn create_database(
    session: &mut SshSession,
    name: &str,
    owner: Option<&str>,
) -> Result<()> {
    if !is_safe_token(name) {
        return Err(Error::Invalid(format!("invalid database name: {name}")));
    }
    let mut sql = format!("CREATE DATABASE \"{name}\"");
    if let Some(o) = owner {
        if !is_safe_token(o) {
            return Err(Error::Invalid(format!("invalid role name: {o}")));
        }
        sql.push_str(&format!(" OWNER \"{o}\""));
    }
    psql(session, &sql, None).await.map(|_| ())
}

pub async fn drop_database(session: &mut SshSession, name: &str) -> Result<()> {
    if !is_safe_token(name) {
        return Err(Error::Invalid(format!("invalid database name: {name}")));
    }
    psql(session, &format!("DROP DATABASE \"{name}\""), None)
        .await
        .map(|_| ())
}

pub async fn create_role(session: &mut SshSession, name: &str, password: &str) -> Result<()> {
    if !is_safe_token(name) {
        return Err(Error::Invalid(format!("invalid role name: {name}")));
    }
    if password.chars().any(char::is_control) {
        return Err(Error::Invalid(
            "password must not contain control characters".into(),
        ));
    }
    let sql = format!(
        "CREATE ROLE \"{name}\" LOGIN PASSWORD '{}'",
        password.replace('\'', "''")
    );
    psql(session, &sql, None).await.map(|_| ())
}

/// Create (or update) a login role and grant connect/schema/table privileges
/// on one or more databases.
pub async fn create_role_with_grants(
    session: &mut SshSession,
    role: &str,
    password: &str,
    databases: &[String],
    privilege: &str,
) -> Result<()> {
    if !is_safe_token(role) {
        return Err(Error::Invalid(format!("invalid role name: {role}")));
    }
    if password.chars().any(char::is_control) {
        return Err(Error::Invalid(
            "password must not contain control characters".into(),
        ));
    }
    let (database_grant, schema_grant) = privilege_sql(privilege)?;
    let password = password.replace('\'', "''");
    // Use a random dollar-quote tag so a password containing `$$` cannot
    // terminate the PL/pgSQL block and inject SQL.
    let tag = format!("$rp_{}$", crate::exec::random_suffix());
    let create = format!(
        "DO {tag} BEGIN \
           IF EXISTS (SELECT FROM pg_roles WHERE rolname = '{role}') THEN \
             ALTER ROLE \"{role}\" LOGIN PASSWORD '{password}'; \
           ELSE \
             CREATE ROLE \"{role}\" LOGIN PASSWORD '{password}'; \
           END IF; \
         END {tag};"
    );
    psql(session, &create, None).await?;

    let mut dbs = Vec::new();
    for db in databases {
        let db = db.trim();
        if db.is_empty() {
            continue;
        }
        if !is_safe_token(db) {
            return Err(Error::Invalid(format!("invalid database name: {db}")));
        }
        if !dbs.iter().any(|existing| existing == db) {
            dbs.push(db.to_string());
        }
    }
    for db in &dbs {
        psql(
            session,
            &format!("GRANT CONNECT ON DATABASE \"{db}\" TO \"{role}\"",),
            None,
        )
        .await?;
        psql(
            session,
            &format!("GRANT {database_grant} ON DATABASE \"{db}\" TO \"{role}\"",),
            None,
        )
        .await?;
        let schema = schema_grant.replace("{role}", role);
        psql(session, &schema, Some(db)).await?;
    }
    Ok(())
}

fn privilege_sql(privilege: &str) -> Result<(&'static str, &'static str)> {
    match privilege {
        "read" => Ok((
            "CONNECT",
            "GRANT USAGE ON SCHEMA public TO \"{role}\";              GRANT SELECT ON ALL TABLES IN SCHEMA public TO \"{role}\";              GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO \"{role}\";              ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT SELECT ON TABLES TO \"{role}\";              ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT USAGE, SELECT ON SEQUENCES TO \"{role}\"",
        )),
        "readwrite" => Ok((
            "CONNECT",
            "GRANT USAGE ON SCHEMA public TO \"{role}\";              GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO \"{role}\";              GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO \"{role}\";              ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO \"{role}\";              ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT USAGE, SELECT ON SEQUENCES TO \"{role}\"",
        )),
        "all" => Ok((
            "ALL PRIVILEGES",
            "GRANT ALL ON SCHEMA public TO \"{role}\";              GRANT ALL ON ALL TABLES IN SCHEMA public TO \"{role}\";              GRANT ALL ON ALL SEQUENCES IN SCHEMA public TO \"{role}\";              ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT ALL ON TABLES TO \"{role}\";              ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT ALL ON SEQUENCES TO \"{role}\"",
        )),
        _ => Err(Error::Invalid("invalid PostgreSQL privilege set".into())),
    }
}

pub async fn grant_all(session: &mut SshSession, db: &str, role: &str) -> Result<()> {
    if !is_safe_token(db) || !is_safe_token(role) {
        return Err(Error::Invalid("invalid database or role".into()));
    }
    psql(
        session,
        &format!("GRANT ALL PRIVILEGES ON DATABASE \"{db}\" TO \"{role}\""),
        None,
    )
    .await
    .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privilege_sets_are_allowlisted() {
        assert_eq!(privilege_sql("read").unwrap().0, "CONNECT");
        assert!(privilege_sql("readwrite").unwrap().1.contains("INSERT"));
        assert!(privilege_sql("all").unwrap().1.contains("GRANT ALL"));
        assert!(privilege_sql("owner").is_err());
    }

    #[test]
    fn password_quotes_are_doubled() {
        assert_eq!("pa'ss".replace('\'', "''"), "pa''ss");
    }
}
