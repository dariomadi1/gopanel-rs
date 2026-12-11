//! Dedicated add-on service inspection and configuration helpers.
//!
//! These cover services that do not have a full first-class management module:
//! phpMyAdmin, Redis, Node.js, Composer, and WP-CLI.

use crate::error::{Error, Result};
use crate::service::installers::ServiceId;
use crate::service::webserver::{self, WebServerKind};
use crate::ssh::SshSession;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddonInfo {
    pub id: ServiceId,
    pub installed: bool,
    pub version: String,
    pub binary: String,
    pub config_path: String,
    pub service_state: String,
    pub url_path: String,
    pub url_port: Option<u16>,
    pub auth_type: String,
    pub integration: bool,
    pub web_server: String,
    pub notes: Vec<String>,
}

impl AddonInfo {
    fn new(id: ServiceId) -> Self {
        Self {
            id,
            installed: false,
            version: String::new(),
            binary: String::new(),
            config_path: String::new(),
            service_state: "unknown".into(),
            url_path: String::new(),
            url_port: None,
            auth_type: String::new(),
            integration: false,
            web_server: String::new(),
            notes: Vec::new(),
        }
    }
}

async fn stdout(session: &mut SshSession, command: &str) -> String {
    session
        .exec(command)
        .await
        .map(|out| out.stdout.trim().to_string())
        .unwrap_or_default()
}

async fn active_web_server(session: &mut SshSession) -> Option<WebServerKind> {
    webserver::detect(session)
        .await
        .ok()
        .and_then(|web| web.active().map(|server| server.kind))
}

async fn systemd_state_any(session: &mut SshSession, units: &[&str]) -> String {
    let check_systemctl = units
        .iter()
        .map(|u| format!("systemctl is-active --quiet {u} 2>/dev/null"))
        .collect::<Vec<_>>()
        .join(" || ");
    let check_service = units
        .iter()
        .map(|u| format!("service {u} status >/dev/null 2>&1"))
        .collect::<Vec<_>>()
        .join(" || ");
    let state = stdout(
        session,
        &format!(
            "if {check_systemctl}; then echo active; elif {check_service}; then echo active; else echo inactive; fi"
        ),
    )
    .await;
    if state.is_empty() {
        "unknown".into()
    } else {
        state
    }
}

pub async fn inspect(session: &mut SshSession, id: ServiceId) -> Result<AddonInfo> {
    match id {
        ServiceId::PhpMyAdmin => inspect_phpmyadmin(session).await,
        ServiceId::Redis => inspect_redis(session).await,
        ServiceId::NodeJs => inspect_node(session).await,
        ServiceId::Composer => inspect_composer(session).await,
        ServiceId::WpCli => inspect_wpcli(session).await,
        _ => Err(Error::Invalid(format!(
            "{} is managed by its dedicated page",
            id.software()
        ))),
    }
}

async fn inspect_phpmyadmin(session: &mut SshSession) -> Result<AddonInfo> {
    let mut info = AddonInfo::new(ServiceId::PhpMyAdmin);
    let installed = stdout(
        session,
        "if [ -f /usr/share/phpmyadmin/index.php ] || [ -f /usr/share/phpMyAdmin/index.php ]; then echo yes; else echo no; fi",
    )
    .await;
    info.installed = installed == "yes";
    info.binary = if info.installed {
        if stdout(session, "test -d /usr/share/phpmyadmin && echo yes || true").await == "yes" {
            "/usr/share/phpmyadmin".into()
        } else {
            "/usr/share/phpMyAdmin".into()
        }
    } else {
        String::new()
    };
    info.version = stdout(
        session,
        "dpkg-query -W -f='${Version}' phpmyadmin 2>/dev/null || rpm -q --qf '%{VERSION}' phpmyadmin 2>/dev/null || true",
    )
    .await;
    let deb_config = "/etc/phpmyadmin/config.inc.php";
    let rpm_config = "/etc/phpMyAdmin/config.inc.php";
    info.config_path = if stdout(
        session,
        &format!("test -f {deb_config} && echo yes || true"),
    )
    .await
        == "yes"
    {
        deb_config.into()
    } else if stdout(
        session,
        &format!("test -f {rpm_config} && echo yes || true"),
    )
    .await
        == "yes"
    {
        rpm_config.into()
    } else {
        deb_config.into()
    };
    let web = active_web_server(session).await;
    info.web_server = web.map(|kind| kind.label().to_string()).unwrap_or_default();
    info.service_state = match web {
        Some(WebServerKind::Apache) => systemd_state_any(session, &["apache2", "httpd"]).await,
        Some(WebServerKind::Nginx) => systemd_state_any(session, &["nginx"]).await,
        None => "no active web server".into(),
    };
    info.url_path = if web == Some(WebServerKind::Nginx) {
        "/".into()
    } else {
        "/phpmyadmin".into()
    };
    info.url_port = if web == Some(WebServerKind::Nginx) {
        Some(8081)
    } else {
        None
    };
    info.auth_type = stdout(
        session,
        &format!(
            "grep -m1 -E 'auth_type' {} 2>/dev/null || true",
            crate::exec::sh_quote(&info.config_path)
        ),
    )
    .await;
    info.integration = match web {
        Some(WebServerKind::Apache) => {
            stdout(
                session,
                "if [ -e /etc/apache2/conf-enabled/phpmyadmin.conf ] || [ -e /etc/httpd/conf.d/phpMyAdmin.conf ]; then echo yes; else echo no; fi",
            )
            .await
                == "yes"
        }
        Some(WebServerKind::Nginx) => {
            stdout(
                session,
                "if [ -e /etc/nginx/conf.d/phpmyadmin.conf ]; then echo yes; else echo no; fi",
            )
            .await
                == "yes"
        }
        None => false,
    };
    if info.installed && web.is_none() {
        info.notes
            .push("Install and activate Apache or nginx to publish phpMyAdmin.".into());
    }
    Ok(info)
}

async fn inspect_redis(session: &mut SshSession) -> Result<AddonInfo> {
    let mut info = AddonInfo::new(ServiceId::Redis);
    info.version = stdout(session, "redis-server --version 2>/dev/null").await;
    info.installed = !info.version.is_empty();
    info.binary = stdout(session, "command -v redis-server 2>/dev/null").await;
    let conf = stdout(
        session,
        "if [ -f /etc/redis/redis.conf ]; then echo /etc/redis/redis.conf; \
         elif [ -f /etc/redis.conf ]; then echo /etc/redis.conf; fi",
    )
    .await;
    info.config_path = if conf.is_empty() {
        "/etc/redis/redis.conf".into()
    } else {
        conf
    };
    info.service_state = systemd_state_any(session, &["redis-server", "redis"]).await;
    let port = stdout(
        session,
        &format!(
            "grep -m1 -E '^[[:space:]]*port[[:space:]]+' {} 2>/dev/null | awk '{{print $2}}'",
            crate::exec::sh_quote(&info.config_path)
        ),
    )
    .await;
    let port = if port.is_empty() { "6379" } else { &port };
    info.url_path = format!("redis://127.0.0.1:{port}");
    Ok(info)
}

async fn inspect_node(session: &mut SshSession) -> Result<AddonInfo> {
    let mut info = AddonInfo::new(ServiceId::NodeJs);
    info.version = stdout(session, "node --version 2>/dev/null").await;
    info.installed = !info.version.is_empty();
    info.binary = stdout(session, "command -v node 2>/dev/null").await;
    info.config_path = "~/.npmrc".into();
    let npm = stdout(session, "npm --version 2>/dev/null").await;
    if !npm.is_empty() {
        info.notes.push(format!("npm {npm}"));
    }
    Ok(info)
}

async fn inspect_composer(session: &mut SshSession) -> Result<AddonInfo> {
    let mut info = AddonInfo::new(ServiceId::Composer);
    info.version = stdout(session, "composer --version 2>/dev/null").await;
    info.installed = !info.version.is_empty();
    info.binary = stdout(session, "command -v composer 2>/dev/null").await;
    info.config_path = "~/.config/composer".into();
    Ok(info)
}

async fn inspect_wpcli(session: &mut SshSession) -> Result<AddonInfo> {
    let mut info = AddonInfo::new(ServiceId::WpCli);
    info.version = stdout(session, "wp --version 2>/dev/null").await;
    info.installed = !info.version.is_empty();
    info.binary = stdout(session, "command -v wp 2>/dev/null").await;
    info.config_path = "~/.wp-cli".into();
    Ok(info)
}

fn nginx_phpmyadmin_config(socket: &str, root: &str, fastcgi_params: &str) -> String {
    format!(
        r#"# Managed by RemotePanel — phpMyAdmin on a dedicated loopback-only port.
server {{
    listen 127.0.0.1:8081;
    server_name _;
    root {root};
    index index.php;

    location / {{
        try_files $uri $uri/ =404;
    }}

    location ~ \.php$ {{
        include {fastcgi_params};
        fastcgi_param SCRIPT_FILENAME $document_root$fastcgi_script_name;
        fastcgi_pass unix:{socket};
    }}
}}
"#
    )
}

async fn verify_url(session: &mut SshSession, url: &str) -> Result<()> {
    let has_curl = stdout(
        session,
        "command -v curl >/dev/null 2>&1 && echo yes || echo no",
    )
    .await;
    if has_curl != "yes" {
        return Ok(());
    }
    let out = session
        .exec(&format!(
            "curl -k -L -sS -o /dev/null -w '%{{http_code}}' --max-time 10 {}",
            crate::exec::sh_quote(url)
        ))
        .await?;
    let code = out.stdout.trim();
    if out.ok()
        && (code.starts_with('2') || code.starts_with('3') || code == "401" || code == "403")
    {
        Ok(())
    } else {
        Err(Error::Other(format!(
            "The web server reloaded, but {} returned HTTP {}. Check the server's phpMyAdmin URL and PHP handler.",
            url,
            if code.is_empty() { "000" } else { code }
        )))
    }
}

/// Generate a strong password for a panel-managed service login.
pub fn generate_password() -> String {
    format!("RP-{}", uuid::Uuid::new_v4().simple())
}

/// Create or reset the MySQL/MariaDB account used to sign in to phpMyAdmin.
pub async fn create_phpmyadmin_login(
    session: &mut SshSession,
    username: &str,
    password: &str,
) -> Result<String> {
    crate::service::mysql::create_admin_user(session, username, "localhost", password).await?;
    // Some phpMyAdmin packages connect over TCP to 127.0.0.1 rather than the
    // local socket, so create the same account for both local identities.
    crate::service::mysql::create_admin_user(session, username, "127.0.0.1", password).await?;
    Ok(format!(
        "Created MySQL/MariaDB administrator {username} for phpMyAdmin"
    ))
}

/// Publish phpMyAdmin on the active web server.
pub async fn enable_phpmyadmin(session: &mut SshSession) -> Result<String> {
    let info = inspect_phpmyadmin(session).await?;
    if !info.installed {
        return Err(Error::NotFound("phpMyAdmin is not installed".into()));
    }
    let Some(web) = active_web_server(session).await else {
        return Err(Error::Invalid(
            "Install and activate Apache or nginx before publishing phpMyAdmin.".into(),
        ));
    };
    match web {
        WebServerKind::Apache => {
            // Prefer the distribution's a2enconf helper. If the packaged
            // phpMyAdmin Apache snippet exists but a2enconf cannot see it,
            // install the snippet explicitly instead of masking the failure.
            let script = r#"if [ -e /etc/apache2/conf-enabled/phpmyadmin.conf ] || [ -e /etc/httpd/conf.d/phpMyAdmin.conf ]; then
  echo "phpMyAdmin Apache config already enabled"
elif command -v a2enconf >/dev/null 2>&1; then
  if ! a2enconf phpmyadmin; then
    if [ -f /etc/phpmyadmin/apache.conf ] && [ -d /etc/apache2/conf-available ]; then
      cp -f /etc/phpmyadmin/apache.conf /etc/apache2/conf-available/phpmyadmin.conf
      a2enconf phpmyadmin
    else
      exit 1
    fi
  fi
elif [ -f /etc/phpmyadmin/apache.conf ] && [ -d /etc/apache2/conf-available ]; then
  cp -f /etc/phpmyadmin/apache.conf /etc/apache2/conf-available/phpmyadmin.conf
  ln -sf ../conf-available/phpmyadmin.conf /etc/apache2/conf-enabled/phpmyadmin.conf
else
  echo "phpMyAdmin Apache configuration snippet not found" >&2
  exit 1
fi"#;
            let enable = session.sudo(script).await?;
            if !enable.ok() {
                return Err(Error::Command {
                    exit_code: enable.exit_code,
                    stderr: format!("Apache phpMyAdmin config: {}", enable.detail()),
                });
            }
            SshSession::expect_ok(
                session
                    .sudo("apache2ctl configtest 2>/dev/null || apachectl configtest")
                    .await?,
                "Apache configuration test",
            )?;
            SshSession::expect_ok(
                session
                    .sudo("systemctl reload apache2 2>/dev/null || systemctl reload httpd 2>/dev/null || apachectl graceful")
                    .await?,
                "Apache reload",
            )?;
            verify_url(session, "http://127.0.0.1/phpmyadmin/").await?;
            let after = inspect_phpmyadmin(session).await?;
            if !after.integration {
                return Err(Error::Other(
                    "Apache reloaded, but the phpMyAdmin config is not enabled. Check /etc/apache2/conf-enabled."
                        .into(),
                ));
            }
            Ok("phpMyAdmin enabled on Apache at /phpmyadmin".into())
        }
        WebServerKind::Nginx => {
            let socket = stdout(
                session,
                "ls -1 /run/php/php*-fpm.sock /run/php-fpm/*.sock /var/run/php/php*-fpm.sock /var/run/php-fpm/*.sock 2>/dev/null | head -n 1",
            )
            .await;
            if socket.is_empty() || socket.contains(char::is_whitespace) {
                return Err(Error::Invalid(
                    "No PHP-FPM socket found. Install php-fpm first.".into(),
                ));
            }
            let params = if stdout(
                session,
                "test -f /etc/nginx/fastcgi_params && echo yes ||                  if test -f /etc/nginx/fastcgi.conf; then echo fastcgi.conf; fi",
            )
            .await
                == "fastcgi.conf"
            {
                "/etc/nginx/fastcgi.conf".to_string()
            } else if stdout(
                session,
                "test -f /etc/nginx/fastcgi_params && echo yes || true",
            )
            .await
                == "yes"
            {
                "/etc/nginx/fastcgi_params".to_string()
            } else {
                return Err(Error::Invalid(
                    "No nginx fastcgi_params/fastcgi.conf file found.".into(),
                ));
            };
            let path = "/etc/nginx/conf.d/phpmyadmin.conf";
            let root = if info.binary.is_empty() {
                "/usr/share/phpmyadmin"
            } else {
                &info.binary
            };
            let content = nginx_phpmyadmin_config(&socket, root, &params);
            session
                .write_file_root(path, content.as_bytes(), 0o644)
                .await?;
            let test = session.sudo("nginx -t").await?;
            if !test.ok() {
                let _ = session
                    .sudo(&format!("rm -f {}", crate::exec::sh_quote(path)))
                    .await;
                return Err(Error::Command {
                    exit_code: test.exit_code,
                    stderr: format!("nginx: {}", test.detail()),
                });
            }
            let reload = session
                .sudo("systemctl reload nginx 2>/dev/null || nginx -s reload")
                .await?;
            if !reload.ok() {
                let _ = session
                    .sudo(&format!("rm -f {}", crate::exec::sh_quote(path)))
                    .await;
                return Err(Error::Command {
                    exit_code: reload.exit_code,
                    stderr: format!("nginx reload: {}", reload.detail()),
                });
            }
            verify_url(session, "http://127.0.0.1:8081/").await?;
            let after = inspect_phpmyadmin(session).await?;
            if !after.integration {
                return Err(Error::Other(
                    "nginx reloaded, but phpMyAdmin.conf is not visible in the active web-server config."
                        .into(),
                ));
            }
            Ok("phpMyAdmin enabled on nginx at port 8081".into())
        }
    }
}

/// Remove the managed phpMyAdmin web-server integration.
pub async fn disable_phpmyadmin(session: &mut SshSession) -> Result<String> {
    let Some(web) = active_web_server(session).await else {
        return Err(Error::Invalid("No active web server detected.".into()));
    };
    match web {
        WebServerKind::Apache => {
            let _ = session
                .sudo("a2disconf phpmyadmin 2>/dev/null || true")
                .await;
            let _ = session
                .sudo("systemctl reload apache2 2>/dev/null || systemctl reload httpd 2>/dev/null || apache2ctl graceful 2>/dev/null || apachectl graceful")
                .await;
            Ok("phpMyAdmin disabled on Apache".into())
        }
        WebServerKind::Nginx => {
            let _ = session
                .sudo("rm -f /etc/nginx/conf.d/phpmyadmin.conf")
                .await;
            let _ = session
                .sudo("systemctl reload nginx 2>/dev/null || nginx -s reload")
                .await;
            Ok("phpMyAdmin disabled on nginx".into())
        }
    }
}

pub async fn addon_action(session: &mut SshSession, id: ServiceId, action: &str) -> Result<String> {
    match (id, action) {
        (ServiceId::PhpMyAdmin, "enable") => enable_phpmyadmin(session).await,
        (ServiceId::PhpMyAdmin, "disable") => disable_phpmyadmin(session).await,
        (ServiceId::Redis, "ping") => {
            let out = session.exec("redis-cli ping 2>/dev/null").await?;
            if out.ok() && !out.stdout.trim().is_empty() {
                Ok(format!("Redis: {}", out.stdout.trim()))
            } else {
                Err(Error::Command {
                    exit_code: out.exit_code,
                    stderr: format!("redis-cli: {}", out.detail()),
                })
            }
        }
        (ServiceId::Redis, "restart") => {
            crate::service::restart_first(session, &["redis-server", "redis"]).await?;
            Ok("Redis restarted".into())
        }
        (ServiceId::Composer, "self-update") => {
            SshSession::expect_ok(
                session
                    .sudo("composer self-update --no-interaction 2>&1")
                    .await?,
                "Composer self-update",
            )?;
            Ok("Composer updated".into())
        }
        (ServiceId::WpCli, "info") => {
            let out = session.exec("wp --info 2>/dev/null").await?;
            if out.ok() {
                Ok(out.stdout)
            } else {
                Err(Error::Command {
                    exit_code: out.exit_code,
                    stderr: format!("wp: {}", out.detail()),
                })
            }
        }
        _ => Err(Error::Invalid(format!(
            "unsupported {} action: {action}",
            id.software()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nginx_phpmyadmin_config_is_valid_text() {
        let config = nginx_phpmyadmin_config(
            "/run/php/php8.3-fpm.sock",
            "/usr/share/phpmyadmin",
            "/etc/nginx/fastcgi_params",
        );
        assert!(config.contains("listen 127.0.0.1:8081;"));
        assert!(config.contains("fastcgi_pass unix:/run/php/php8.3-fpm.sock;"));
        assert!(config.contains("include /etc/nginx/fastcgi_params;"));
        assert!(config.contains(r"\.php"));
        assert!(!config.contains("{{"));
    }
}
