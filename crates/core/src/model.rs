use serde::{Deserialize, Serialize};
use std::fmt;

/// A website created by the Site Wizard. Stored locally so the Manage Site
/// screen can list and operate on it later.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Site {
    pub key: String,
    pub host_key: String,
    pub domain: String,
    pub directory: String,
    /// "static", "php", or "node"
    pub kind: String,
    /// "apache" or "nginx"
    pub web_server: String,
    /// "self-signed" or "letsencrypt"
    pub ssl_mode: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub php_version: String,
    #[serde(default)]
    pub node_port: u16,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Site {
    pub fn key(host_key: &str, domain: &str) -> String {
        format!("{host_key}/{domain}")
    }
}

/// A login generated for a managed service (phpMyAdmin, a database user,
/// etc.). Stored locally so the operator can retrieve it later.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceCredential {
    pub host_key: String,
    /// Stable service key such as "phpmyadmin", "mysql", "postgresql", "mongodb".
    pub service: String,
    pub label: String,
    pub username: String,
    pub password: String,
    /// Database host/login host, when applicable. Empty for web-only services.
    pub db_host: String,
    pub created_at: i64,
    pub updated_at: i64,
}

impl fmt::Debug for ServiceCredential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServiceCredential")
            .field("host_key", &self.host_key)
            .field("service", &self.service)
            .field("label", &self.label)
            .field("username", &self.username)
            .field("password", &redact(&self.password))
            .field("db_host", &self.db_host)
            .field("created_at", &self.created_at)
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

impl ServiceCredential {
    pub fn new(
        host_key: impl Into<String>,
        service: impl Into<String>,
        label: impl Into<String>,
        username: impl Into<String>,
        password: impl Into<String>,
        db_host: impl Into<String>,
    ) -> Self {
        let now = chrono::Utc::now().timestamp();
        Self {
            host_key: host_key.into(),
            service: service.into(),
            label: label.into(),
            username: username.into(),
            password: password.into(),
            db_host: db_host.into(),
            created_at: now,
            updated_at: now,
        }
    }
}

/// A managed remote server. Mirrors the original panel's `Host` entity.
///
/// `key` is the stable identifier (RemotePanel calls it `server_key`) used to link
/// logs, configuration backups, and cloud exports.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Host {
    pub key: String,
    pub name: String,
    pub hostname: String,
    pub port: u16,
    pub username: String,
    #[serde(default)]
    pub password: String,
    /// "password" or "key"
    pub authentication: String,
    /// Private key material (PEM) when `authentication == "key"`.
    #[serde(default)]
    pub private_key: String,
    #[serde(default)]
    pub key_password: String,
    /// Password used for `sudo -S`. Falls back to `password` when empty.
    #[serde(default)]
    pub sudo_password: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub operating_system: String,
    #[serde(default)]
    pub operating_system_key: String,
    #[serde(default)]
    pub operating_system_version: String,
    #[serde(default)]
    pub operating_system_arch: String,
    /// Comma-separated list of configured service ids.
    #[serde(default)]
    pub configured_services: String,
    /// Per-service settings rendered as `/etc/remotepanel.conf`.
    #[serde(default)]
    pub settings: serde_json::Value,
}

impl Host {
    pub fn new(
        name: impl Into<String>,
        hostname: impl Into<String>,
        username: impl Into<String>,
    ) -> Self {
        Host {
            key: uuid::Uuid::new_v4().to_string(),
            name: name.into(),
            hostname: hostname.into(),
            port: 22,
            username: username.into(),
            password: String::new(),
            authentication: "password".into(),
            private_key: String::new(),
            key_password: String::new(),
            sudo_password: String::new(),
            status: "unknown".into(),
            operating_system: String::new(),
            operating_system_key: String::new(),
            operating_system_version: String::new(),
            operating_system_arch: String::new(),
            configured_services: String::new(),
            settings: serde_json::json!({}),
        }
    }

    pub fn services(&self) -> Vec<String> {
        self.configured_services
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    }
}

/// Reject a hostname or username that an SSH client could parse as a
/// command-line option (leading `-`, e.g. `-oProxyCommand=…`), or that contains
/// whitespace or control characters. Used before storing a host and before
/// handing the destination to the system `ssh` binary.
pub fn validate_destination(host: &Host) -> crate::Result<()> {
    let checks = [
        ("hostname", host.hostname.as_str()),
        ("username", host.username.as_str()),
    ];
    for (what, value) in checks {
        let bad = value.trim().is_empty()
            || value.starts_with('-')
            || value.chars().any(|c| c.is_control() || c.is_whitespace())
            || (what == "hostname" && value.contains('@'));
        if bad {
            return Err(crate::Error::Invalid(format!(
                "invalid {what} for host '{}'",
                host.name
            )));
        }
    }
    Ok(())
}

/// Redacted `Debug` keeps secrets out of logs and panic messages.
impl fmt::Debug for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Host")
            .field("key", &self.key)
            .field("name", &self.name)
            .field("hostname", &self.hostname)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &redact(&self.password))
            .field("authentication", &self.authentication)
            .field("private_key", &redact(&self.private_key))
            .field("key_password", &redact(&self.key_password))
            .field("sudo_password", &redact(&self.sudo_password))
            .field("status", &self.status)
            .field("operating_system", &self.operating_system)
            .field("operating_system_key", &self.operating_system_key)
            .field("operating_system_version", &self.operating_system_version)
            .field("operating_system_arch", &self.operating_system_arch)
            .field("configured_services", &self.configured_services)
            .field("settings", &"<redacted>")
            .finish()
    }
}

fn redact(s: &str) -> &'static str {
    if s.is_empty() { "" } else { "***" }
}

/// A detected operating-system release. Mirrors the original panel's `Operating_system`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OperatingSystem {
    pub id: String,
    pub release_id: String,
    pub release_version_id: String,
    pub os_class: String,
    pub release_pretty_name: String,
    pub is_32bit: bool,
    pub name: String,
    /// `uname -m` (e.g. `x86_64`, `aarch64`).
    #[serde(default)]
    pub arch: String,
}

/// An audited remote command execution. Mirrors the original panel's `Log` entity.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LogEntry {
    pub date: i64,
    pub server_key: String,
    pub command: String,
    pub response: String,
    pub cache: bool,
}

/// A saved snapshot of a remote configuration file. Mirrors `ConfigBackup`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConfigBackup {
    pub content: String,
    pub timestamp: String,
    pub file: String,
    pub service: String,
    pub server_key: String,
}

/// The portable export/import container (`.remotepanel` file).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ExportBundle {
    pub version: u32,
    pub hosts: Vec<Host>,
}
