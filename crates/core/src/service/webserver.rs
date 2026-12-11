//! Detect the active web server and keep Apache/nginx mutually exclusive.

use crate::Result;
use crate::ssh::SshSession;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WebServerKind {
    Apache,
    Nginx,
}

impl WebServerKind {
    pub fn label(self) -> &'static str {
        match self {
            WebServerKind::Apache => "Apache",
            WebServerKind::Nginx => "nginx",
        }
    }

    pub fn package(self) -> &'static str {
        match self {
            WebServerKind::Apache => "apache2",
            WebServerKind::Nginx => "nginx",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebServer {
    pub kind: WebServerKind,
    pub version: String,
    pub running: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WebServers {
    pub apache: Option<WebServer>,
    pub nginx: Option<WebServer>,
}

impl WebServers {
    /// Prefer a running server, then an installed-but-stopped one.
    pub fn active(&self) -> Option<&WebServer> {
        self.apache
            .as_ref()
            .filter(|server| server.running)
            .or_else(|| self.nginx.as_ref().filter(|server| server.running))
            .or(self.apache.as_ref())
            .or(self.nginx.as_ref())
    }

    pub fn installed_count(&self) -> usize {
        usize::from(self.apache.is_some()) + usize::from(self.nginx.is_some())
    }

    pub fn both_installed(&self) -> bool {
        self.apache.is_some() && self.nginx.is_some()
    }

    /// True only when both servers are actually running. Two installed
    /// packages are not a conflict while one of them is stopped.
    pub fn both_running(&self) -> bool {
        self.apache.as_ref().is_some_and(|server| server.running)
            && self.nginx.as_ref().is_some_and(|server| server.running)
    }
}

pub async fn detect(session: &mut SshSession) -> Result<WebServers> {
    let out = session
        .exec(
            r#"PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
if command -v apache2 >/dev/null 2>&1; then
  echo "apache=$(apache2 -v 2>&1 | head -1)"
elif command -v httpd >/dev/null 2>&1; then
  echo "apache=$(httpd -v 2>&1 | head -1)"
fi
if command -v systemctl >/dev/null 2>&1; then
  if systemctl is-active apache2 >/dev/null 2>&1 || systemctl is-active httpd >/dev/null 2>&1; then
    echo "apache_active=active"
  else
    echo "apache_active=inactive"
  fi
elif command -v service >/dev/null 2>&1; then
  if service apache2 status >/dev/null 2>&1 || service httpd status >/dev/null 2>&1; then echo "apache_active=active"; else echo "apache_active=inactive"; fi
fi
if command -v nginx >/dev/null 2>&1; then
  echo "nginx=$(nginx -v 2>&1)"
fi
if command -v systemctl >/dev/null 2>&1; then
  if systemctl is-active nginx >/dev/null 2>&1; then
    echo "nginx_active=active"
  else
    echo "nginx_active=inactive"
  fi
elif command -v service >/dev/null 2>&1; then
  if service nginx status >/dev/null 2>&1; then echo "nginx_active=active"; else echo "nginx_active=inactive"; fi
fi
"#,
        )
        .await?;
    Ok(parse(&out.stdout))
}

fn parse(stdout: &str) -> WebServers {
    let mut apache_version = String::new();
    let mut apache_active = false;
    let mut nginx_version = String::new();
    let mut nginx_active = false;
    for line in stdout.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "apache" => {
                apache_version = value
                    .split("Apache/")
                    .nth(1)
                    .unwrap_or(value)
                    .trim()
                    .to_string()
            }
            "apache_active" => apache_active = value == "active",
            "nginx" => {
                nginx_version = value
                    .split("nginx/")
                    .nth(1)
                    .unwrap_or(value)
                    .trim()
                    .to_string()
            }
            "nginx_active" => nginx_active = value == "active",
            _ => {}
        }
    }
    WebServers {
        apache: (!apache_version.is_empty()).then_some(WebServer {
            kind: WebServerKind::Apache,
            version: apache_version,
            running: apache_active,
        }),
        nginx: (!nginx_version.is_empty()).then_some(WebServer {
            kind: WebServerKind::Nginx,
            version: nginx_version,
            running: nginx_active,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_apache_only() {
        let web = parse("apache=Server version: Apache/2.4.58 (Ubuntu)\napache_active=active\n");
        assert!(web.apache.is_some());
        assert!(web.nginx.is_none());
        assert_eq!(web.active().map(|s| s.kind), Some(WebServerKind::Apache));
        assert!(web.active().is_some_and(|server| server.running));
    }

    #[test]
    fn installed_but_stopped_servers_do_not_conflict() {
        let web = parse(
            "apache=Server version: Apache/2.4
apache_active=active
nginx=nginx version: nginx/1.24
nginx_active=inactive
",
        );
        assert!(web.both_installed());
        assert!(!web.both_running());
        let web = parse(
            "apache=Server version: Apache/2.4
apache_active=active
nginx=nginx version: nginx/1.24
nginx_active=active
",
        );
        assert!(web.both_running());
    }

    #[test]
    fn prefers_running_server() {
        let web = parse(
            "apache=Server version: Apache/2.4\napache_active=inactive\nnginx=nginx version: nginx/1.24\nnginx_active=active\n",
        );
        assert_eq!(web.active().map(|s| s.kind), Some(WebServerKind::Nginx));
    }
}
