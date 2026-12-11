use crate::error::{Error, Result};
use crate::model::{ConfigBackup, Host, LogEntry, ServiceCredential, Site};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Portable SQLite store. The RemotePanel equivalent is the Core Data store
/// `CocoaAppCD.storedata` (model `serverControlPanel`). We use a plain SQLite
/// file so the data is readable from any platform.
pub struct Store {
    conn: Connection,
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS hosts (
    key                     TEXT PRIMARY KEY,
    name                    TEXT NOT NULL,
    hostname                TEXT NOT NULL,
    port                    INTEGER NOT NULL DEFAULT 22,
    username                TEXT NOT NULL,
    password                TEXT NOT NULL DEFAULT '',
    authentication          TEXT NOT NULL DEFAULT 'password',
    private_key             TEXT NOT NULL DEFAULT '',
    key_password            TEXT NOT NULL DEFAULT '',
    sudo_password           TEXT NOT NULL DEFAULT '',
    status                  TEXT NOT NULL DEFAULT 'unknown',
    operating_system        TEXT NOT NULL DEFAULT '',
    operating_system_key    TEXT NOT NULL DEFAULT '',
    operating_system_version TEXT NOT NULL DEFAULT '',
    operating_system_arch   TEXT NOT NULL DEFAULT '',
    configured_services     TEXT NOT NULL DEFAULT '',
    settings                TEXT NOT NULL DEFAULT '{}'
);

CREATE TABLE IF NOT EXISTS logs (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    date        INTEGER NOT NULL,
    server_key  TEXT NOT NULL,
    command     TEXT NOT NULL,
    response    TEXT NOT NULL,
    cache       INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS config_backups (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    content     TEXT NOT NULL,
    timestamp   TEXT NOT NULL,
    file        TEXT NOT NULL,
    service     TEXT NOT NULL,
    server_key  TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS service_credentials (
    host_key     TEXT NOT NULL,
    service      TEXT NOT NULL,
    username     TEXT NOT NULL,
    db_host      TEXT NOT NULL DEFAULT '',
    label        TEXT NOT NULL,
    password     TEXT NOT NULL,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (host_key, service, username, db_host)
);

CREATE TABLE IF NOT EXISTS sites (
    key          TEXT PRIMARY KEY,
    host_key     TEXT NOT NULL,
    domain       TEXT NOT NULL,
    directory    TEXT NOT NULL,
    kind         TEXT NOT NULL,
    web_server   TEXT NOT NULL,
    ssl_mode     TEXT NOT NULL,
    email        TEXT NOT NULL DEFAULT '',
    php_version  TEXT NOT NULL DEFAULT '',
    node_port    INTEGER NOT NULL DEFAULT 3000,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL
);
"#;

/// Audit-log rows older than this are pruned when the store is opened.
const LOG_RETENTION_SECS: i64 = 90 * 24 * 60 * 60;
/// Upper bound on audit-log rows kept.
const LOG_MAX_ROWS: usize = 100_000;
/// Config snapshots kept per (server, file).
const BACKUPS_PER_FILE: usize = 20;

const INDEXES: &str = r#"
CREATE INDEX IF NOT EXISTS idx_logs_server_date
    ON logs(server_key, date DESC);
CREATE INDEX IF NOT EXISTS idx_logs_date
    ON logs(date DESC);
CREATE INDEX IF NOT EXISTS idx_backups_server_service
    ON config_backups(server_key, service, timestamp DESC);
CREATE INDEX IF NOT EXISTS idx_sites_host_domain
    ON sites(host_key, domain);
CREATE INDEX IF NOT EXISTS idx_service_credentials_host
    ON service_credentials(host_key, service);
"#;

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            if !parent.exists() {
                std::fs::create_dir_all(parent)?;
                secure_dir(parent)?;
            } else if parent == Self::data_dir() {
                // Only tighten the application's own data directory; never
                // chmod a shared directory such as /tmp when GOPANEL_DB points
                // at a custom location.
                secure_dir(parent)?;
            }
        }
        let conn = Connection::open(path)?;
        // Set before any schema work so a concurrently running CLI/GUI does
        // not fail with "database is locked".
        conn.busy_timeout(Duration::from_secs(5))?;
        // WAL lets the CLI and GUI read and write at the same time. Best
        // effort: some filesystems (network shares) do not support it.
        let _ = conn.query_row("PRAGMA journal_mode=WAL", [], |row| row.get::<_, String>(0));
        init_schema(&conn)?;
        secure_file(path)?;
        secure_sqlite_sidecars(path);
        let store = Store { conn };
        // Keep the audit log and config history bounded.
        let _ = store.prune_history(LOG_RETENTION_SECS, LOG_MAX_ROWS, BACKUPS_PER_FILE);
        Ok(store)
    }

    /// Delete audit-log rows older than `max_age_secs` or beyond the newest
    /// `max_rows`, and keep only the newest `backups_per_file` config
    /// snapshots per (server, file). Returns the number of rows removed.
    pub fn prune_history(
        &self,
        max_age_secs: i64,
        max_rows: usize,
        backups_per_file: usize,
    ) -> Result<usize> {
        let cutoff = chrono::Utc::now().timestamp() - max_age_secs;
        let mut removed = self
            .conn
            .execute("DELETE FROM logs WHERE date < ?1", params![cutoff])?;
        removed += self.conn.execute(
            "DELETE FROM logs WHERE id NOT IN
                (SELECT id FROM logs ORDER BY id DESC LIMIT ?1)",
            params![max_rows as i64],
        )?;
        removed += self.conn.execute(
            "DELETE FROM config_backups WHERE id IN (
                SELECT id FROM (
                    SELECT id, ROW_NUMBER() OVER (
                        PARTITION BY server_key, file ORDER BY id DESC
                    ) AS rn
                    FROM config_backups
                ) WHERE rn > ?1
            )",
            params![backups_per_file as i64],
        )?;
        Ok(removed)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        init_schema(&conn)?;
        Ok(Store { conn })
    }

    /// Default on-disk location, per-OS (portable).
    pub fn default_path() -> PathBuf {
        Self::migrate_legacy_data();
        Self::data_dir().join("remotepanel.sqlite")
    }

    /// Per-OS application data directory.
    pub fn data_dir() -> PathBuf {
        if let Some(dirs) = directories::ProjectDirs::from("io", "remotepanel", "RemotePanel") {
            dirs.data_local_dir().to_path_buf()
        } else {
            PathBuf::from(".remotepanel")
        }
    }

    fn legacy_data_dir() -> Option<PathBuf> {
        directories::ProjectDirs::from("io", "gopanel", "gopanel-rs")
            .map(|dirs| dirs.data_local_dir().to_path_buf())
    }

    /// Copy an existing database and pinned host keys to the RemotePanel
    /// location the first time the renamed application starts.
    fn migrate_legacy_data() {
        let new_dir = Self::data_dir();
        let new_db = new_dir.join("remotepanel.sqlite");
        if new_db.exists() {
            return;
        }
        let Some(old_dir) = Self::legacy_data_dir() else {
            return;
        };
        let old_db = old_dir.join("gopanel.sqlite");
        if !old_db.exists() {
            return;
        }
        if std::fs::create_dir_all(&new_dir).is_err() {
            return;
        }
        let _ = secure_dir(&new_dir);
        if std::fs::copy(&old_db, &new_db).is_ok() {
            let _ = secure_file(&new_db);
        }
        let old_hosts = old_dir.join("known_hosts");
        let new_hosts = new_dir.join("known_hosts");
        if old_hosts.exists() && std::fs::copy(old_hosts, &new_hosts).is_ok() {
            let _ = secure_file(&new_hosts);
        }
    }

    /// TOFU known-hosts file. Lives next to the database so a custom
    /// `GOPANEL_DB` keeps its host-key pins with it.
    pub fn known_hosts_path() -> PathBuf {
        if let Some(db) = std::env::var("REMOTEPANEL_DB")
            .ok()
            .or_else(|| std::env::var("GOPANEL_DB").ok())
        {
            let path = PathBuf::from(db);
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                return parent.join("known_hosts");
            }
        }
        Self::data_dir().join("known_hosts")
    }

    // ---- hosts -----------------------------------------------------------

    pub fn upsert_host(&self, host: &Host) -> Result<()> {
        upsert_host_conn(&self.conn, host)
    }

    /// Import hosts atomically: either every host is stored or none is.
    pub fn import_hosts(&self, hosts: &[Host]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for host in hosts {
            upsert_host_conn(&tx, host)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn list_hosts(&self) -> Result<Vec<Host>> {
        let mut stmt = self.conn.prepare(
            "SELECT key,name,hostname,port,username,password,authentication,private_key,
                    key_password,sudo_password,status,operating_system,operating_system_key,
                    operating_system_version,operating_system_arch,configured_services,settings
             FROM hosts ORDER BY name",
        )?;
        let rows = stmt.query_map([], row_to_host)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn get_host(&self, key: &str) -> Result<Option<Host>> {
        let mut stmt = self.conn.prepare(
            "SELECT key,name,hostname,port,username,password,authentication,private_key,
                    key_password,sudo_password,status,operating_system,operating_system_key,
                    operating_system_version,operating_system_arch,configured_services,settings
             FROM hosts WHERE key=?1",
        )?;
        let host = stmt.query_row([key], row_to_host).optional()?;
        Ok(host)
    }

    pub fn delete_host(&self, key: &str) -> Result<bool> {
        let tx = self.conn.unchecked_transaction()?;
        let n = tx.execute("DELETE FROM hosts WHERE key=?1", [key])?;
        tx.execute("DELETE FROM logs WHERE server_key=?1", [key])?;
        tx.execute("DELETE FROM config_backups WHERE server_key=?1", [key])?;
        tx.execute("DELETE FROM sites WHERE host_key=?1", [key])?;
        tx.execute("DELETE FROM service_credentials WHERE host_key=?1", [key])?;
        tx.commit()?;
        Ok(n > 0)
    }

    // ---- service credentials --------------------------------------------

    pub fn upsert_credential(&self, credential: &ServiceCredential) -> Result<()> {
        self.conn.execute(
            "INSERT INTO service_credentials
                (host_key,service,username,db_host,label,password,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(host_key,service,username,db_host) DO UPDATE SET
                label=excluded.label,
                password=excluded.password,
                updated_at=excluded.updated_at",
            params![
                credential.host_key,
                credential.service,
                credential.username,
                credential.db_host,
                credential.label,
                credential.password,
                credential.created_at,
                credential.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_credentials(
        &self,
        host_key: &str,
        service: &str,
    ) -> Result<Vec<ServiceCredential>> {
        let mut stmt = self.conn.prepare(
            "SELECT host_key,service,label,username,password,db_host,created_at,updated_at
             FROM service_credentials WHERE host_key=?1 AND service=?2
             ORDER BY username COLLATE NOCASE",
        )?;
        let rows = stmt.query_map(params![host_key, service], row_to_credential)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn delete_credential(
        &self,
        host_key: &str,
        service: &str,
        username: &str,
        db_host: &str,
    ) -> Result<bool> {
        Ok(self.conn.execute(
            "DELETE FROM service_credentials
             WHERE host_key=?1 AND service=?2 AND username=?3 AND db_host=?4",
            params![host_key, service, username, db_host],
        )? > 0)
    }

    // ---- sites -----------------------------------------------------------

    pub fn upsert_site(&self, site: &Site) -> Result<()> {
        self.conn.execute(
            "INSERT INTO sites
                (key,host_key,domain,directory,kind,web_server,ssl_mode,email,php_version,node_port,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
             ON CONFLICT(key) DO UPDATE SET
                host_key=excluded.host_key,
                domain=excluded.domain,
                directory=excluded.directory,
                kind=excluded.kind,
                web_server=excluded.web_server,
                ssl_mode=excluded.ssl_mode,
                email=excluded.email,
                php_version=excluded.php_version,
                node_port=excluded.node_port,
                updated_at=excluded.updated_at",
            params![
                site.key,
                site.host_key,
                site.domain,
                site.directory,
                site.kind,
                site.web_server,
                site.ssl_mode,
                site.email,
                site.php_version,
                site.node_port,
                site.created_at,
                site.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_sites(&self) -> Result<Vec<Site>> {
        let mut stmt = self.conn.prepare(
            "SELECT key,host_key,domain,directory,kind,web_server,ssl_mode,email,php_version,node_port,created_at,updated_at
             FROM sites ORDER BY domain",
        )?;
        let rows = stmt.query_map([], row_to_site)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_sites_for_host(&self, host_key: &str) -> Result<Vec<Site>> {
        let mut stmt = self.conn.prepare(
            "SELECT key,host_key,domain,directory,kind,web_server,ssl_mode,email,php_version,node_port,created_at,updated_at
             FROM sites WHERE host_key=?1 ORDER BY domain",
        )?;
        let rows = stmt.query_map([host_key], row_to_site)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_site(&self, key: &str) -> Result<Option<Site>> {
        let mut stmt = self.conn.prepare(
            "SELECT key,host_key,domain,directory,kind,web_server,ssl_mode,email,php_version,node_port,created_at,updated_at
             FROM sites WHERE key=?1",
        )?;
        Ok(stmt.query_row([key], row_to_site).optional()?)
    }

    pub fn delete_site(&self, key: &str) -> Result<bool> {
        Ok(self.conn.execute("DELETE FROM sites WHERE key=?1", [key])? > 0)
    }

    // ---- logs ------------------------------------------------------------

    pub fn insert_log(&self, log: &LogEntry) -> Result<()> {
        self.conn.execute(
            "INSERT INTO logs (date,server_key,command,response,cache) VALUES (?1,?2,?3,?4,?5)",
            params![
                log.date,
                log.server_key,
                log.command,
                log.response,
                log.cache as i64
            ],
        )?;
        Ok(())
    }

    pub fn recent_logs(&self, server_key: &str, limit: usize) -> Result<Vec<LogEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT date,server_key,command,response,cache FROM logs
             WHERE server_key=?1 ORDER BY date DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![server_key, limit as i64], |r| {
            Ok(LogEntry {
                date: r.get(0)?,
                server_key: r.get(1)?,
                command: r.get(2)?,
                response: r.get(3)?,
                cache: r.get::<_, i64>(4)? != 0,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn recent_logs_all(&self, limit: usize) -> Result<Vec<LogEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT date,server_key,command,response,cache FROM logs
             ORDER BY date DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok(LogEntry {
                date: r.get(0)?,
                server_key: r.get(1)?,
                command: r.get(2)?,
                response: r.get(3)?,
                cache: r.get::<_, i64>(4)? != 0,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Delete audit logs for a single server, or all servers when `server_key` is `None`.
    pub fn delete_logs(&self, server_key: Option<&str>) -> Result<usize> {
        let removed = match server_key {
            Some(key) => self
                .conn
                .execute("DELETE FROM logs WHERE server_key=?1", params![key])?,
            None => self.conn.execute("DELETE FROM logs", [])?,
        };
        Ok(removed)
    }

    // ---- config backups --------------------------------------------------

    pub fn insert_config_backup(&self, b: &ConfigBackup) -> Result<()> {
        self.conn.execute(
            "INSERT INTO config_backups (content,timestamp,file,service,server_key)
             VALUES (?1,?2,?3,?4,?5)",
            params![b.content, b.timestamp, b.file, b.service, b.server_key],
        )?;
        Ok(())
    }

    pub fn config_backups(&self, server_key: &str, service: &str) -> Result<Vec<ConfigBackup>> {
        let mut stmt = self.conn.prepare(
            "SELECT content,timestamp,file,service,server_key FROM config_backups
             WHERE server_key=?1 AND service=?2 ORDER BY timestamp DESC",
        )?;
        let rows = stmt.query_map(params![server_key, service], |r| {
            Ok(ConfigBackup {
                content: r.get(0)?,
                timestamp: r.get(1)?,
                file: r.get(2)?,
                service: r.get(3)?,
                server_key: r.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

fn init_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch(SCHEMA)?;
    // Migrations for databases created before these columns existed.
    ensure_column(conn, "hosts", "sudo_password", "TEXT NOT NULL DEFAULT ''")?;
    conn.execute_batch(INDEXES)?;
    Ok(())
}

fn ensure_column(conn: &Connection, table: &str, column: &str, decl: &str) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let name: String = row.get(1)?;
        if name == column {
            return Ok(());
        }
    }
    conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {decl}"))?;
    Ok(())
}

fn upsert_host_conn(conn: &Connection, host: &Host) -> Result<()> {
    crate::model::validate_destination(host)?;
    if host.port == 0 {
        return Err(Error::Invalid(format!(
            "invalid port for host '{}'",
            host.name
        )));
    }
    conn.execute(
        r#"INSERT INTO hosts (key,name,hostname,port,username,password,authentication,
                private_key,key_password,sudo_password,status,operating_system,operating_system_key,
                operating_system_version,operating_system_arch,configured_services,settings)
           VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)
           ON CONFLICT(key) DO UPDATE SET
                name=excluded.name, hostname=excluded.hostname, port=excluded.port,
                username=excluded.username, password=excluded.password,
                authentication=excluded.authentication, private_key=excluded.private_key,
                key_password=excluded.key_password, sudo_password=excluded.sudo_password,
                status=excluded.status,
                operating_system=excluded.operating_system,
                operating_system_key=excluded.operating_system_key,
                operating_system_version=excluded.operating_system_version,
                operating_system_arch=excluded.operating_system_arch,
                configured_services=excluded.configured_services,
                settings=excluded.settings"#,
        params![
            host.key,
            host.name,
            host.hostname,
            host.port,
            host.username,
            host.password,
            host.authentication,
            host.private_key,
            host.key_password,
            host.sudo_password,
            host.status,
            host.operating_system,
            host.operating_system_key,
            host.operating_system_version,
            host.operating_system_arch,
            host.configured_services,
            host.settings.to_string(),
        ],
    )?;
    Ok(())
}

fn row_to_credential(row: &rusqlite::Row<'_>) -> rusqlite::Result<ServiceCredential> {
    Ok(ServiceCredential {
        host_key: row.get(0)?,
        service: row.get(1)?,
        label: row.get(2)?,
        username: row.get(3)?,
        password: row.get(4)?,
        db_host: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
    })
}

fn row_to_site(r: &rusqlite::Row<'_>) -> rusqlite::Result<Site> {
    Ok(Site {
        key: r.get(0)?,
        host_key: r.get(1)?,
        domain: r.get(2)?,
        directory: r.get(3)?,
        kind: r.get(4)?,
        web_server: r.get(5)?,
        ssl_mode: r.get(6)?,
        email: r.get(7)?,
        php_version: r.get(8)?,
        node_port: r.get(9)?,
        created_at: r.get(10)?,
        updated_at: r.get(11)?,
    })
}

fn row_to_host(r: &rusqlite::Row<'_>) -> rusqlite::Result<Host> {
    let settings: String = r.get(16)?;
    Ok(Host {
        key: r.get(0)?,
        name: r.get(1)?,
        hostname: r.get(2)?,
        port: r.get(3)?,
        username: r.get(4)?,
        password: r.get(5)?,
        authentication: r.get(6)?,
        private_key: r.get(7)?,
        key_password: r.get(8)?,
        sudo_password: r.get(9)?,
        status: r.get(10)?,
        operating_system: r.get(11)?,
        operating_system_key: r.get(12)?,
        operating_system_version: r.get(13)?,
        operating_system_arch: r.get(14)?,
        configured_services: r.get(15)?,
        settings: serde_json::from_str(&settings).unwrap_or_else(|_| serde_json::json!({})),
    })
}

#[cfg(unix)]
pub(crate) fn secure_file(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
pub(crate) fn secure_file(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Tighten permissions on SQLite WAL/SHM sidecar files if present so recent
/// credential writes are not left world-readable on custom DB paths.
fn secure_sqlite_sidecars(path: &Path) {
    for suffix in ["-wal", "-shm"] {
        let mut raw = path.as_os_str().to_os_string();
        raw.push(suffix);
        let sidecar = PathBuf::from(raw);
        if sidecar.exists() {
            let _ = secure_file(&sidecar);
        }
    }
}

#[cfg(unix)]
pub(crate) fn secure_dir(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
pub(crate) fn secure_dir(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_roundtrip() {
        let store = Store::open_in_memory().unwrap();
        let mut h = Host::new("web1", "192.0.2.10", "root");
        h.port = 2222;
        h.configured_services = "apache,mysql".into();
        h.sudo_password = "s3cret".into();
        store.upsert_host(&h).unwrap();

        let got = store.get_host(&h.key).unwrap().unwrap();
        assert_eq!(got, h);
        assert_eq!(got.services(), vec!["apache", "mysql"]);
        assert_eq!(got.sudo_password, "s3cret");

        h.hostname = "web1.example.com".into();
        store.upsert_host(&h).unwrap();
        assert_eq!(store.list_hosts().unwrap().len(), 1);
        assert_eq!(
            store.get_host(&h.key).unwrap().unwrap().hostname,
            "web1.example.com"
        );

        assert!(store.delete_host(&h.key).unwrap());
        assert!(store.get_host(&h.key).unwrap().is_none());
    }

    #[test]
    fn import_is_atomic_and_replaces_by_key() {
        let store = Store::open_in_memory().unwrap();
        let a = Host::new("a", "192.0.2.1", "root");
        let b = Host::new("b", "192.0.2.2", "root");
        store.import_hosts(&[a.clone(), b.clone()]).unwrap();
        assert_eq!(store.list_hosts().unwrap().len(), 2);

        let mut a2 = a.clone();
        a2.name = "a-renamed".into();
        store.import_hosts(&[a2]).unwrap();
        assert_eq!(store.get_host(&a.key).unwrap().unwrap().name, "a-renamed");
        assert_eq!(store.list_hosts().unwrap().len(), 2);
    }

    #[test]
    fn sites_roundtrip_and_cascade_on_host_delete() {
        let store = Store::open_in_memory().unwrap();
        let host = Host::new("web", "192.0.2.1", "root");
        store.upsert_host(&host).unwrap();
        let site = Site {
            key: Site::key(&host.key, "example.com"),
            host_key: host.key.clone(),
            domain: "example.com".into(),
            directory: "/var/www/example.com".into(),
            kind: "static".into(),
            web_server: "nginx".into(),
            ssl_mode: "self-signed".into(),
            email: String::new(),
            php_version: String::new(),
            node_port: 3000,
            created_at: 1,
            updated_at: 1,
        };
        store.upsert_site(&site).unwrap();
        assert_eq!(
            store.list_sites_for_host(&host.key).unwrap()[0].domain,
            "example.com"
        );
        assert_eq!(store.get_site(&site.key).unwrap().unwrap(), site);
        assert!(store.delete_site(&site.key).unwrap());
        assert!(store.list_sites().unwrap().is_empty());

        store.upsert_site(&site).unwrap();
        assert!(store.delete_host(&host.key).unwrap());
        assert!(store.list_sites_for_host(&host.key).unwrap().is_empty());
    }

    #[test]
    fn service_credentials_roundtrip_and_update() {
        let store = Store::open_in_memory().unwrap();
        let mut credential = ServiceCredential::new(
            "host-1",
            "phpmyadmin",
            "phpMyAdmin login",
            "remotepanel_pma",
            "first-password",
            "localhost",
        );
        store.upsert_credential(&credential).unwrap();
        let rows = store.list_credentials("host-1", "phpmyadmin").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].password, "first-password");

        credential.password = "second-password".into();
        credential.updated_at += 1;
        store.upsert_credential(&credential).unwrap();
        let rows = store.list_credentials("host-1", "phpmyadmin").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].password, "second-password");
        assert!(
            store
                .delete_credential("host-1", "phpmyadmin", "remotepanel_pma", "localhost")
                .unwrap()
        );
        assert!(
            store
                .list_credentials("host-1", "phpmyadmin")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn logs_and_backups_roundtrip() {
        let store = Store::open_in_memory().unwrap();
        let h = Host::new("web", "192.0.2.1", "root");
        store.upsert_host(&h).unwrap();
        store
            .insert_log(&LogEntry {
                date: 1_700_000_000,
                server_key: h.key.clone(),
                command: "echo ok".into(),
                response: "ok".into(),
                cache: false,
            })
            .unwrap();
        assert_eq!(store.recent_logs(&h.key, 10).unwrap().len(), 1);
        assert_eq!(store.recent_logs_all(10).unwrap()[0].command, "echo ok");

        store
            .insert_config_backup(&ConfigBackup {
                content: "old".into(),
                timestamp: "2026-01-01T00:00:00Z".into(),
                file: "/etc/nginx/sites-available/a".into(),
                service: "nginx".into(),
                server_key: h.key.clone(),
            })
            .unwrap();
        assert_eq!(
            store.config_backups(&h.key, "nginx").unwrap()[0].content,
            "old"
        );

        // Deleting a host removes its history.
        assert!(store.delete_host(&h.key).unwrap());
        assert!(store.recent_logs(&h.key, 10).unwrap().is_empty());
        assert!(store.config_backups(&h.key, "nginx").unwrap().is_empty());
    }

    #[test]
    fn prune_history_bounds_logs_and_backups() {
        let store = Store::open_in_memory().unwrap();
        let now = chrono::Utc::now().timestamp();
        for i in 0..10 {
            store
                .insert_log(&LogEntry {
                    date: now - i,
                    server_key: "h".into(),
                    command: format!("cmd {i}"),
                    response: String::new(),
                    cache: false,
                })
                .unwrap();
        }
        store
            .insert_log(&LogEntry {
                date: now - 1_000_000,
                server_key: "h".into(),
                command: "old".into(),
                response: String::new(),
                cache: false,
            })
            .unwrap();
        for i in 0..5 {
            store
                .insert_config_backup(&ConfigBackup {
                    content: format!("v{i}"),
                    timestamp: format!("2026-01-0{}T00:00:00Z", i + 1),
                    file: "/etc/x".into(),
                    service: "nginx".into(),
                    server_key: "h".into(),
                })
                .unwrap();
        }
        store.prune_history(1000, 5, 2).unwrap();
        let logs = store.recent_logs_all(100).unwrap();
        assert_eq!(logs.len(), 5);
        assert!(logs.iter().all(|log| log.command != "old"));
        let backups = store.config_backups("h", "nginx").unwrap();
        assert_eq!(backups.len(), 2);
        assert_eq!(backups[0].content, "v4");
    }

    #[cfg(unix)]
    #[test]
    fn database_permissions_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("gopanel-store-{}", crate::exec::random_suffix()));
        let path = dir.join("gopanel.sqlite");
        let store = Store::open(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let dmode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(dmode, 0o700);
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_option_like_destinations() {
        let store = Store::open_in_memory().unwrap();
        let host = Host::new("evil", "-oProxyCommand=touch /tmp/x", "root");
        assert!(store.upsert_host(&host).is_err());
        let host = Host::new("evil", "example.com", "-oProxyCommand=id");
        assert!(store.upsert_host(&host).is_err());
        let host = Host::new("ok", "example.com", "deploy");
        assert!(store.upsert_host(&host).is_ok());
    }

    #[test]
    fn debug_redacts_secrets() {
        let mut h = Host::new("s", "host", "root");
        h.password = "pw".into();
        h.private_key = "PEM".into();
        h.sudo_password = "sudo-secret".into();
        let text = format!("{h:?}");
        assert!(!text.contains("pw"));
        assert!(!text.contains("PEM"));
        assert!(!text.contains("sudo-secret"));
        assert!(text.contains("***"));
    }
}
