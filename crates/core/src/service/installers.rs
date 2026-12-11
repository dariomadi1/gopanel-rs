//! Third-party software installers (the original panel's `ThirdPartySoftwareController`,
//! `PhpMyAdmin`, `InstallSoftwareTableHelper`).

use crate::error::{Error, Result};
use crate::exec::sh_quote;
use crate::service::webserver::{self, WebServerKind};
use crate::service::{is_safe_path, is_safe_token};
use crate::ssh::SshSession;
use std::time::Duration;

/// Package installs routinely take several minutes; the default command timeout
/// is intentionally much shorter for normal operations.
const INSTALL_TIMEOUT: Duration = Duration::from_secs(20 * 60);

/// A service that the dashboard can install. Mirrors the checkbox list in
/// the original panel's dashboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServiceId {
    Apache,
    Nginx,
    Mysql,
    Php,
    Certbot,
    Fail2ban,
    Composer,
    NodeJs,
    WpCli,
    PhpMyAdmin,
    Redis,
}

impl ServiceId {
    pub const ALL: [ServiceId; 11] = [
        ServiceId::Apache,
        ServiceId::Nginx,
        ServiceId::Mysql,
        ServiceId::Php,
        ServiceId::Certbot,
        ServiceId::Fail2ban,
        ServiceId::Composer,
        ServiceId::NodeJs,
        ServiceId::WpCli,
        ServiceId::PhpMyAdmin,
        ServiceId::Redis,
    ];

    pub fn id(self) -> &'static str {
        match self {
            ServiceId::Apache => "apache",
            ServiceId::Nginx => "nginx",
            ServiceId::Mysql => "mysql",
            ServiceId::Php => "php",
            ServiceId::Certbot => "certbot",
            ServiceId::Fail2ban => "fail2ban",
            ServiceId::Composer => "composer",
            ServiceId::NodeJs => "nodejs",
            ServiceId::WpCli => "wp-cli",
            ServiceId::PhpMyAdmin => "phpmyadmin",
            ServiceId::Redis => "redis",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ServiceId::Apache => "HTTP Server (Apache)",
            ServiceId::Nginx => "HTTP Server (Nginx)",
            ServiceId::Mysql => "Database",
            ServiceId::Php => "PHP (Primary Installation)",
            ServiceId::Certbot => "Free SSL Certificates",
            ServiceId::Fail2ban => "Intrusion Prevention",
            ServiceId::Composer => "PHP Package Manager",
            ServiceId::NodeJs => "NodeJS",
            ServiceId::WpCli => "WordPress Manager",
            ServiceId::PhpMyAdmin => "Database Manager",
            ServiceId::Redis => "In-memory Data Store",
        }
    }

    pub fn software(self) -> &'static str {
        match self {
            ServiceId::Apache => "Apache",
            ServiceId::Nginx => "Nginx",
            ServiceId::Mysql => "MySQL",
            ServiceId::Php => "PHP (default distribution packages)",
            ServiceId::Certbot => "Let's Encrypt (Certbot)",
            ServiceId::Fail2ban => "Fail2Ban",
            ServiceId::Composer => "Composer",
            ServiceId::NodeJs => "NodeJS",
            ServiceId::WpCli => "WP-CLI (command-line tools for WordPress)",
            ServiceId::PhpMyAdmin => "phpMyAdmin",
            ServiceId::Redis => "Redis",
        }
    }

    pub fn category(self) -> &'static str {
        match self {
            ServiceId::Apache | ServiceId::Nginx | ServiceId::Mysql | ServiceId::Php => {
                "Web Server"
            }
            ServiceId::Certbot | ServiceId::Fail2ban => "Security",
            _ => "Additional Software",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|service| service.id() == id)
    }

    fn apt_packages(self) -> &'static [&'static str] {
        match self {
            ServiceId::Apache => &["apache2"],
            ServiceId::Nginx => &["nginx"],
            ServiceId::Mysql => &["mysql-server"],
            ServiceId::Php => &[
                "php",
                "php-cli",
                "php-fpm",
                "php-mysql",
                "libapache2-mod-php",
            ],
            ServiceId::Certbot => &["certbot", "python3-certbot-apache", "python3-certbot-nginx"],
            ServiceId::Fail2ban => &["fail2ban"],
            ServiceId::Composer => &["composer"],
            ServiceId::NodeJs => &["nodejs", "npm"],
            ServiceId::WpCli => &[],
            ServiceId::PhpMyAdmin => &["phpmyadmin"],
            ServiceId::Redis => &["redis-server"],
        }
    }

    fn rpm_packages(self) -> &'static [&'static str] {
        match self {
            ServiceId::Apache => &["httpd"],
            ServiceId::Nginx => &["nginx"],
            ServiceId::Mysql => &["mysql-server"],
            ServiceId::Php => &["php", "php-cli", "php-fpm", "php-mysqlnd"],
            ServiceId::Certbot => &["certbot", "python3-certbot-apache", "python3-certbot-nginx"],
            ServiceId::Fail2ban => &["fail2ban"],
            ServiceId::Composer => &["composer"],
            ServiceId::NodeJs => &["nodejs", "npm"],
            ServiceId::WpCli => &[],
            ServiceId::PhpMyAdmin => &["phpMyAdmin"],
            ServiceId::Redis => &["redis"],
        }
    }

    fn probe(self) -> &'static str {
        match self {
            ServiceId::Apache => {
                "if command -v apache2 >/dev/null 2>&1; then apache2 -v 2>&1; \
                 elif command -v httpd >/dev/null 2>&1; then httpd -v 2>&1; \
                 else echo NOT_INSTALLED; fi"
            }
            ServiceId::Nginx => {
                "if command -v nginx >/dev/null 2>&1; then nginx -v 2>&1; \
                 else echo NOT_INSTALLED; fi"
            }
            ServiceId::Mysql => {
                "if command -v mysql >/dev/null 2>&1; then mysql --version 2>&1; \
                 else echo NOT_INSTALLED; fi"
            }
            ServiceId::Php => {
                "if command -v php >/dev/null 2>&1; then php -v 2>&1; \
                 else echo NOT_INSTALLED; fi"
            }
            ServiceId::Certbot => {
                "if command -v certbot >/dev/null 2>&1; then certbot --version 2>&1; \
                 else echo NOT_INSTALLED; fi"
            }
            ServiceId::Fail2ban => {
                "if command -v fail2ban-client >/dev/null 2>&1; then fail2ban-client --version 2>&1; \
                 else echo NOT_INSTALLED; fi"
            }
            ServiceId::Composer => {
                "if command -v composer >/dev/null 2>&1; then composer --version 2>&1; \
                 else echo NOT_INSTALLED; fi"
            }
            ServiceId::NodeJs => {
                "if command -v node >/dev/null 2>&1; then node --version 2>&1; \
                 else echo NOT_INSTALLED; fi"
            }
            ServiceId::WpCli => {
                "if command -v wp >/dev/null 2>&1; then wp --version 2>&1; \
                 else echo NOT_INSTALLED; fi"
            }
            ServiceId::PhpMyAdmin => {
                "if [ -d /usr/share/phpmyadmin ] || [ -d /usr/share/phpMyAdmin ] || command -v phpmyadmin >/dev/null 2>&1; \
                 then echo installed; else echo NOT_INSTALLED; fi"
            }
            ServiceId::Redis => {
                "if command -v redis-server >/dev/null 2>&1; then redis-server --version 2>&1; \
                 else echo NOT_INSTALLED; fi"
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceStatus {
    pub id: ServiceId,
    pub installed: bool,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallOutcome {
    pub id: ServiceId,
    pub ok: bool,
    pub message: String,
}

async fn install_package_lists(session: &mut SshSession, apt: &[&str], rpm: &[&str]) -> Result<()> {
    if apt.is_empty() && rpm.is_empty() {
        return Err(Error::Invalid("no packages specified".into()));
    }
    for package in apt.iter().chain(rpm.iter()) {
        if !is_safe_token(package) {
            return Err(Error::Invalid(format!("invalid package: {package}")));
        }
    }
    let apt_list = apt.join(" ");
    let rpm_list = rpm.join(" ");
    let cmd = format!(
        "if command -v apt-get >/dev/null 2>&1; then \
           apt-get -y update && \
           DEBIAN_FRONTEND=noninteractive NEEDRESTART_MODE=a apt-get -y \
             -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold \
             install {apt_list}; \
         elif command -v dnf >/dev/null 2>&1; then dnf -y install {rpm_list}; \
         elif command -v yum >/dev/null 2>&1; then yum -y install {rpm_list}; \
         else echo 'no supported package manager' >&2; exit 1; fi"
    );
    SshSession::expect_ok(
        session.sudo_timeout(&cmd, INSTALL_TIMEOUT).await?,
        "service install",
    )?;
    Ok(())
}

async fn remove_package_lists(session: &mut SshSession, apt: &[&str], rpm: &[&str]) -> Result<()> {
    if apt.is_empty() && rpm.is_empty() {
        return Err(Error::Invalid("no packages specified".into()));
    }
    for package in apt.iter().chain(rpm.iter()) {
        if !is_safe_token(package) {
            return Err(Error::Invalid(format!("invalid package: {package}")));
        }
    }
    let apt_list = apt.join(" ");
    let rpm_list = rpm.join(" ");
    let cmd = format!(
        "if command -v apt-get >/dev/null 2>&1; then \
           DEBIAN_FRONTEND=noninteractive NEEDRESTART_MODE=a apt-get -y remove {apt_list}; \
         elif command -v dnf >/dev/null 2>&1; then dnf -y remove {rpm_list}; \
         elif command -v yum >/dev/null 2>&1; then yum -y remove {rpm_list}; \
         else echo 'no supported package manager' >&2; exit 1; fi"
    );
    SshSession::expect_ok(
        session.sudo_timeout(&cmd, INSTALL_TIMEOUT).await?,
        "service removal",
    )?;
    Ok(())
}

/// Install one or more distribution packages. This is intentionally generic:
/// it does not configure the package, but it covers the common "install the
/// software first" step without pretending to be a full service wizard.
pub async fn install_packages(session: &mut SshSession, packages: &[String]) -> Result<()> {
    if packages.is_empty() {
        return Err(Error::Invalid("no packages specified".into()));
    }
    let list: Vec<&str> = packages.iter().map(String::as_str).collect();
    install_package_lists(session, &list, &list).await
}

/// Remove distribution packages without deleting their configuration.
pub async fn remove_packages(session: &mut SshSession, packages: &[&str]) -> Result<()> {
    if packages.is_empty() {
        return Err(Error::Invalid("no packages specified".into()));
    }
    for package in packages {
        if !is_safe_token(package) {
            return Err(Error::Invalid(format!("invalid package: {package}")));
        }
    }
    let list = packages.join(" ");
    let cmd = format!(
        "if command -v apt-get >/dev/null 2>&1; then \
           DEBIAN_FRONTEND=noninteractive NEEDRESTART_MODE=a apt-get -y remove {list}; \
         elif command -v dnf >/dev/null 2>&1; then dnf -y remove {list}; \
         elif command -v yum >/dev/null 2>&1; then yum -y remove {list}; \
         else echo 'no supported package manager' >&2; exit 1; fi"
    );
    SshSession::expect_ok(
        session.sudo_timeout(&cmd, INSTALL_TIMEOUT).await?,
        "package removal",
    )?;
    Ok(())
}

/// Remove the installed web server so the other one can be installed.
pub async fn remove_web_server(session: &mut SshSession, kind: WebServerKind) -> Result<String> {
    // Package names differ per distribution (`apache2` on Debian/Ubuntu,
    // `httpd` on RHEL). Passing both to one package manager makes apt abort
    // with "Unable to locate package httpd", so use the per-distro lists.
    let service = match kind {
        WebServerKind::Apache => ServiceId::Apache,
        WebServerKind::Nginx => ServiceId::Nginx,
    };
    remove_package_lists(session, service.apt_packages(), service.rpm_packages()).await?;
    Ok(format!("Removed {} packages", kind.label()))
}

/// Detect which dashboard services are installed and their versions in a
/// single SSH round trip.
pub async fn detect_services(session: &mut SshSession) -> Result<Vec<ServiceStatus>> {
    let mut script =
        String::from("PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\n");
    for service in ServiceId::ALL {
        script.push_str(&format!(
            "out=$({probe}); line=$(printf '%s\\n' \"$out\" | head -n 1); \
             printf '%s\\t%s\\n' {id} \"$line\"\n",
            probe = service.probe(),
            id = sh_quote(service.id()),
        ));
    }
    let out = session.exec(&script).await?;
    let mut by_id = std::collections::HashMap::new();
    for line in out.stdout.lines() {
        if let Some((id, text)) = line.split_once('\t') {
            by_id.insert(id.trim(), text.trim());
        }
    }
    let mut statuses = Vec::with_capacity(ServiceId::ALL.len());
    for service in ServiceId::ALL {
        let text = by_id.get(service.id()).copied().unwrap_or("");
        let installed = !text.is_empty() && text != "NOT_INSTALLED";
        statuses.push(ServiceStatus {
            id: service,
            installed,
            version: if installed {
                text.to_string()
            } else {
                String::new()
            },
        });
    }
    Ok(statuses)
}

fn php_install_packages(
    web: Option<WebServerKind>,
) -> (&'static [&'static str], &'static [&'static str]) {
    match web {
        Some(WebServerKind::Apache) => (
            &[
                "php",
                "php-cli",
                "php-fpm",
                "php-mysql",
                "libapache2-mod-php",
            ],
            &["php", "php-cli", "php-fpm", "php-mysqlnd"],
        ),
        Some(WebServerKind::Nginx) | None => (
            &["php", "php-cli", "php-fpm", "php-mysql"],
            &["php", "php-cli", "php-fpm", "php-mysqlnd"],
        ),
    }
}

/// Install selected services, continuing after individual failures.
pub async fn install_services(
    session: &mut SshSession,
    services: &[ServiceId],
) -> Vec<InstallOutcome> {
    let mut outcomes = Vec::new();
    let needs_web = services.iter().any(|service| {
        matches!(
            service,
            ServiceId::Apache | ServiceId::Nginx | ServiceId::Php | ServiceId::PhpMyAdmin
        )
    });
    let web = if needs_web {
        webserver::detect(session).await.ok()
    } else {
        None
    };
    let chosen_web = web
        .as_ref()
        .and_then(|web| web.active())
        .map(|server| server.kind)
        .or_else(|| {
            if services.contains(&ServiceId::Apache) {
                Some(WebServerKind::Apache)
            } else if services.contains(&ServiceId::Nginx) {
                Some(WebServerKind::Nginx)
            } else {
                None
            }
        });
    let both_selected =
        services.contains(&ServiceId::Apache) && services.contains(&ServiceId::Nginx);
    let chosen_web = if both_selected { None } else { chosen_web };
    for service in services {
        if both_selected && matches!(service, ServiceId::Apache | ServiceId::Nginx) {
            outcomes.push(InstallOutcome {
                id: *service,
                ok: false,
                message: "Select only one web server: Apache or nginx.".into(),
            });
            continue;
        }
        if matches!(service, ServiceId::Apache | ServiceId::Nginx) && web.is_none() {
            outcomes.push(InstallOutcome {
                id: *service,
                ok: false,
                message:
                    "Could not detect the installed web server; refusing to install a second one."
                        .into(),
            });
            continue;
        }
        if *service == ServiceId::Apache && web.as_ref().is_some_and(|web| web.nginx.is_some()) {
            outcomes.push(InstallOutcome {
                id: *service,
                ok: false,
                message:
                    "nginx is already installed. Remove it from the Web Server page before installing Apache."
                        .into(),
            });
            continue;
        }
        if *service == ServiceId::Nginx && web.as_ref().is_some_and(|web| web.apache.is_some()) {
            outcomes.push(InstallOutcome {
                id: *service,
                ok: false,
                message:
                    "Apache is already installed. Remove it from the Web Server page before installing nginx."
                        .into(),
            });
            continue;
        }
        let result = match service {
            ServiceId::Php => {
                let (apt, rpm) = php_install_packages(chosen_web);
                install_package_lists(session, apt, rpm)
                    .await
                    .map(|_| "PHP runtime and extensions installed".to_string())
            }
            ServiceId::WpCli => install_wp_cli(session)
                .await
                .map(|_| "WP-CLI installed".to_string()),
            ServiceId::PhpMyAdmin => match chosen_web {
                Some(kind) => {
                    let name = match kind {
                        WebServerKind::Nginx => "nginx",
                        WebServerKind::Apache => "apache",
                    };
                    install_phpmyadmin(session, name)
                        .await
                        .map(|_| format!("phpMyAdmin installed for {name}"))
                }
                None => Err(Error::Invalid(
                    "Install Apache or nginx before phpMyAdmin.".into(),
                )),
            },
            _ => install_package_lists(session, service.apt_packages(), service.rpm_packages())
                .await
                .map(|_| format!("Installed {}", service.software())),
        };
        match result {
            Ok(message) => outcomes.push(InstallOutcome {
                id: *service,
                ok: true,
                message,
            }),
            Err(err) => outcomes.push(InstallOutcome {
                id: *service,
                ok: false,
                message: err.to_string(),
            }),
        }
    }
    outcomes
}

/// Uninstall selected services. Configuration and data files are kept.
pub async fn uninstall_services(
    session: &mut SshSession,
    services: &[ServiceId],
) -> Vec<InstallOutcome> {
    let mut outcomes = Vec::new();
    for service in services {
        let result = match service {
            ServiceId::WpCli => {
                let out = session
                    .sudo(
                        "p=$(command -v wp 2>/dev/null || true); if [ -n \"$p\" ]; then rm -f \"$p\"; fi",
                    )
                    .await;
                match out {
                    Ok(out) => SshSession::expect_ok(out, "remove WP-CLI")
                        .map(|_| "WP-CLI removed".to_string()),
                    Err(err) => Err(err),
                }
            }
            ServiceId::Apache => remove_web_server(session, WebServerKind::Apache).await,
            ServiceId::Nginx => remove_web_server(session, WebServerKind::Nginx).await,
            _ => remove_package_lists(session, service.apt_packages(), service.rpm_packages())
                .await
                .map(|_| {
                    format!(
                        "Removed {} packages; configuration and data were kept",
                        service.software()
                    )
                }),
        };
        match result {
            Ok(message) => outcomes.push(InstallOutcome {
                id: *service,
                ok: true,
                message,
            }),
            Err(err) => outcomes.push(InstallOutcome {
                id: *service,
                ok: false,
                message: err.to_string(),
            }),
        }
    }
    outcomes
}

/// Install phpMyAdmin using the distro package.
pub async fn install_phpmyadmin(session: &mut SshSession, webserver: &str) -> Result<()> {
    if !matches!(webserver, "apache" | "nginx") {
        return Err(Error::Invalid(format!(
            "unsupported webserver: {webserver}"
        )));
    }
    // Do not pull a recommended web server package (notably Apache) when the
    // user selected nginx. The nginx integration is written by RemotePanel.
    let cmd = "if command -v apt-get >/dev/null 2>&1; then \
                 apt-get -y update && \
                 DEBIAN_FRONTEND=noninteractive NEEDRESTART_MODE=a apt-get -y \
                   -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold \
                   --no-install-recommends install phpmyadmin; \
               elif command -v dnf >/dev/null 2>&1; then \
                 dnf -y --setopt=install_weak_deps=False install phpMyAdmin; \
               elif command -v yum >/dev/null 2>&1; then \
                 yum -y --setopt=install_weak_deps=False install phpMyAdmin; \
               else echo 'no supported package manager' >&2; exit 1; fi";
    SshSession::expect_ok(
        session.sudo_timeout(cmd, INSTALL_TIMEOUT).await?,
        "phpMyAdmin install",
    )?;
    Ok(())
}

/// Install Roundcube (complete tarball) into a web root.
pub async fn install_roundcube(
    session: &mut SshSession,
    webroot: &str,
    version: &str,
) -> Result<()> {
    if !is_safe_path(webroot) {
        return Err(Error::Invalid(format!("unsafe webroot: {webroot}")));
    }
    if version.is_empty()
        || version.len() > 32
        || !version.chars().all(|c| c.is_ascii_digit() || c == '.')
    {
        return Err(Error::Invalid(format!("invalid version: {version}")));
    }
    let url = format!(
        "https://github.com/roundcube/roundcubemail/releases/download/{version}/roundcubemail-{version}-complete.tar.gz"
    );
    // Optional pinned checksum: set GOPANEL_ROUNDCUBE_SHA256 to the release's
    // tarball SHA-256. HTTPS alone is not a substitute for a pinned digest.
    let verify = match std::env::var("GOPANEL_ROUNDCUBE_SHA256") {
        Ok(hash) if !hash.trim().is_empty() => {
            let hash = hash.trim().to_ascii_lowercase();
            if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(Error::Invalid(
                    "GOPANEL_ROUNDCUBE_SHA256 must be a 64-character hex digest".into(),
                ));
            }
            format!(
                "actual=$(sha256sum \"$t\" | awk '{{print $1}}'); \
                 [ \"$actual\" = {hash} ] || {{ echo 'roundcube checksum mismatch' >&2; exit 1; }}; ",
                hash = sh_quote(&hash),
            )
        }
        _ => String::new(),
    };
    let cmd = format!(
        "set -e; t=$(mktemp /tmp/roundcube.XXXXXX) || exit 1; \
         trap 'rm -f \"$t\"' EXIT; \
         curl -fsSL -o \"$t\" {url}; \
         {verify} \
         mkdir -p {webroot}; \
         tar -xzf \"$t\" -C {webroot} --strip-components=1; \
         (chown -R www-data:www-data {webroot} 2>/dev/null || chown -R apache:apache {webroot} 2>/dev/null || true)",
        webroot = sh_quote(webroot),
        url = sh_quote(&url),
        verify = verify,
    );
    SshSession::expect_ok(session.sudo(&cmd).await?, "install roundcube")?;
    Ok(())
}

/// Install WP-CLI to `/usr/local/bin/wp`, verifying the published SHA-512.
pub async fn install_wp_cli(session: &mut SshSession) -> Result<()> {
    let cmd = "set -e; t=$(mktemp /tmp/wp-cli.XXXXXX) || exit 1; \
               trap 'rm -f \"$t\"' EXIT; \
               curl -fsSL -o \"$t\" \
                 https://raw.githubusercontent.com/wp-cli/builds/gh-pages/phar/wp-cli.phar; \
               expected=$(curl -fsSL \
                 https://raw.githubusercontent.com/wp-cli/builds/gh-pages/phar/wp-cli.phar.sha512 \
                 | awk '{print $1}'); \
               actual=$(sha512sum \"$t\" | awk '{print $1}'); \
               [ -n \"$expected\" ] && [ \"$expected\" = \"$actual\" ] \
                 || { echo 'wp-cli checksum mismatch' >&2; exit 1; }; \
               install -m 755 \"$t\" /usr/local/bin/wp; \
               /usr/local/bin/wp --info | head -1";
    SshSession::expect_ok(session.sudo(cmd).await?, "install wp-cli")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_ids_roundtrip() {
        for service in ServiceId::ALL {
            assert_eq!(ServiceId::from_id(service.id()), Some(service));
            assert!(!service.label().is_empty());
            assert!(!service.software().is_empty());
            assert!(!service.category().is_empty());
        }
    }

    #[test]
    fn php_packages_follow_the_selected_web_server() {
        let (apache, _) = php_install_packages(Some(WebServerKind::Apache));
        let (nginx, _) = php_install_packages(Some(WebServerKind::Nginx));
        assert!(apache.contains(&"libapache2-mod-php"));
        assert!(!nginx.contains(&"libapache2-mod-php"));
        assert!(nginx.contains(&"php-fpm"));
    }

    #[test]
    fn package_lists_are_present() {
        for service in ServiceId::ALL {
            if matches!(service, ServiceId::WpCli) {
                continue;
            }
            assert!(
                !service.apt_packages().is_empty(),
                "missing apt packages for {}",
                service.id()
            );
            assert!(
                !service.rpm_packages().is_empty(),
                "missing rpm packages for {}",
                service.id()
            );
            for package in service.apt_packages().iter().chain(service.rpm_packages()) {
                assert!(is_safe_token(package), "unsafe package name {package}");
            }
        }
    }
}
