//! End-to-end website provisioning for the Site Wizard.
//!
//! A plan creates an Apache or nginx virtual host, scaffolds the document root,
//! and for Node sites installs a small systemd service and reverse proxy.

use crate::error::{Error, Result};
use crate::exec::{CommandBuilder, FILE_SEPARATOR, sh_quote};
use crate::model::Site;
use crate::service::webserver::{self, WebServerKind};
use crate::service::{apache, is_email, is_safe_domain, is_safe_path, nginx, php};
use crate::ssh::SshSession;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SiteKind {
    #[default]
    Static,
    Php,
    Node,
}

impl SiteKind {
    pub fn label(self) -> &'static str {
        match self {
            SiteKind::Static => "Static HTML",
            SiteKind::Php => "PHP",
            SiteKind::Node => "Node.js",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            SiteKind::Static => "static",
            SiteKind::Php => "php",
            SiteKind::Node => "node",
        }
    }

    pub fn from_id(value: &str) -> Option<Self> {
        match value {
            "static" => Some(SiteKind::Static),
            "php" => Some(SiteKind::Php),
            "node" => Some(SiteKind::Node),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SslMode {
    #[default]
    SelfSigned,
    LetsEncrypt,
}

impl SslMode {
    pub fn label(self) -> &'static str {
        match self {
            SslMode::SelfSigned => "Self-signed",
            SslMode::LetsEncrypt => "Let's Encrypt",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            SslMode::SelfSigned => "self-signed",
            SslMode::LetsEncrypt => "letsencrypt",
        }
    }

    pub fn from_id(value: &str) -> Option<Self> {
        match value {
            "self-signed" => Some(SslMode::SelfSigned),
            "letsencrypt" => Some(SslMode::LetsEncrypt),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SitePlan {
    pub domain: String,
    pub directory: String,
    pub kind: SiteKind,
    /// Empty means "use the newest installed PHP".
    pub php_version: String,
    pub node_port: u16,
    pub ssl: SslMode,
    pub email: String,
}

impl SitePlan {
    pub fn new(domain: impl Into<String>, directory: impl Into<String>) -> Self {
        Self {
            domain: domain.into(),
            directory: directory.into(),
            kind: SiteKind::Static,
            php_version: String::new(),
            node_port: 3000,
            ssl: SslMode::SelfSigned,
            email: String::new(),
        }
    }
}

pub fn normalize_domain(input: &str) -> String {
    let mut domain = input.trim().to_ascii_lowercase();
    for prefix in ["https://", "http://"] {
        if let Some(rest) = domain.strip_prefix(prefix) {
            domain = rest.to_string();
        }
    }
    domain = domain
        .split('/')
        .next()
        .unwrap_or("")
        .trim_end_matches('.')
        .to_string();
    domain
}

pub fn validate_domain(input: &str) -> Result<String> {
    let domain = normalize_domain(input);
    if domain.is_empty()
        || domain.contains('*')
        || domain.contains(':')
        || !is_safe_domain(&domain)
        || !domain.contains('.')
    {
        return Err(Error::Invalid(
            "enter a valid domain such as example.com".into(),
        ));
    }
    Ok(domain)
}

pub fn validate_directory(input: &str) -> Result<String> {
    let directory = input.trim().trim_end_matches('/').to_string();
    if directory.is_empty() || !is_safe_path(&directory) || directory == "/" {
        return Err(Error::Invalid(
            "enter an absolute directory such as /var/www/example.com".into(),
        ));
    }
    let allowed = ["/var/www/", "/srv/", "/home/", "/opt/"];
    if !allowed.iter().any(|prefix| directory.starts_with(prefix)) {
        return Err(Error::Invalid(
            "the site directory must be under /var/www, /srv, /home, or /opt".into(),
        ));
    }
    Ok(directory)
}

pub async fn create_site(session: &mut SshSession, plan: &SitePlan) -> Result<String> {
    let domain = validate_domain(&plan.domain)?;
    let directory = validate_directory(&plan.directory)?;
    let web = webserver::detect(session).await?;
    let server = web
        .active()
        .ok_or_else(|| Error::NotFound("no Apache or nginx installation".into()))?;
    let server_kind = server.kind;

    let php = if plan.kind == SiteKind::Php {
        Some(prepare_php(session, server_kind, &plan.php_version).await?)
    } else {
        None
    };
    let node = if plan.kind == SiteKind::Node {
        Some(prepare_node(session, plan.node_port).await?)
    } else {
        None
    };

    create_directory(session, &directory).await?;
    match plan.kind {
        SiteKind::Static => {
            write_index(
                session,
                &directory,
                "index.html",
                &format!(
                    "<!doctype html>\n<html><head><meta charset=\"utf-8\"><title>{domain}</title></head>\n<body><h1>{domain}</h1><p>Your static site is ready.</p></body></html>\n"
                ),
            )
            .await?;
        }
        SiteKind::Php => {
            let version = php.as_ref().map(|php| php.version.as_str()).unwrap_or("");
            write_index(
                session,
                &directory,
                "index.php",
                &format!(
                    "<?php\necho '<!doctype html><html><head><meta charset=\"utf-8\"><title>{domain}</title></head><body>';\necho '<h1>{domain}</h1><p>PHP {version} is ready.</p>';\necho '</body></html>';\n"
                ),
            )
            .await?;
            let user = web_user(session).await?;
            chown_directory(session, &directory, &user).await?;
        }
        SiteKind::Node => {
            let node = node.as_ref().expect("node prepared");
            write_node_files(session, &directory, &domain, &node.user, node.port).await?;
            install_node_service(session, &domain, &directory, node).await?;
        }
    }

    let vhost_name = format!("{domain}.conf");
    let content = vhost_content(
        session,
        server_kind,
        &domain,
        &directory,
        plan.kind,
        php.as_ref().map(|php| php.socket.as_str()),
        node.as_ref().map(|node| node.port),
        80,
        None,
    )
    .await?;

    if server_kind == WebServerKind::Apache && plan.kind == SiteKind::Node {
        enable_apache_proxy(session).await?;
    }

    if let Err(err) = apply_vhost(session, server_kind, &vhost_name, &content).await {
        if plan.kind == SiteKind::Node {
            stop_node_service(session, &domain).await;
        }
        return Err(err);
    }

    let ssl_result = configure_ssl(
        session,
        server_kind,
        &domain,
        &directory,
        plan,
        php.as_ref().map(|php| php.socket.as_str()),
        node.as_ref().map(|node| node.port),
    )
    .await;

    // The site exists (vhost, files, service) even when SSL fails — commonly
    // because DNS does not point at the server yet. Report success with a
    // warning so the caller records the site and SSL can be retried from
    // Manage Site, instead of leaving an untracked site behind.
    let ssl_note = match ssl_result {
        Ok(()) => String::new(),
        Err(err) => format!(
            "\nWARNING: the site is live over HTTP only — SSL setup failed: {err}\n\
             Fix the cause (for Let's Encrypt, point DNS at this server) and retry from Manage Site > SSL."
        ),
    };
    let scheme = if ssl_note.is_empty() { "https" } else { "http" };

    Ok(format!(
        "Created {} at {scheme}://{domain}\nDirectory: {directory}\nWeb server: {}\nSSL: {}\n{}{ssl_note}",
        plan.kind.label(),
        server_kind.label(),
        plan.ssl.label(),
        match plan.kind {
            SiteKind::Static => "Scaffolded index.html".to_string(),
            SiteKind::Php => format!(
                "PHP {} with index.php",
                php.as_ref().map(|php| php.version.as_str()).unwrap_or("")
            ),
            SiteKind::Node => format!(
                "Node service {} listening on 127.0.0.1:{}",
                service_unit(&domain),
                node.as_ref()
                    .map(|node| node.port)
                    .unwrap_or(plan.node_port)
            ),
        }
    ))
}

struct PhpRuntime {
    version: String,
    socket: String,
}

async fn prepare_php(
    session: &mut SshSession,
    server: WebServerKind,
    requested: &str,
) -> Result<PhpRuntime> {
    let versions = php::list_versions(session).await?;
    if versions.is_empty() {
        return Err(Error::NotFound(
            "PHP is not installed; install PHP from the Services screen".into(),
        ));
    }
    let version = if requested.trim().is_empty() {
        versions.last().cloned().unwrap_or_default()
    } else {
        let requested = requested.trim();
        if versions.iter().any(|version| version == requested) {
            requested.to_string()
        } else {
            return Err(Error::Invalid(format!("PHP {requested} is not installed")));
        }
    };
    match server {
        WebServerKind::Nginx => {
            let socket = php_fpm_socket(session, &version).await?;
            Ok(PhpRuntime { version, socket })
        }
        WebServerKind::Apache => {
            let out = session
                .sudo("apache2ctl -M 2>/dev/null || httpd -M 2>/dev/null")
                .await?;
            if !out.ok()
                || !out
                    .stdout
                    .lines()
                    .any(|line| line.contains("php") && line.contains("_module"))
            {
                return Err(Error::NotFound(
                    "the Apache PHP module is not enabled; install PHP for Apache from Services"
                        .into(),
                ));
            }
            Ok(PhpRuntime {
                version,
                socket: String::new(),
            })
        }
    }
}

async fn php_fpm_socket(session: &mut SshSession, version: &str) -> Result<String> {
    let compact = version.replace('.', "");
    let candidates = [
        format!("/run/php/php{version}-fpm.sock"),
        format!("/var/run/php/php{version}-fpm.sock"),
        format!("/run/php-fpm/php{compact}.sock"),
        "/run/php-fpm/www.sock".to_string(),
        "/var/run/php-fpm/www.sock".to_string(),
    ];
    for socket in candidates {
        let out = session
            .sudo(&format!("test -S {} && echo yes", sh_quote(&socket)))
            .await?;
        if out.stdout.trim() == "yes" {
            return Ok(socket);
        }
    }
    Err(Error::NotFound(format!(
        "PHP-FPM socket for PHP {version} was not found; install php-fpm"
    )))
}

async fn web_user(session: &mut SshSession) -> Result<String> {
    for candidate in ["www-data", "apache", "nginx"] {
        let out = session
            .exec(&format!("id -u {} 2>/dev/null", sh_quote(candidate)))
            .await?;
        if out.ok() && !out.stdout.trim().is_empty() {
            return Ok(candidate.to_string());
        }
    }
    Err(Error::NotFound(
        "no www-data/apache/nginx service user was found".into(),
    ))
}

async fn chown_directory(session: &mut SshSession, directory: &str, user: &str) -> Result<()> {
    let cmd = format!(
        "chown -R {}:{} {}",
        sh_quote(user),
        sh_quote(user),
        sh_quote(directory)
    );
    SshSession::expect_ok(session.sudo(&cmd).await?, "set site ownership").map(|_| ())
}

struct NodeRuntime {
    node: String,
    user: String,
    port: u16,
}

async fn prepare_node(session: &mut SshSession, port: u16) -> Result<NodeRuntime> {
    if port == 0 {
        return Err(Error::Invalid("choose a port between 1 and 65535".into()));
    }
    let out = session
        .exec("PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin; command -v node 2>/dev/null")
        .await?;
    let node = out.stdout.trim().to_string();
    if node.is_empty() || !is_safe_path(&node) {
        return Err(Error::NotFound(
            "Node.js is not installed; install it from Services".into(),
        ));
    }
    let mut user = None;
    for candidate in ["www-data", "apache", "nginx"] {
        let out = session
            .exec(&format!("id -u {} 2>/dev/null", sh_quote(candidate)))
            .await?;
        if out.ok() && !out.stdout.trim().is_empty() {
            user = Some(candidate.to_string());
            break;
        }
    }
    let user = user
        .ok_or_else(|| Error::NotFound("no www-data/apache/nginx service user was found".into()))?;
    Ok(NodeRuntime { node, user, port })
}

async fn create_directory(session: &mut SshSession, directory: &str) -> Result<()> {
    let cmd = format!(
        "mkdir -p {dir} && chmod 755 {dir}",
        dir = sh_quote(directory)
    );
    SshSession::expect_ok(session.sudo(&cmd).await?, "create site directory").map(|_| ())
}

async fn write_index(
    session: &mut SshSession,
    directory: &str,
    name: &str,
    content: &str,
) -> Result<()> {
    let path = format!("{directory}/{name}");
    let exists = session
        .sudo(&format!("test -e {} && echo yes", sh_quote(&path)))
        .await?;
    if exists.stdout.trim() == "yes" {
        return Ok(());
    }
    session
        .write_file_root(&path, content.as_bytes(), 0o644)
        .await
}

async fn write_node_files(
    session: &mut SshSession,
    directory: &str,
    domain: &str,
    user: &str,
    port: u16,
) -> Result<()> {
    let package = format!(
        "{{\n  \"name\": \"{}\",\n  \"version\": \"1.0.0\",\n  \"private\": true,\n  \"scripts\": {{ \"start\": \"node server.js\" }}\n}}\n",
        slug(domain)
    );
    let server = format!(
        "const http = require('http');\n\
         const port = Number(process.env.PORT) || {port};\n\
         const server = http.createServer((req, res) => {{\n\
           res.writeHead(200, {{ 'Content-Type': 'text/plain; charset=utf-8' }});\n\
           res.end('Hello from {domain}\\n');\n\
         }});\n\
         server.listen(port, '127.0.0.1', () => console.log(`Listening on ${{port}}`));\n"
    );
    write_index(session, directory, "package.json", &package).await?;
    write_index(session, directory, "server.js", &server).await?;
    let cmd = format!(
        "chown -R {}:{} {}",
        sh_quote(user),
        sh_quote(user),
        sh_quote(directory)
    );
    SshSession::expect_ok(session.sudo(&cmd).await?, "set site ownership")?;
    let npm = session
        .exec("PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin; command -v npm 2>/dev/null")
        .await?;
    if npm.stdout.trim().is_empty() {
        return Err(Error::NotFound(
            "npm is not installed; install Node.js/npm from Services".into(),
        ));
    }
    let cmd = format!(
        "cd {} && npm install --omit=dev --no-audit --no-fund",
        sh_quote(directory)
    );
    SshSession::expect_ok(
        session.sudo_as(user, &cmd).await?,
        "install Node dependencies",
    )
    .map(|_| ())
}

async fn install_node_service(
    session: &mut SshSession,
    domain: &str,
    directory: &str,
    node: &NodeRuntime,
) -> Result<()> {
    let unit = service_unit(domain);
    let unit_path = format!("/etc/systemd/system/{unit}");
    let content = format!(
        "[Unit]\n\
         Description=RemotePanel site {domain}\n\
         After=network.target\n\n\
         [Service]\n\
         Type=simple\n\
         User={user}\n\
         WorkingDirectory=\"{directory}\"\n\
         Environment=PORT={port}\n\
         ExecStart=\"{node}\" server.js\n\
         Restart=always\n\
         RestartSec=3\n\n\
         [Install]\n\
         WantedBy=multi-user.target\n",
        user = node.user,
        directory = directory,
        port = node.port,
        node = node.node,
    );
    session
        .write_file_root(&unit_path, content.as_bytes(), 0o644)
        .await?;
    let cmd = format!(
        "systemctl daemon-reload && systemctl enable {} && systemctl restart {}",
        sh_quote(&unit),
        sh_quote(&unit)
    );
    if let Err(err) = SshSession::expect_ok(session.sudo(&cmd).await?, "start node service") {
        stop_node_service(session, domain).await;
        return Err(err);
    }
    let active = session
        .sudo(&format!("systemctl is-active --quiet {}", sh_quote(&unit)))
        .await?;
    if !active.ok() {
        let status = session
            .sudo(&format!(
                "systemctl status --no-pager --lines=20 {}",
                sh_quote(&unit)
            ))
            .await
            .map(|out| out.detail())
            .unwrap_or_default();
        stop_node_service(session, domain).await;
        return Err(Error::Command {
            exit_code: 1,
            stderr: format!("Node service failed to start. {status}"),
        });
    }
    Ok(())
}

async fn stop_node_service(session: &mut SshSession, domain: &str) {
    let unit = service_unit(domain);
    let _ = session
        .sudo(&format!(
            "systemctl disable --now {} 2>/dev/null || true",
            sh_quote(&unit)
        ))
        .await;
}

fn service_unit(domain: &str) -> String {
    format!("gopanel-site-{}.service", slug(domain))
}

fn slug(domain: &str) -> String {
    domain
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

async fn enable_apache_proxy(session: &mut SshSession) -> Result<()> {
    let base = apache::base_dir(session).await?;
    if base.ends_with("apache2") {
        session
            .sudo("a2enmod proxy proxy_http >/dev/null 2>&1 || true")
            .await?;
    } else {
        let out = session.sudo("httpd -M 2>/dev/null").await?;
        if !out.ok()
            || !out.stdout.contains("proxy_module")
            || !out.stdout.contains("proxy_http_module")
        {
            return Err(Error::NotFound(
                "enable Apache mod_proxy and mod_proxy_http for Node sites".into(),
            ));
        }
    }
    Ok(())
}

async fn configure_ssl(
    session: &mut SshSession,
    server: WebServerKind,
    domain: &str,
    directory: &str,
    plan: &SitePlan,
    php_socket: Option<&str>,
    node_port: Option<u16>,
) -> Result<()> {
    match plan.ssl {
        SslMode::SelfSigned => {
            ensure_ssl_module(session, server).await?;
            let (cert, key) = create_self_signed(session, domain).await?;
            let ssl_name = format!("{domain}-ssl.conf");
            let ssl_content = vhost_content(
                session,
                server,
                domain,
                directory,
                plan.kind,
                php_socket,
                node_port,
                443,
                Some((cert.as_str(), key.as_str())),
            )
            .await?;
            apply_vhost(session, server, &ssl_name, &ssl_content).await
        }
        SslMode::LetsEncrypt => {
            issue_letsencrypt(session, server, domain, &plan.email, directory).await
        }
    }
}

async fn apply_vhost(
    session: &mut SshSession,
    server: WebServerKind,
    name: &str,
    content: &str,
) -> Result<()> {
    match server {
        WebServerKind::Apache => {
            apache::write_vhost(session, name, content).await?;
            apache::enable_vhost(session, name).await?;
            // Graceful reload keeps the server's other sites serving.
            apache::reload(session).await?;
        }
        WebServerKind::Nginx => {
            nginx::write_vhost(session, name, content).await?;
            nginx::enable_vhost(session, name).await?;
            nginx::reload(session).await?;
        }
    }
    Ok(())
}

async fn ensure_ssl_module(session: &mut SshSession, server: WebServerKind) -> Result<()> {
    if server != WebServerKind::Apache {
        return Ok(());
    }
    let base = apache::base_dir(session).await?;
    if base.ends_with("apache2") {
        session.sudo("a2enmod ssl >/dev/null 2>&1 || true").await?;
        return Ok(());
    }
    let out = session.sudo("httpd -M 2>/dev/null").await?;
    if !out.ok() || !out.stdout.contains("ssl_module") {
        return Err(Error::NotFound(
            "enable Apache mod_ssl before creating a self-signed HTTPS site".into(),
        ));
    }
    Ok(())
}

async fn create_self_signed(session: &mut SshSession, domain: &str) -> Result<(String, String)> {
    let cert = format!("/etc/ssl/certs/{domain}.crt");
    let key = format!("/etc/ssl/private/{domain}.key");
    let subject = format!("/CN={domain}");
    let san = format!("subjectAltName=DNS:{domain}");
    let cmd = format!(
        "mkdir -p /etc/ssl/certs /etc/ssl/private && \
         openssl req -x509 -nodes -newkey rsa:2048 -days 365 \
           -keyout {key} -out {cert} -subj {subject} -addext {san} && \
         chmod 600 {key} && chmod 644 {cert}",
        key = sh_quote(&key),
        cert = sh_quote(&cert),
        subject = sh_quote(&subject),
        san = sh_quote(&san),
    );
    SshSession::expect_ok(session.sudo(&cmd).await?, "create self-signed certificate")?;
    Ok((cert, key))
}

async fn issue_letsencrypt(
    session: &mut SshSession,
    server: WebServerKind,
    domain: &str,
    email: &str,
    _directory: &str,
) -> Result<()> {
    let email = email.trim();
    if !is_email(email) {
        return Err(Error::Invalid(
            "a valid email is required for Let's Encrypt".into(),
        ));
    }
    let plugin = match server {
        WebServerKind::Apache => "--apache",
        WebServerKind::Nginx => "--nginx",
    };
    let cmd = format!(
        "certbot {plugin} -d {domain} --non-interactive --agree-tos --email {email} --redirect --keep-until-expiring",
        domain = sh_quote(domain),
        email = sh_quote(email),
    );
    let out = session
        .sudo_timeout(&cmd, std::time::Duration::from_secs(10 * 60))
        .await?;
    if !out.ok() {
        return Err(Error::Command {
            exit_code: out.exit_code,
            stderr: format!("certbot: {}", out.detail()),
        });
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn vhost_content(
    session: &mut SshSession,
    server: WebServerKind,
    domain: &str,
    directory: &str,
    kind: SiteKind,
    php_socket: Option<&str>,
    node_port: Option<u16>,
    port: u16,
    ssl: Option<(&str, &str)>,
) -> Result<String> {
    match server {
        WebServerKind::Apache => {
            let base = apache::base_dir(session).await?;
            let log_dir = if base.ends_with("apache2") {
                "/var/log/apache2"
            } else {
                "/var/log/httpd"
            };
            let suffix = if port == 443 { "-ssl" } else { "" };
            let mut content = format!(
                "<VirtualHost *:{port}>\n\
                   ServerName {domain}\n\
                   DocumentRoot \"{directory}\"\n\
                   <Directory \"{directory}\">\n\
                     Options -Indexes +FollowSymLinks\n\
                     AllowOverride All\n\
                     Require all granted\n\
                   </Directory>\n\
                   ErrorLog {log_dir}/{domain}{suffix}-error.log\n\
                   CustomLog {log_dir}/{domain}{suffix}-access.log combined\n",
                directory = directory,
                log_dir = log_dir,
            );
            if let Some((cert, key)) = ssl {
                content.push_str(&format!(
                    "  SSLEngine on\n  SSLCertificateFile {cert}\n  SSLCertificateKeyFile {key}\n"
                ));
            }
            match kind {
                SiteKind::Static => {}
                SiteKind::Php => {
                    content.push_str(
                        "  <FilesMatch \\.php$>\n    SetHandler application/x-httpd-php\n  </FilesMatch>\n",
                    );
                }
                SiteKind::Node => {
                    let port = node_port.unwrap_or(3000);
                    content.push_str(&format!(
                        "  ProxyPreserveHost On\n  ProxyPass / http://127.0.0.1:{port}/\n  ProxyPassReverse / http://127.0.0.1:{port}/\n"
                    ));
                }
            }
            content.push_str("</VirtualHost>\n");
            Ok(content)
        }
        WebServerKind::Nginx => {
            let suffix = if port == 443 { "-ssl" } else { "" };
            let listen = if ssl.is_some() {
                format!("listen {port} ssl;")
            } else {
                format!("listen {port};")
            };
            let mut content = format!(
                "server {{\n\
                   {listen}\n\
                   server_name {domain};\n\
                   root \"{directory}\";\n\
                   access_log /var/log/nginx/{domain}{suffix}.access.log;\n\
                   error_log /var/log/nginx/{domain}{suffix}.error.log;\n",
                directory = directory,
            );
            if let Some((cert, key)) = ssl {
                content.push_str(&format!(
                    "  ssl_certificate {cert};\n  ssl_certificate_key {key};\n"
                ));
            }
            match kind {
                SiteKind::Static => {
                    content.push_str(
                        "  index index.html;\n  location / { try_files $uri $uri/ =404; }\n",
                    );
                }
                SiteKind::Php => {
                    let socket = php_socket.ok_or_else(|| {
                        Error::Invalid("PHP-FPM socket is required for a PHP site".into())
                    })?;
                    content.push_str(&format!(
                        "  index index.php index.html;\n\
                         location / {{ try_files $uri $uri/ /index.php?$query_string; }}\n\
                         location ~ \\.php$ {{\n\
                           include fastcgi_params;\n\
                           fastcgi_param SCRIPT_FILENAME $document_root$fastcgi_script_name;\n\
                           fastcgi_pass unix:{socket};\n\
                         }}\n"
                    ));
                }
                SiteKind::Node => {
                    let port = node_port.unwrap_or(3000);
                    content.push_str(&format!(
                        "  location / {{\n\
                           proxy_pass http://127.0.0.1:{port};\n\
                           proxy_http_version 1.1;\n\
                           proxy_set_header Host $host;\n\
                           proxy_set_header X-Real-IP $remote_addr;\n\
                           proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;\n\
                           proxy_set_header X-Forwarded-Proto $scheme;\n\
                         }}\n"
                    ));
                }
            }
            content.push_str("}\n");
            Ok(content)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteFile {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
}

fn site_dir(site: &Site) -> Result<String> {
    validate_directory(&site.directory)
}

fn site_path(site: &Site, relative: &str) -> Result<String> {
    let directory = site_dir(site)?;
    let relative = relative.trim().trim_start_matches('/');
    if relative.is_empty() {
        return Err(Error::Invalid("a file path is required".into()));
    }
    if relative
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(Error::Invalid("invalid relative path".into()));
    }
    let path = format!("{directory}/{relative}");
    if !is_safe_path(&path) || !path.starts_with(&format!("{directory}/")) {
        return Err(Error::Invalid("path escapes the site directory".into()));
    }
    Ok(path)
}

/// Verify on the server that `path` still resolves inside the site
/// directory once symlinks are followed.
///
/// File operations run as root, but the site directory is writable by the
/// web user. Without this check a symlink planted by a compromised web app
/// (`uploads -> /etc`) would make the panel read, overwrite, or delete
/// system files on the operator's behalf.
async fn ensure_inside(session: &mut SshSession, site: &Site, path: &str) -> Result<()> {
    let directory = site_dir(site)?;
    let cmd = format!(
        "d=$(realpath -e -- {dir}) || exit 1; p=$(realpath -m -- {path}) || exit 1; \
         case \"$p\" in \"$d\"|\"$d\"/*) echo inside ;; *) echo outside ;; esac",
        dir = sh_quote(&directory),
        path = sh_quote(path),
    );
    let out = session.sudo(&cmd).await?;
    if out.ok() && out.stdout.trim() == "inside" {
        Ok(())
    } else {
        Err(Error::Invalid(format!(
            "{path} resolves outside the site directory (symbolic link?); refusing"
        )))
    }
}

/// Parent directory of an absolute path.
fn parent_of(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some(("", _)) | None => "/",
        Some((parent, _)) => parent,
    }
}

/// Stricter check before recursively deleting a site's document root: the
/// directory must sit below a web root (`/var/www/<site>`, `/srv/<site>`,
/// `/opt/<site>`) or below a user's home (`/home/<user>/<site>`), never be a
/// home directory itself.
fn check_deletable_directory(directory: &str) -> Result<()> {
    let rules = [("/var/www/", 1), ("/srv/", 1), ("/opt/", 1), ("/home/", 2)];
    let ok = rules.iter().any(|(prefix, min)| {
        directory
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.split('/').filter(|part| !part.is_empty()).count() >= *min)
    });
    if ok {
        Ok(())
    } else {
        Err(Error::Invalid(format!(
            "refusing to delete {directory}: delete it manually if this is really the site's own directory"
        )))
    }
}

pub async fn list_files(
    session: &mut SshSession,
    site: &Site,
    subdir: &str,
) -> Result<Vec<SiteFile>> {
    let directory = site_dir(site)?;
    let relative = subdir.trim().trim_start_matches('/');
    let path = if relative.is_empty() {
        directory.clone()
    } else {
        site_path(site, relative)?
    };
    ensure_inside(session, site, &path).await?;
    let cmd = format!(
        "if [ -d {path} ]; then find {path} -mindepth 1 -maxdepth 1 -printf '%y\\t%f\\t%s\\n'; \
         else echo missing >&2; exit 1; fi",
        path = sh_quote(&path)
    );
    let out = session.sudo(&cmd).await?;
    let out = SshSession::expect_ok(out, "list site files")?;
    let mut files = Vec::new();
    for line in out.stdout.lines() {
        let mut parts = line.splitn(3, '\t');
        let kind = parts.next().unwrap_or("");
        let name = parts.next().unwrap_or("");
        let size = parts.next().unwrap_or("0").parse::<u64>().unwrap_or(0);
        if name.is_empty() || name == "." || name == ".." {
            continue;
        }
        files.push(SiteFile {
            name: name.to_string(),
            is_dir: kind == "d",
            size,
        });
    }
    files.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
    Ok(files)
}

pub async fn read_site_file(
    session: &mut SshSession,
    site: &Site,
    relative: &str,
) -> Result<Vec<u8>> {
    let path = site_path(site, relative)?;
    ensure_inside(session, site, &path).await?;
    let out = session
        .sudo(&CommandBuilder::new().read_file(&path))
        .await?;
    if !out.ok() {
        return Err(Error::Command {
            exit_code: out.exit_code,
            stderr: format!("read site file: {}", out.detail()),
        });
    }
    out.decode_base64_bytes(FILE_SEPARATOR)
}

pub async fn upload_site_file(
    session: &mut SshSession,
    site: &Site,
    relative: &str,
    bytes: &[u8],
) -> Result<()> {
    let path = site_path(site, relative)?;
    // Check the parent: the final component is replaced by `mv`, which
    // replaces a symlink rather than following it.
    ensure_inside(session, site, parent_of(&path)).await?;
    if let Some((parent, _)) = path.rsplit_once('/')
        && parent != site_dir(site)?
    {
        SshSession::expect_ok(
            session
                .sudo(&format!("mkdir -p {}", sh_quote(parent)))
                .await?,
            "create upload directory",
        )?;
    }
    session.write_file_root(&path, bytes, 0o644).await?;
    if let Ok(user) = web_user(session).await {
        let _ = session
            .sudo(&format!(
                "chown {}:{} {}",
                sh_quote(&user),
                sh_quote(&user),
                sh_quote(&path)
            ))
            .await;
    }
    Ok(())
}

pub async fn delete_site_path(session: &mut SshSession, site: &Site, relative: &str) -> Result<()> {
    let path = site_path(site, relative)?;
    // `rm` does not follow a final symlink, but intermediate ones would be.
    ensure_inside(session, site, parent_of(&path)).await?;
    SshSession::expect_ok(
        session.sudo(&format!("rm -rf {}", sh_quote(&path))).await?,
        "delete site file",
    )
    .map(|_| ())
}

fn site_server(site: &Site) -> Result<WebServerKind> {
    match site.web_server.as_str() {
        "apache" => Ok(WebServerKind::Apache),
        "nginx" => Ok(WebServerKind::Nginx),
        other => Err(Error::Invalid(format!("unknown web server: {other}"))),
    }
}

async fn remove_vhost(session: &mut SshSession, server: WebServerKind, name: &str) {
    match server {
        WebServerKind::Apache => {
            let _ = apache::disable_vhost(session, name).await;
            if let Ok(base) = apache::base_dir(session).await {
                let _ = session
                    .sudo(&format!(
                        "rm -f {base}/sites-available/{name} {base}/sites-enabled/{name} {base}/conf.d/{name}",
                        base = sh_quote(&base),
                        name = sh_quote(name)
                    ))
                    .await;
            }
        }
        WebServerKind::Nginx => {
            let _ = nginx::disable_vhost(session, name).await;
            let _ = session
                .sudo(&format!(
                    "rm -f /etc/nginx/sites-available/{name} /etc/nginx/sites-enabled/{name} /etc/nginx/conf.d/{name}",
                    name = sh_quote(name)
                ))
                .await;
        }
    }
}

pub async fn delete_site(
    session: &mut SshSession,
    site: &Site,
    delete_files: bool,
) -> Result<String> {
    let server = site_server(site)?;
    let domain = validate_domain(&site.domain)?;
    let directory = site_dir(site)?;
    if delete_files {
        check_deletable_directory(&directory)?;
    }
    remove_vhost(session, server, &format!("{domain}.conf")).await;
    remove_vhost(session, server, &format!("{domain}-ssl.conf")).await;

    let unit = format!("gopanel-site-{}.service", slug(&domain));
    let _ = session
        .sudo(&format!(
            "systemctl disable --now {} 2>/dev/null || true",
            sh_quote(&unit)
        ))
        .await;
    let _ = session
        .sudo(&format!(
            "rm -f /etc/systemd/system/{} && systemctl daemon-reload",
            sh_quote(&unit)
        ))
        .await;

    let _ = session
        .sudo(&format!(
            "rm -f /etc/ssl/certs/{domain}.crt /etc/ssl/private/{domain}.key"
        ))
        .await;
    let _ = session
        .sudo(&format!(
            "certbot delete --cert-name {} --non-interactive 2>/dev/null || true",
            sh_quote(&domain)
        ))
        .await;

    if delete_files {
        SshSession::expect_ok(
            session
                .sudo(&format!("rm -rf {}", sh_quote(&directory)))
                .await?,
            "delete site directory",
        )?;
    }

    match server {
        WebServerKind::Apache => {
            if apache::test_config(session).await.is_ok() {
                let _ = apache::reload(session).await;
            }
        }
        WebServerKind::Nginx => {
            if nginx::test_config(session).await.is_ok() {
                let _ = nginx::reload(session).await;
            }
        }
    }
    Ok(if delete_files {
        format!("Deleted {domain} and its files")
    } else {
        format!("Deleted {domain}; files kept at {directory}")
    })
}

pub async fn reconfigure_ssl(
    session: &mut SshSession,
    site: &Site,
    ssl: SslMode,
    email: &str,
) -> Result<String> {
    let server = site_server(site)?;
    let domain = validate_domain(&site.domain)?;
    let directory = site_dir(site)?;
    let kind =
        SiteKind::from_id(&site.kind).ok_or_else(|| Error::Invalid("unknown site type".into()))?;
    let php = if kind == SiteKind::Php {
        Some(prepare_php(session, server, &site.php_version).await?)
    } else {
        None
    };
    let http = vhost_content(
        session,
        server,
        &domain,
        &directory,
        kind,
        php.as_ref().map(|php| php.socket.as_str()),
        (kind == SiteKind::Node).then_some(site.node_port),
        80,
        None,
    )
    .await?;
    apply_vhost(session, server, &format!("{domain}.conf"), &http).await?;
    remove_vhost(session, server, &format!("{domain}-ssl.conf")).await;

    match ssl {
        SslMode::SelfSigned => {
            if site.ssl_mode == SslMode::LetsEncrypt.id() {
                let _ = session
                    .sudo(&format!(
                        "certbot delete --cert-name {} --non-interactive 2>/dev/null || true",
                        sh_quote(&domain)
                    ))
                    .await;
            }
            ensure_ssl_module(session, server).await?;
            let (cert, key) = create_self_signed(session, &domain).await?;
            let ssl_content = vhost_content(
                session,
                server,
                &domain,
                &directory,
                kind,
                php.as_ref().map(|php| php.socket.as_str()),
                (kind == SiteKind::Node).then_some(site.node_port),
                443,
                Some((cert.as_str(), key.as_str())),
            )
            .await?;
            apply_vhost(session, server, &format!("{domain}-ssl.conf"), &ssl_content).await?;
            Ok(format!("Self-signed SSL configured for {domain}"))
        }
        SslMode::LetsEncrypt => {
            let _ = session
                .sudo(&format!(
                    "rm -f /etc/ssl/certs/{domain}.crt /etc/ssl/private/{domain}.key"
                ))
                .await;
            issue_letsencrypt(session, server, &domain, email, &directory).await?;
            Ok(format!("Let's Encrypt SSL configured for {domain}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_domains() {
        assert_eq!(normalize_domain("https://Example.COM/path"), "example.com");
        assert_eq!(normalize_domain("example.com."), "example.com");
        assert!(validate_domain("*.example.com").is_err());
        assert!(validate_domain("localhost").is_err());
    }

    #[test]
    fn validates_site_directories() {
        assert!(validate_directory("/var/www/example.com/").is_ok());
        assert!(validate_directory("/etc").is_err());
        assert!(validate_directory("relative/path").is_err());
    }

    #[test]
    fn site_paths_reject_escapes() {
        let site = Site {
            key: "h/example.com".into(),
            host_key: "h".into(),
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
        assert_eq!(
            site_path(&site, "assets/app.js").unwrap(),
            "/var/www/example.com/assets/app.js"
        );
        assert!(site_path(&site, "../etc/passwd").is_err());
        assert!(site_path(&site, "assets/../../etc").is_err());
        assert!(
            site_path(&site, "/etc/passwd")
                .unwrap()
                .starts_with("/var/www/example.com/")
        );
    }

    #[test]
    fn deletable_directories_are_below_a_web_root() {
        assert!(check_deletable_directory("/var/www/example.com").is_ok());
        assert!(check_deletable_directory("/srv/app").is_ok());
        assert!(check_deletable_directory("/home/alice/site").is_ok());
        assert!(check_deletable_directory("/home/alice").is_err());
        assert!(check_deletable_directory("/var/www").is_err());
        assert!(check_deletable_directory("/etc/nginx").is_err());
    }

    #[test]
    fn parent_paths() {
        assert_eq!(parent_of("/var/www/a/b.txt"), "/var/www/a");
        assert_eq!(parent_of("/x"), "/");
    }

    #[test]
    fn slugs_are_filesystem_safe() {
        assert_eq!(slug("example.com"), "example-com");
        assert_eq!(slug("my-site.example.com"), "my-site-example-com");
    }
}
