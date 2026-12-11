//! Client for a configurable community script catalog.
//!
//! There is no built-in upstream: the catalog source must be supplied by the
//! operator or entered in the GUI:
//!
//!   * `REMOTEPANEL_SCRIPTS_BASE=https://mirror.example` — a self-hosted mirror
//!   * `REMOTEPANEL_SCRIPTS_BASE=/path/to/catalog.json` — an offline catalog file
//!   * `--base <url-or-path>` on the CLI
//!
//! Endpoints mirror the observed wire protocol:
//!   GET  /scripts/get_scripts/   -> { "scripts": [ ... ] }
//!   POST /scripts/submit_script  -> title, content, notes, sender_*
//!   POST /scripts/thumbs         -> public_id, direction
//!   POST /scripts/update_downloads -> public_id

use crate::error::{Error, Result};
use crate::ssh::SshSession;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::time::Duration;

pub const DEFAULT_BASE: &str = "";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Script {
    #[serde(default)]
    pub public_id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub requires_root: bool,
    #[serde(default)]
    pub thumbs_ups: i64,
    #[serde(default)]
    pub thumbs_downs: i64,
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub review_status: String,
    /// Optional SHA-256 of `content` (hex, with or without a `sha256:` prefix).
    #[serde(default)]
    pub sha256: String,
}

#[derive(Debug, Serialize)]
pub struct Submission<'a> {
    pub title: &'a str,
    pub content: &'a str,
    #[serde(default)]
    pub notes: &'a str,
    pub sender_email: &'a str,
    pub sender_name: &'a str,
    #[serde(default)]
    pub os_key: &'a str,
    #[serde(default)]
    pub os_ver: &'a str,
    #[serde(default)]
    pub ws_name: &'a str,
}

/// A configured scripts endpoint: an HTTP(S) mirror or a local catalog file.
#[derive(Debug, Clone)]
pub struct ScriptsClient {
    base: String,
}

impl Default for ScriptsClient {
    fn default() -> Self {
        Self::new()
    }
}

impl ScriptsClient {
    /// Use `REMOTEPANEL_SCRIPTS_BASE` when set; otherwise no catalog is configured.
    pub fn new() -> Self {
        let base = std::env::var("REMOTEPANEL_SCRIPTS_BASE")
            .ok()
            .or_else(|| std::env::var("GOPANEL_SCRIPTS_BASE").ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| DEFAULT_BASE.to_string());
        Self { base }
    }

    pub fn with_base(base: impl Into<String>) -> Self {
        Self { base: base.into() }
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    fn is_remote(&self) -> bool {
        let b = self.base.as_str();
        b.starts_with("http://") || b.starts_with("https://")
    }

    fn local_path(&self) -> Option<&str> {
        if self.base.trim().is_empty() || self.is_remote() {
            return None;
        }
        Some(
            self.base
                .strip_prefix("file://")
                .unwrap_or(self.base.as_str()),
        )
    }

    fn require_remote(&self) -> Result<()> {
        if self.base.trim().is_empty() {
            return Err(Error::Invalid(
                "no script catalog configured; set REMOTEPANEL_SCRIPTS_BASE or enter a catalog URL"
                    .into(),
            ));
        }
        if self.is_remote() {
            self.require_secure_base()
        } else {
            Err(Error::Invalid(format!(
                "{} is a local catalog; use a remote base URL for this operation",
                self.base
            )))
        }
    }

    /// Refuse a plaintext HTTP catalog unless the operator explicitly opts in:
    /// a MITM could otherwise replace scripts that are deployed and run as root.
    fn require_secure_base(&self) -> Result<()> {
        let allowed = std::env::var_os("REMOTEPANEL_ALLOW_INSECURE_SCRIPTS").is_some()
            || std::env::var_os("GOPANEL_ALLOW_INSECURE_SCRIPTS").is_some();
        if self.base.starts_with("http://") && !allowed {
            return Err(Error::Invalid(
                "refusing an insecure http:// script catalog; use https:// or set REMOTEPANEL_ALLOW_INSECURE_SCRIPTS=1"
                    .into(),
            ));
        }
        Ok(())
    }

    fn http(&self) -> Result<reqwest::Client> {
        reqwest::Client::builder()
            .user_agent(concat!("RemotePanel/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| Error::Http(e.to_string()))
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base.trim_end_matches('/'))
    }

    /// Fetch the script catalog (remote API or local JSON file).
    pub async fn list(&self) -> Result<Vec<Script>> {
        if self.base.trim().is_empty() {
            return Err(Error::Invalid(
                "no script catalog configured; set REMOTEPANEL_SCRIPTS_BASE or enter a catalog URL"
                    .into(),
            ));
        }
        if let Some(path) = self.local_path() {
            let text = std::fs::read_to_string(path)?;
            let body: Value = serde_json::from_str(&text)?;
            return catalog_from_value(body);
        }
        self.require_secure_base()?;
        let resp = self
            .http()?
            .get(self.url("/scripts/get_scripts/"))
            .send()
            .await
            .map_err(|e| Error::Http(e.to_string()))?;
        let body: Value = check(resp)?
            .json()
            .await
            .map_err(|e| Error::Http(e.to_string()))?;
        catalog_from_value(body)
    }

    /// Submit a new script for review.
    pub async fn submit(&self, sub: &Submission<'_>) -> Result<Value> {
        self.require_remote()?;
        let resp = self
            .http()?
            .post(self.url("/scripts/submit_script"))
            .json(sub)
            .send()
            .await
            .map_err(|e| Error::Http(e.to_string()))?;
        check(resp)?
            .json()
            .await
            .map_err(|e| Error::Http(e.to_string()))
    }

    /// Vote a script up or down.
    pub async fn thumbs(&self, public_id: &str, up: bool) -> Result<Value> {
        self.require_remote()?;
        let resp = self
            .http()?
            .post(self.url("/scripts/thumbs"))
            .json(&json!({ "public_id": public_id, "thumbs_up": up }))
            .send()
            .await
            .map_err(|e| Error::Http(e.to_string()))?;
        check(resp)?
            .json()
            .await
            .map_err(|e| Error::Http(e.to_string()))
    }

    /// Increment a script's download counter.
    pub async fn update_downloads(&self, public_id: &str) -> Result<()> {
        self.require_remote()?;
        let resp = self
            .http()?
            .post(self.url("/scripts/update_downloads"))
            .json(&json!({ "public_id": public_id }))
            .send()
            .await
            .map_err(|e| Error::Http(e.to_string()))?;
        check(resp)?;
        Ok(())
    }
}

fn catalog_from_value(body: Value) -> Result<Vec<Script>> {
    let arr = body
        .get("scripts")
        .and_then(Value::as_array)
        .or_else(|| body.as_array())
        .cloned()
        .unwrap_or_default();
    serde_json::from_value(Value::Array(arr)).map_err(Into::into)
}

fn check(resp: reqwest::Response) -> Result<reqwest::Response> {
    if resp.status().is_success() {
        return Ok(resp);
    }
    let status = resp.status();
    Err(Error::Http(if status == reqwest::StatusCode::FORBIDDEN {
        "HTTP 403 Forbidden — the scripts API is behind Cloudflare and is blocking this network; \
         set REMOTEPANEL_SCRIPTS_BASE to a mirror or a local catalog file"
            .into()
    } else {
        format!("HTTP {status}")
    }))
}

/// Fetch the catalog using the default/configured base.
pub async fn list() -> Result<Vec<Script>> {
    ScriptsClient::new().list().await
}

/// Submit using the default/configured base.
pub async fn submit(sub: &Submission<'_>) -> Result<Value> {
    ScriptsClient::new().submit(sub).await
}

/// Vote using the default/configured base.
pub async fn thumbs(public_id: &str, up: bool) -> Result<Value> {
    ScriptsClient::new().thumbs(public_id, up).await
}

/// Update a download counter using the default/configured base.
pub async fn update_downloads(public_id: &str) -> Result<()> {
    ScriptsClient::new().update_downloads(public_id).await
}

/// Save a script to a remote path and optionally execute it.
pub async fn deploy(
    session: &mut SshSession,
    script: &Script,
    path: &str,
    execute: bool,
) -> Result<()> {
    if !crate::service::is_safe_path(path) {
        return Err(Error::Invalid(format!("unsafe path: {path}")));
    }
    let content = if script.content.is_empty() {
        return Err(Error::Invalid("script has no content".into()));
    } else {
        script.content.clone()
    };
    // Scripts run as root, so only explicitly approved ones are deployed. A
    // missing status is treated as "not reviewed", not as approval.
    if script.review_status != "approved" {
        let status = if script.review_status.is_empty() {
            "not reviewed"
        } else {
            script.review_status.as_str()
        };
        return Err(Error::Invalid(format!(
            "script {} is not approved (status: {status})",
            script.public_id
        )));
    }
    // Note: `sha256` arrives in the same catalog response as the content, so
    // it only detects corruption in transit; it is not proof of authenticity.
    let expected = script
        .sha256
        .trim()
        .trim_start_matches("sha256:")
        .to_ascii_lowercase();
    if !expected.is_empty() {
        let actual = sha256_hex(&content);
        if expected != actual {
            return Err(Error::Invalid(format!(
                "checksum mismatch for script {} (expected {expected}, got {actual})",
                script.public_id
            )));
        }
    }
    let path = path.trim();
    // Root-owned: the script may be executed with sudo, so it must not stay
    // writable by the (unprivileged) SSH user.
    session
        .write_file_root(path, content.as_bytes(), 0o755)
        .await?;
    if execute {
        let quoted = crate::exec::sh_quote(path);
        let cmd = if script.requires_root {
            session.sudo(&quoted).await?
        } else {
            session.exec(&quoted).await?
        };
        SshSession::expect_ok(cmd, "execute script")?;
    }
    Ok(())
}

fn sha256_hex(content: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    format!("{:x}", hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_known_vector() {
        assert_eq!(
            sha256_hex("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn parses_wrapped_and_bare_catalogs() {
        let wrapped: Value =
            serde_json::from_str(r#"{"scripts":[{"public_id":"a","title":"A"}]}"#).unwrap();
        assert_eq!(catalog_from_value(wrapped).unwrap()[0].title, "A");

        let bare: Value = serde_json::from_str(r#"[{"public_id":"b"}]"#).unwrap();
        assert_eq!(catalog_from_value(bare).unwrap()[0].public_id, "b");
    }

    #[tokio::test]
    async fn lists_catalog_from_local_path() {
        let path = std::env::temp_dir().join(format!(
            "gopanel-catalog-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(
            &path,
            r#"{"scripts":[{"public_id":"x","title":"X","content":"echo hi"}]}"#,
        )
        .unwrap();

        let client = ScriptsClient::with_base(path.to_string_lossy().to_string());
        let scripts = client.list().await.unwrap();
        let _ = std::fs::remove_file(&path);

        assert_eq!(scripts.len(), 1);
        assert_eq!(scripts[0].public_id, "x");
    }

    #[tokio::test]
    async fn local_catalog_rejects_remote_writes() {
        let client = ScriptsClient::with_base("file:///tmp/gopanel-none.json");
        assert!(client.thumbs("x", true).await.is_err());
        assert!(client.update_downloads("x").await.is_err());
    }
}
