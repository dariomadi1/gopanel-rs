//! Import/export formats.
//!
//! * [`ExportBundle`] — the portable `.remotepanel` JSON container.
//! * [`render_remotepanel_conf`] / [`parse_remotepanel_conf`] — the server-side
//!   `/etc/remotepanel.conf` `key=value` format.

use crate::error::{Error, Result};
use crate::model::{ExportBundle, Host, LogEntry};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn save_bundle(path: impl AsRef<Path>, hosts: &[Host]) -> Result<()> {
    let path = path.as_ref();
    let bundle = ExportBundle {
        version: 1,
        hosts: hosts.to_vec(),
    };
    let json = serde_json::to_string_pretty(&bundle)?;

    // Write atomically and make the file owner-only: the bundle contains
    // passwords and private keys.
    let mut raw = path.to_path_buf().into_os_string();
    raw.push(format!(".tmp-{}", crate::exec::random_suffix()));
    let tmp = PathBuf::from(raw);
    let result = (|| -> Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
        drop(file);
        crate::store::secure_file(&tmp)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

pub fn load_bundle(path: impl AsRef<Path>) -> Result<Vec<Host>> {
    let text = std::fs::read_to_string(path)?;
    let bundle: ExportBundle = serde_json::from_str(&text)
        .map_err(|_| Error::Invalid("Invalid file: not a RemotePanel export".into()))?;
    if bundle.version > 1 {
        return Err(Error::Invalid(format!(
            "unsupported export version {} (this build understands version 1)",
            bundle.version
        )));
    }
    Ok(bundle.hosts)
}

/// Export audit log entries as a pretty-printed JSON array, written atomically
/// with owner-only (`0600`) permissions.
pub fn export_logs(path: impl AsRef<Path>, logs: &[LogEntry]) -> Result<()> {
    let path = path.as_ref();
    let json = serde_json::to_string_pretty(logs)?;
    let mut raw = path.to_path_buf().into_os_string();
    raw.push(format!(".tmp-{}", crate::exec::random_suffix()));
    let tmp = PathBuf::from(raw);
    let result = (|| -> Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
        drop(file);
        crate::store::secure_file(&tmp)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Render a host's services settings as `/etc/remotepanel.conf` text.
pub fn render_remotepanel_conf(host: &Host) -> String {
    let mut lines = vec![format!("server_key={}", host.key)];
    if let Some(obj) = host.settings.as_object() {
        for (k, v) in obj {
            let val = match v {
                serde_json::Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            lines.push(format!("{k}={val}"));
        }
    }
    lines.join("\n") + "\n"
}

/// Like [`render_remotepanel_conf`], but masks secret-looking settings values for
/// on-screen previews.
pub fn render_remotepanel_conf_redacted(host: &Host) -> String {
    let mut clone = host.clone();
    if let Some(obj) = clone.settings.as_object_mut() {
        for (key, value) in obj.iter_mut() {
            let lower = key.to_ascii_lowercase();
            let secret = ["pass", "secret", "token", "key", "credential"]
                .iter()
                .any(|needle| lower.contains(needle));
            if secret && value.as_str().map(|s| !s.is_empty()).unwrap_or(false) {
                *value = serde_json::Value::String("***".into());
            }
        }
    }
    render_remotepanel_conf(&clone)
}

/// Parse `/etc/remotepanel.conf` into a key/value map.
pub fn parse_remotepanel_conf(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            out.insert(k.trim().to_string(), v.trim().trim_matches('"').to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conf_roundtrip() {
        let mut h = Host::new("s", "host", "root");
        h.settings = serde_json::json!({ "csflogin": "admin", "mysql_port": 3306 });
        let text = render_remotepanel_conf(&h);
        assert!(text.contains(&format!("server_key={}", h.key)));
        let parsed = parse_remotepanel_conf(&text);
        assert_eq!(parsed.get("csflogin").unwrap(), "admin");
        assert_eq!(parsed.get("mysql_port").unwrap(), "3306");
    }

    #[test]
    fn conf_preview_redacts_secrets() {
        let mut h = Host::new("s", "host", "root");
        h.settings = serde_json::json!({
            "mysql_password": "hunter2",
            "mysql_port": 3306,
            "api_token": "abc"
        });
        let text = render_remotepanel_conf_redacted(&h);
        assert!(!text.contains("hunter2"));
        assert!(!text.contains("abc"));
        assert!(text.contains("***"));
        assert!(text.contains("3306"));
    }

    #[test]
    fn bundle_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "remotepanel-export-{}",
            crate::exec::random_suffix()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.remotepanel");
        let hosts = vec![Host::new("a", "1.2.3.4", "root")];
        save_bundle(&path, &hosts).unwrap();
        let back = load_bundle(&path).unwrap();
        assert_eq!(back, hosts);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
