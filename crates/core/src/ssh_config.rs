//! Minimal `~/.ssh/config` resolver.
//!
//! Supports `Host` patterns, `HostName`, `User`, `Port`, and `IdentityFile`.
//! It deliberately does not implement `Include`, `Match`, `CanonicalizeHostname`,
//! or `ProxyJump`; those require a full OpenSSH parser and connection plumbing.

use std::path::PathBuf;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SshConfigHost {
    pub hostname: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identity_file: Option<PathBuf>,
}

/// Path to the SSH config; `GOPANEL_SSH_CONFIG` overrides it (mainly for tests).
pub fn config_path() -> PathBuf {
    if let Ok(path) = std::env::var("GOPANEL_SSH_CONFIG") {
        return PathBuf::from(path);
    }
    directories::BaseDirs::new()
        .map(|dirs| dirs.home_dir().join(".ssh").join("config"))
        .unwrap_or_else(|| PathBuf::from("~/.ssh/config"))
}

/// Resolve `alias` against the user's SSH config. Returns `None` if no `Host`
/// block matches or the file cannot be read.
pub fn lookup(alias: &str) -> Option<SshConfigHost> {
    let text = std::fs::read_to_string(config_path()).ok()?;
    parse(&text, alias)
}

/// Parse SSH config text. First obtained value wins, matching OpenSSH's general
/// precedence for the options we support.
pub fn parse(text: &str, alias: &str) -> Option<SshConfigHost> {
    let mut result = SshConfigHost::default();
    let mut patterns: Option<Vec<String>> = None;
    let mut matched_any = false;

    for raw in text.lines() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = split_key_value(line) else {
            continue;
        };
        let key = key.to_ascii_lowercase();
        if key == "host" {
            patterns = Some(value.split_whitespace().map(str::to_string).collect());
            continue;
        }
        let Some(current) = patterns.as_ref() else {
            continue;
        };
        if !block_matches(current, alias) {
            continue;
        }
        matched_any = true;
        match key.as_str() {
            "hostname" if result.hostname.is_none() => {
                result.hostname = Some(value.replace("%h", alias));
            }
            "user" if result.user.is_none() => {
                result.user = Some(value.to_string());
            }
            "port" if result.port.is_none() => {
                if let Ok(port) = value.parse() {
                    result.port = Some(port);
                }
            }
            "identityfile" if result.identity_file.is_none() => {
                result.identity_file = Some(expand_tilde(value));
            }
            _ => {}
        }
    }

    matched_any.then_some(result)
}

fn strip_comment(line: &str) -> &str {
    match line.find('#') {
        Some(index) => &line[..index],
        None => line,
    }
}

fn split_key_value(line: &str) -> Option<(&str, &str)> {
    // OpenSSH allows `Key Value` or `Key=Value` (with optional whitespace
    // around `=`), and values may be double-quoted. Split on the first
    // whitespace or `=`, whichever comes first, so `=` inside a value
    // (such as an IdentityFile path) does not split the wrong token.
    let split_pos = line.find(|c: char| c.is_whitespace() || c == '=')?;
    let key = line[..split_pos].trim();
    let rest = line[split_pos..].trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest).trim();
    let value = rest
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(rest);
    if key.is_empty() || value.is_empty() {
        return None;
    }
    Some((key, value))
}

fn block_matches(patterns: &[String], alias: &str) -> bool {
    let mut positive = false;
    for pattern in patterns {
        if let Some(negated) = pattern.strip_prefix('!') {
            if glob_match(negated, alias) {
                return false;
            }
        } else if glob_match(pattern, alias) {
            positive = true;
        }
    }
    positive
}

fn glob_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let text: Vec<char> = text.to_ascii_lowercase().chars().collect();
    let (mut pi, mut ti) = (0, 0);
    let mut star: Option<usize> = None;
    let mut mark = 0;
    while ti < text.len() {
        if pi < pattern.len() && (pattern[pi] == '?' || pattern[pi] == text[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < pattern.len() && pattern[pi] == '*' {
            star = Some(pi);
            pi += 1;
            mark = ti;
        } else if let Some(star_index) = star {
            pi = star_index + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < pattern.len() && pattern[pi] == '*' {
        pi += 1;
    }
    pi == pattern.len()
}

fn expand_tilde(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/")
        && let Some(dirs) = directories::BaseDirs::new()
    {
        return dirs.home_dir().join(rest);
    }
    PathBuf::from(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = r#"
        Host web1 web1.example.com
            HostName 192.0.2.10
            User deploy
            Port 2222
            IdentityFile ~/.ssh/id_ed25519

        Host *.internal !db.internal
            User internal
            HostName %h.example.com

        Host db.internal
            User dba
            Port 2200

        Host *
            User fallback
    "#;

    #[test]
    fn resolves_specific_host() {
        let entry = parse(CONFIG, "web1").unwrap();
        assert_eq!(entry.hostname.as_deref(), Some("192.0.2.10"));
        assert_eq!(entry.user.as_deref(), Some("deploy"));
        assert_eq!(entry.port, Some(2222));
        assert!(
            entry
                .identity_file
                .as_ref()
                .unwrap()
                .to_string_lossy()
                .ends_with(".ssh/id_ed25519")
        );
    }

    #[test]
    fn wildcard_and_negation() {
        let entry = parse(CONFIG, "app.internal").unwrap();
        assert_eq!(entry.user.as_deref(), Some("internal"));
        assert_eq!(entry.hostname.as_deref(), Some("app.internal.example.com"));
        let entry = parse(CONFIG, "db.internal").unwrap();
        assert_eq!(entry.user.as_deref(), Some("dba"));
        assert_eq!(entry.port, Some(2200));
    }

    #[test]
    fn global_fallback() {
        let entry = parse(CONFIG, "unknown").unwrap();
        assert_eq!(entry.user.as_deref(), Some("fallback"));
    }

    #[test]
    fn glob_matching() {
        assert!(glob_match("*.example.com", "web.example.com"));
        assert!(glob_match("web?", "web1"));
        assert!(!glob_match("web?", "web12"));
        assert!(!glob_match("*.example.com", "example.com"));
    }
}
