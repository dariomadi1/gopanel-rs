//! Editable service settings for the Configuration screen.
//!
//! Apache and nginx are edited through a RemotePanel-managed include so the
//! distribution's main configuration is left intact (except for the two
//! main-context nginx worker directives, which must live in `nginx.conf`).
//! PHP uses the existing php.ini helpers; Fail2Ban writes `jail.local`.

use crate::error::{Error, Result};
use crate::exec::{CommandBuilder, FILE_SEPARATOR, sh_quote};
use crate::service::{
    apache, fail2ban, is_cidr, is_ip, is_plain_domain, is_safe_token, nginx, php,
};
use crate::ssh::SshSession;

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

async fn read_optional(session: &mut SshSession, path: &str) -> Option<String> {
    let out = session
        .sudo(&CommandBuilder::new().read_file(path))
        .await
        .ok()?;
    if !out.ok() {
        return None;
    }
    out.decode_base64_block(FILE_SEPARATOR).ok()
}

async fn write_config(
    session: &mut SshSession,
    label: &str,
    path: &str,
    content: &str,
) -> Result<()> {
    if let Some(old) = read_optional(session, path).await
        && !old.is_empty()
    {
        session.record_config_backup(label, path, &old);
    }
    session
        .write_file_root(path, content.as_bytes(), 0o644)
        .await
}

async fn restore(session: &mut SshSession, path: &str, old: Option<&str>) {
    if let Some(old) = old {
        let _ = session.write_file_root(path, old.as_bytes(), 0o644).await;
    } else {
        let _ = session.sudo(&format!("rm -f {}", sh_quote(path))).await;
    }
}

fn is_bool_on(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "on" | "true" | "yes" | "1" | "double"
    )
}

fn on_off(value: bool) -> &'static str {
    if value { "On" } else { "Off" }
}

fn is_on_off_suffix(value: &str, suffixes: &[char]) -> bool {
    let value = value.trim();
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_digit() || suffixes.contains(&c))
        && value.chars().any(|c| c.is_ascii_digit())
}

fn is_number(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty() && value.chars().all(|c| c.is_ascii_digit())
}

fn is_memory_size(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, 'k' | 'K' | 'm' | 'M' | 'g' | 'G'))
        && value.chars().next().is_some_and(|c| c.is_ascii_digit())
}

fn safe_value(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= 256
        && !value.chars().any(char::is_control)
        && !value.contains('"')
        && !value.contains('\'')
}

// ---------------------------------------------------------------------------
// Apache
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApacheSettings {
    pub access_file_name: String,
    pub hostname_lookups: bool,
    pub keep_alive: bool,
    pub keep_alive_timeout: String,
    pub log_level: String,
    pub max_keep_alive_requests: String,
    pub timeout: String,
    pub server_signature: bool,
    pub server_tokens: String,
    pub trace_enable: bool,
}

impl Default for ApacheSettings {
    fn default() -> Self {
        Self {
            access_file_name: ".htaccess".into(),
            hostname_lookups: false,
            keep_alive: true,
            keep_alive_timeout: "5".into(),
            log_level: "warn".into(),
            max_keep_alive_requests: "100".into(),
            timeout: "300".into(),
            server_signature: true,
            server_tokens: "OS".into(),
            trace_enable: false,
        }
    }
}

struct ApachePaths {
    main: String,
    security: String,
    managed: String,
    debian: bool,
}

async fn apache_paths(session: &mut SshSession) -> Result<ApachePaths> {
    let base = apache::base_dir(session).await?;
    let debian = base.ends_with("apache2");
    Ok(ApachePaths {
        main: if debian {
            format!("{base}/apache2.conf")
        } else {
            format!("{base}/conf/httpd.conf")
        },
        security: if debian {
            format!("{base}/conf-enabled/security.conf")
        } else {
            format!("{base}/conf.d/security.conf")
        },
        managed: if debian {
            format!("{base}/conf-available/gopanel-settings.conf")
        } else {
            format!("{base}/conf.d/gopanel-settings.conf")
        },
        debian,
    })
}

pub async fn load_apache(session: &mut SshSession) -> Result<ApacheSettings> {
    let paths = apache_paths(session).await?;
    let mut settings = ApacheSettings::default();
    for path in [&paths.main, &paths.security, &paths.managed] {
        if let Some(content) = read_optional(session, path).await {
            parse_apache(&content, &mut settings);
        }
    }
    Ok(settings)
}

fn parse_apache(content: &str, settings: &mut ApacheSettings) {
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else { continue };
        let value = parts.collect::<Vec<_>>().join(" ");
        if value.is_empty() {
            continue;
        }
        match key {
            "AccessFileName" => settings.access_file_name = value,
            "HostnameLookups" => settings.hostname_lookups = is_bool_on(&value),
            "KeepAlive" => settings.keep_alive = is_bool_on(&value),
            "KeepAliveTimeout" => settings.keep_alive_timeout = value,
            "LogLevel" => settings.log_level = value,
            "MaxKeepAliveRequests" => settings.max_keep_alive_requests = value,
            "Timeout" => settings.timeout = value,
            "ServerSignature" => settings.server_signature = is_bool_on(&value),
            "ServerTokens" => settings.server_tokens = value,
            "TraceEnable" => settings.trace_enable = is_bool_on(&value),
            _ => {}
        }
    }
}

pub async fn save_apache(session: &mut SshSession, settings: &ApacheSettings) -> Result<String> {
    validate_apache(settings)?;
    let paths = apache_paths(session).await?;
    let content = format!(
        "# Managed by RemotePanel — local changes may be overwritten.\n\
         AccessFileName {}\n\
         HostnameLookups {}\n\
         KeepAlive {}\n\
         KeepAliveTimeout {}\n\
         LogLevel {}\n\
         MaxKeepAliveRequests {}\n\
         Timeout {}\n\
         ServerSignature {}\n\
         ServerTokens {}\n\
         TraceEnable {}\n",
        settings.access_file_name,
        on_off(settings.hostname_lookups),
        on_off(settings.keep_alive),
        settings.keep_alive_timeout,
        settings.log_level,
        settings.max_keep_alive_requests,
        settings.timeout,
        on_off(settings.server_signature),
        settings.server_tokens,
        on_off(settings.trace_enable),
    );
    let old = super::read_existing(session, &paths.managed).await?;
    write_config(session, "apache", &paths.managed, &content).await?;

    if paths.debian {
        let enable = session.sudo("a2enconf gopanel-settings").await?;
        if !enable.ok() {
            restore(session, &paths.managed, old.as_deref()).await;
            return Err(Error::Command {
                exit_code: enable.exit_code,
                stderr: format!("a2enconf: {}", enable.detail()),
            });
        }
    }

    if let Err(err) = apache::test_config(session).await {
        restore(session, &paths.managed, old.as_deref()).await;
        if paths.debian && old.is_none() {
            let _ = session.sudo("a2disconf gopanel-settings").await;
        }
        return Err(Error::Invalid(format!(
            "Apache configuration test failed; change rolled back: {err}"
        )));
    }
    apache::restart(session).await?;
    Ok("Apache settings saved and reloaded".into())
}

fn validate_apache(settings: &ApacheSettings) -> Result<()> {
    let file = settings.access_file_name.trim();
    if file.is_empty()
        || file.len() > 128
        || !file
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err(Error::Invalid("invalid AccessFileName".into()));
    }
    if !is_number(&settings.keep_alive_timeout) || !is_number(&settings.timeout) {
        return Err(Error::Invalid(
            "KeepAliveTimeout and Timeout must be numeric".into(),
        ));
    }
    if !is_number(&settings.max_keep_alive_requests) {
        return Err(Error::Invalid(
            "MaxKeepAliveRequests must be numeric".into(),
        ));
    }
    if !matches!(
        settings.log_level.as_str(),
        "emerg"
            | "alert"
            | "crit"
            | "error"
            | "warn"
            | "notice"
            | "info"
            | "debug"
            | "trace1"
            | "trace2"
            | "trace3"
            | "trace4"
            | "trace5"
            | "trace6"
            | "trace7"
            | "trace8"
    ) {
        return Err(Error::Invalid("invalid LogLevel".into()));
    }
    if !matches!(
        settings.server_tokens.as_str(),
        "Full" | "OS" | "Minimal" | "Minor" | "Major" | "Prod" | "ProductOnly"
    ) {
        return Err(Error::Invalid("invalid ServerTokens".into()));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// nginx
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NginxSettings {
    pub worker_processes: String,
    pub worker_connections: String,
    pub send_file: bool,
    pub tcp_nopush: bool,
    pub tcp_nodelay: bool,
    pub keepalive_timeout: String,
    pub types_hash_max_size: String,
    pub server_tokens: bool,
    pub gzip: bool,
    pub gzip_disabled: String,
    pub client_max_body_size: String,
}

impl Default for NginxSettings {
    fn default() -> Self {
        Self {
            worker_processes: "auto".into(),
            worker_connections: "768".into(),
            send_file: true,
            tcp_nopush: true,
            tcp_nodelay: false,
            keepalive_timeout: "65".into(),
            types_hash_max_size: "2048".into(),
            server_tokens: false,
            gzip: true,
            gzip_disabled: "msie6".into(),
            client_max_body_size: "1m".into(),
        }
    }
}

const NGINX_CONF: &str = "/etc/nginx/nginx.conf";
const NGINX_MANAGED: &str = "/etc/nginx/conf.d/gopanel-settings.conf";

pub async fn load_nginx(session: &mut SshSession) -> Result<NginxSettings> {
    let mut settings = NginxSettings::default();
    let main = read_optional(session, NGINX_CONF)
        .await
        .ok_or_else(|| Error::NotFound("nginx is not installed".into()))?;
    parse_nginx(&main, &mut settings);
    if let Some(content) = read_optional(session, NGINX_MANAGED).await {
        parse_nginx(&content, &mut settings);
    }
    Ok(settings)
}

fn parse_nginx(content: &str, settings: &mut NginxSettings) {
    for line in content.lines() {
        let line = line.trim().trim_end_matches(';').trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else { continue };
        let value = parts.collect::<Vec<_>>().join(" ");
        let value = value.trim_matches('"').to_string();
        if value.is_empty() {
            continue;
        }
        match key {
            "worker_processes" => settings.worker_processes = value,
            "worker_connections" => settings.worker_connections = value,
            "sendfile" => settings.send_file = is_bool_on(&value),
            "tcp_nopush" => settings.tcp_nopush = is_bool_on(&value),
            "tcp_nodelay" => settings.tcp_nodelay = is_bool_on(&value),
            "keepalive_timeout" => settings.keepalive_timeout = value,
            "types_hash_max_size" => settings.types_hash_max_size = value,
            "server_tokens" => settings.server_tokens = is_bool_on(&value),
            "gzip" => settings.gzip = is_bool_on(&value),
            "gzip_disable" => settings.gzip_disabled = value,
            "client_max_body_size" => settings.client_max_body_size = value,
            _ => {}
        }
    }
}

/// Replace an active directive in an nginx config. Returns `None` when the
/// directive is not present (we do not invent main-context structure).
fn replace_nginx_directive(content: &str, key: &str, value: &str) -> Option<String> {
    let mut found = false;
    let mut lines = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim_start();
        let is_match = trimmed.starts_with(key)
            && trimmed[key.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_whitespace());
        if is_match {
            found = true;
            let indent = &line[..line.len() - trimmed.len()];
            lines.push(format!("{indent}{key} {value};"));
        } else {
            lines.push(line.to_string());
        }
    }
    if !found {
        return None;
    }
    let mut out = lines.join("\n");
    out.push('\n');
    Some(out)
}

pub async fn save_nginx(session: &mut SshSession, settings: &NginxSettings) -> Result<String> {
    validate_nginx(settings)?;
    let old_main = super::read_existing(session, NGINX_CONF).await?;
    let old_managed = super::read_existing(session, NGINX_MANAGED).await?;
    let Some(main) = old_main.as_deref() else {
        return Err(Error::NotFound("nginx.conf".into()));
    };
    let Some(main) =
        replace_nginx_directive(main, "worker_processes", settings.worker_processes.trim())
    else {
        return Err(Error::Invalid(
            "worker_processes is not present in nginx.conf".into(),
        ));
    };
    let Some(main) = replace_nginx_directive(
        &main,
        "worker_connections",
        settings.worker_connections.trim(),
    ) else {
        return Err(Error::Invalid(
            "worker_connections is not present in nginx.conf".into(),
        ));
    };
    let managed = format!(
        "# Managed by RemotePanel — local changes may be overwritten.\n\
         sendfile {};\n\
         tcp_nopush {};\n\
         tcp_nodelay {};\n\
         keepalive_timeout {};\n\
         types_hash_max_size {};\n\
         server_tokens {};\n\
         gzip {};\n\
         gzip_disable \"{}\";\n\
         client_max_body_size {};\n",
        on_off(settings.send_file).to_ascii_lowercase(),
        on_off(settings.tcp_nopush).to_ascii_lowercase(),
        on_off(settings.tcp_nodelay).to_ascii_lowercase(),
        settings.keepalive_timeout,
        settings.types_hash_max_size,
        on_off(settings.server_tokens).to_ascii_lowercase(),
        on_off(settings.gzip).to_ascii_lowercase(),
        settings.gzip_disabled,
        settings.client_max_body_size,
    );

    write_config(session, "nginx", NGINX_CONF, &main).await?;
    if let Err(err) = write_config(session, "nginx", NGINX_MANAGED, &managed).await {
        restore(session, NGINX_CONF, old_main.as_deref()).await;
        return Err(err);
    }
    if let Err(err) = nginx::test_config(session).await {
        restore(session, NGINX_CONF, old_main.as_deref()).await;
        restore(session, NGINX_MANAGED, old_managed.as_deref()).await;
        return Err(Error::Invalid(format!(
            "nginx configuration test failed; change rolled back: {err}"
        )));
    }
    nginx::reload(session).await?;
    Ok("nginx settings saved and reloaded".into())
}

fn validate_nginx(settings: &NginxSettings) -> Result<()> {
    let workers = settings.worker_processes.trim();
    if workers != "auto" && !is_number(workers) {
        return Err(Error::Invalid(
            "worker_processes must be 'auto' or a number".into(),
        ));
    }
    if !is_number(&settings.worker_connections) || !is_number(&settings.types_hash_max_size) {
        return Err(Error::Invalid(
            "worker_connections and types_hash_max_size must be numeric".into(),
        ));
    }
    if !is_on_off_suffix(&settings.keepalive_timeout, &['s', 'm', 'h'])
        && !is_number(&settings.keepalive_timeout)
    {
        return Err(Error::Invalid("invalid keepalive_timeout".into()));
    }
    if !is_memory_size(&settings.client_max_body_size) {
        return Err(Error::Invalid("invalid client_max_body_size".into()));
    }
    if !safe_value(&settings.gzip_disabled) {
        return Err(Error::Invalid("invalid gzip_disable value".into()));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// PHP
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpSettings {
    pub version: String,
    pub version_full: String,
    pub sapi: String,
    pub short_open_tag: bool,
    pub allow_url_fopen: bool,
    pub allow_url_include: bool,
    pub display_errors: bool,
    pub log_errors: bool,
    pub expose_php: bool,
    pub precision: String,
    pub max_execution_time: String,
    pub memory_limit: String,
    pub post_max_size: String,
    pub upload_max_filesize: String,
}

impl Default for PhpSettings {
    fn default() -> Self {
        Self {
            version: String::new(),
            version_full: String::new(),
            sapi: "fpm".into(),
            short_open_tag: false,
            allow_url_fopen: true,
            allow_url_include: false,
            display_errors: false,
            log_errors: true,
            expose_php: false,
            precision: "14".into(),
            max_execution_time: "30".into(),
            memory_limit: "128M".into(),
            post_max_size: "8M".into(),
            upload_max_filesize: "2M".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpModule {
    pub name: String,
    pub enabled: bool,
}

pub async fn load_php(session: &mut SshSession) -> Result<PhpSettings> {
    let versions = php::list_versions(session).await?;
    let version = versions
        .last()
        .cloned()
        .ok_or_else(|| Error::NotFound("no installed PHP version".into()))?;
    let mut loaded = None;
    for candidate in ["fpm", "apache2", "cli"] {
        if let Ok((_, content)) = php::read_ini_file(session, &version, candidate).await {
            loaded = Some((candidate, content));
            break;
        }
    }
    let (sapi, content) = loaded.ok_or_else(|| Error::NotFound("php.ini".into()))?;
    let version_full = session
        .exec("php -v 2>&1")
        .await
        .map(|out| {
            out.stdout
                .lines()
                .next()
                .unwrap_or("")
                .split_whitespace()
                .nth(1)
                .unwrap_or("")
                .to_string()
        })
        .unwrap_or_default();
    let val = |key: &str, default: &str| {
        php::parse_ini_value(&content, key).unwrap_or_else(|| default.to_string())
    };
    let flag = |key: &str| {
        let v = val(key, "Off");
        v.trim().eq_ignore_ascii_case("on") || v.trim() == "1"
    };
    let settings = PhpSettings {
        version,
        version_full,
        sapi: sapi.to_string(),
        short_open_tag: flag("short_open_tag"),
        allow_url_fopen: flag("allow_url_fopen"),
        allow_url_include: flag("allow_url_include"),
        display_errors: flag("display_errors"),
        log_errors: flag("log_errors"),
        expose_php: flag("expose_php"),
        precision: val("precision", "14"),
        max_execution_time: val("max_execution_time", "30"),
        memory_limit: val("memory_limit", "128M"),
        post_max_size: val("post_max_size", "8M"),
        upload_max_filesize: val("upload_max_filesize", "2M"),
    };
    Ok(settings)
}

pub async fn save_php(session: &mut SshSession, settings: &PhpSettings) -> Result<String> {
    validate_php(settings)?;
    let values = [
        (
            "short_open_tag",
            if settings.short_open_tag { "On" } else { "Off" },
        ),
        (
            "allow_url_fopen",
            if settings.allow_url_fopen {
                "On"
            } else {
                "Off"
            },
        ),
        (
            "allow_url_include",
            if settings.allow_url_include {
                "On"
            } else {
                "Off"
            },
        ),
        (
            "display_errors",
            if settings.display_errors { "On" } else { "Off" },
        ),
        ("log_errors", if settings.log_errors { "On" } else { "Off" }),
        ("expose_php", if settings.expose_php { "On" } else { "Off" }),
        ("precision", settings.precision.as_str()),
        ("max_execution_time", settings.max_execution_time.as_str()),
        ("memory_limit", settings.memory_limit.as_str()),
        ("post_max_size", settings.post_max_size.as_str()),
        ("upload_max_filesize", settings.upload_max_filesize.as_str()),
    ];
    php::set_ini_batch(session, &settings.version, &settings.sapi, &values).await?;
    if settings.sapi == "fpm" {
        php::restart(session, &settings.version).await?;
    } else if settings.sapi == "apache2" {
        apache::restart(session).await?;
    }
    Ok(format!(
        "PHP {} settings saved and reloaded",
        settings.version
    ))
}

fn validate_php(settings: &PhpSettings) -> Result<()> {
    for value in [
        &settings.precision,
        &settings.max_execution_time,
        &settings.memory_limit,
        &settings.post_max_size,
        &settings.upload_max_filesize,
    ] {
        if !safe_value(value) {
            return Err(Error::Invalid("invalid php.ini value".into()));
        }
    }
    if !is_number(&settings.precision) || !is_number(&settings.max_execution_time) {
        return Err(Error::Invalid(
            "precision and max_execution_time must be numeric".into(),
        ));
    }
    if settings.memory_limit.trim() != "-1" && !is_memory_size(&settings.memory_limit) {
        return Err(Error::Invalid("invalid PHP memory_limit".into()));
    }
    for value in [&settings.post_max_size, &settings.upload_max_filesize] {
        if !is_memory_size(value) {
            return Err(Error::Invalid("invalid PHP size".into()));
        }
    }
    Ok(())
}

pub async fn list_php_modules(session: &mut SshSession, version: &str) -> Result<Vec<PhpModule>> {
    if !is_safe_token(version) {
        return Err(Error::Invalid("invalid PHP version".into()));
    }
    let out = session.exec("php -m 2>/dev/null").await?;
    let enabled: Vec<String> = out
        .stdout
        .lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && !line.starts_with('[')
                && !line.contains(' ')
                && line.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        })
        .map(str::to_string)
        .collect();
    let listing = session
        .exec(&format!(
            "ls -1 /etc/php/{version}/mods-available/*.ini \
             /etc/opt/remi/php{compact}/php.d/*.ini 2>/dev/null",
            version = sh_quote(version),
            compact = sh_quote(&version.replace('.', "")),
        ))
        .await?;
    let mut names: Vec<String> = listing
        .stdout
        .lines()
        .filter_map(|path| {
            let name = path.rsplit('/').next()?.strip_suffix(".ini")?;
            (!name.is_empty()).then(|| name.to_string())
        })
        .collect();
    names.extend(enabled.iter().cloned());
    names.sort();
    names.dedup();
    const BUILTIN: &[&str] = &[
        "Core",
        "date",
        "libxml",
        "openssl",
        "pcre",
        "zlib",
        "filter",
        "hash",
        "json",
        "pcntl",
        "random",
        "Reflection",
        "SPL",
        "session",
        "standard",
        "sodium",
    ];
    names.retain(|name| {
        !BUILTIN
            .iter()
            .any(|builtin| builtin.eq_ignore_ascii_case(name))
    });
    Ok(names
        .into_iter()
        .map(|name| PhpModule {
            enabled: enabled
                .iter()
                .any(|enabled| enabled.eq_ignore_ascii_case(&name)),
            name,
        })
        .collect())
}

pub async fn set_php_module(
    session: &mut SshSession,
    version: &str,
    module: &str,
    enabled: bool,
) -> Result<()> {
    if !is_safe_token(version) || !is_safe_token(module) {
        return Err(Error::Invalid("invalid PHP module selector".into()));
    }
    let command = if enabled { "phpenmod" } else { "phpdismod" };
    // Apply across all installed SAPIs (fpm, apache2, cli) so `php -m` and
    // the active web server stay in sync.
    let cmd = format!(
        "if command -v {command} >/dev/null 2>&1; then \
           {command} -v {version} -s ALL {module}; \
         else echo 'phpenmod/phpdismod not available' >&2; exit 1; fi",
        version = sh_quote(version),
        module = sh_quote(module),
    );
    crate::ssh::SshSession::expect_ok(session.sudo(&cmd).await?, "PHP module change")?;
    let _ = php::restart(session, version).await;
    if apache::base_dir(session).await.is_ok() {
        let _ = apache::reload(session).await;
    }
    Ok(())
}

pub async fn install_php_version(session: &mut SshSession, version: &str) -> Result<String> {
    if version.len() < 3
        || !version.chars().all(|c| c.is_ascii_digit() || c == '.')
        || version.matches('.').count() != 1
    {
        return Err(Error::Invalid("invalid PHP version".into()));
    }
    let packages = [
        format!("php{version}-fpm"),
        format!("php{version}-cli"),
        format!("php{version}-mysql"),
        format!("php{version}-common"),
    ];
    crate::service::installers::install_packages(session, &packages).await?;
    Ok(format!("PHP {version} installed"))
}

// ---------------------------------------------------------------------------
// Fail2Ban
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fail2banSettings {
    pub bantime: String,
    pub findtime: String,
    pub maxretry: String,
    pub ignoreip: String,
}

impl Default for Fail2banSettings {
    fn default() -> Self {
        Self {
            bantime: "10m".into(),
            findtime: "10m".into(),
            maxretry: "5".into(),
            ignoreip: "127.0.0.1/8 ::1".into(),
        }
    }
}

pub async fn load_fail2ban(session: &mut SshSession) -> Result<Fail2banSettings> {
    let mut settings = Fail2banSettings::default();
    let mut found = false;
    for path in ["/etc/fail2ban/jail.conf", "/etc/fail2ban/jail.local"] {
        if let Some(content) = read_optional(session, path).await {
            found = true;
            parse_fail2ban(&content, &mut settings);
        }
    }
    if !found {
        return Err(Error::NotFound("fail2ban is not installed".into()));
    }
    Ok(settings)
}

fn parse_fail2ban(content: &str, settings: &mut Fail2banSettings) {
    let mut in_default = false;
    for line in content.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_default = line.eq_ignore_ascii_case("[DEFAULT]");
            continue;
        }
        if !in_default || line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim().to_string();
        if value.is_empty() {
            continue;
        }
        match key.trim() {
            "bantime" => settings.bantime = value,
            "findtime" => settings.findtime = value,
            "maxretry" => settings.maxretry = value,
            "ignoreip" => settings.ignoreip = value,
            _ => {}
        }
    }
}

/// Replace or insert keys inside the `[DEFAULT]` section, preserving other
/// sections and comments.
fn set_default_keys(old: &str, values: &[(&str, String)]) -> String {
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut out: Vec<String> = Vec::new();
    let mut in_default = false;
    let mut has_default = false;
    for line in old.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            if in_default {
                for (key, value) in values {
                    if !seen.contains(*key) {
                        out.push(format!("{key} = {value}"));
                    }
                }
            }
            in_default = trimmed.eq_ignore_ascii_case("[DEFAULT]");
            has_default |= in_default;
            out.push(line.to_string());
            continue;
        }
        if in_default && let Some((key, _)) = trimmed.split_once('=') {
            let key = key.trim();
            if let Some((_, value)) = values.iter().find(|(candidate, _)| *candidate == key) {
                out.push(format!("{key} = {value}"));
                seen.insert(key.to_string());
                continue;
            }
        }
        out.push(line.to_string());
    }
    if in_default {
        for (key, value) in values {
            if !seen.contains(*key) {
                out.push(format!("{key} = {value}"));
            }
        }
    }
    if !has_default {
        out.insert(0, "[DEFAULT]".into());
        for (key, value) in values.iter().rev() {
            out.insert(1, format!("{key} = {value}"));
        }
    }
    let mut content = out.join("\n");
    content.push('\n');
    content
}

pub async fn save_fail2ban(
    session: &mut SshSession,
    settings: &Fail2banSettings,
) -> Result<String> {
    validate_fail2ban(settings)?;
    let path = "/etc/fail2ban/jail.local";
    // Propagate read errors: defaulting to "" here would rewrite an existing
    // jail.local with only the four managed keys.
    let old = super::read_existing(session, path)
        .await?
        .unwrap_or_default();
    let content = set_default_keys(
        &old,
        &[
            ("bantime", settings.bantime.trim().to_string()),
            ("findtime", settings.findtime.trim().to_string()),
            ("maxretry", settings.maxretry.trim().to_string()),
            ("ignoreip", settings.ignoreip.trim().to_string()),
        ],
    );
    write_config(session, "fail2ban", path, &content).await?;
    let test = session.sudo("fail2ban-client -t 2>&1").await?;
    if !test.ok() {
        restore(
            session,
            path,
            if old.is_empty() { None } else { Some(&old) },
        )
        .await;
        return Err(Error::Command {
            exit_code: test.exit_code,
            stderr: format!("fail2ban configuration test: {}", test.detail()),
        });
    }
    crate::service::restart_service(session, "fail2ban").await?;
    Ok("Fail2Ban settings saved and reloaded".into())
}

fn validate_fail2ban(settings: &Fail2banSettings) -> Result<()> {
    for value in [&settings.bantime, &settings.findtime] {
        if !is_on_off_suffix(value, &['s', 'm', 'h', 'd', 'w']) && !is_number(value) {
            return Err(Error::Invalid(
                "bantime/findtime must be a duration (e.g. 10m)".into(),
            ));
        }
    }
    if !is_number(&settings.maxretry) {
        return Err(Error::Invalid("maxretry must be numeric".into()));
    }
    for ip in settings.ignoreip.split_whitespace() {
        if !is_ip(ip) && !is_cidr(ip) {
            return Err(Error::Invalid(format!("invalid ignoreip entry: {ip}")));
        }
    }
    Ok(())
}

pub async fn set_jail(session: &mut SshSession, jail: &str, enabled: bool) -> Result<()> {
    if !is_safe_token(jail) {
        return Err(Error::Invalid(format!("invalid jail: {jail}")));
    }
    let action = if enabled { "start" } else { "stop" };
    SshSession::expect_ok(
        session
            .sudo(&format!("fail2ban-client {action} {}", sh_quote(jail)))
            .await?,
        "fail2ban jail toggle",
    )
    .map(|_| ())
}

pub async fn list_jails(session: &mut SshSession) -> Result<Vec<String>> {
    fail2ban::list_jails(session).await
}

// ---------------------------------------------------------------------------
// System settings and updates
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateEntry {
    pub package: String,
    pub current: String,
    pub available: String,
}

pub async fn list_update_details(session: &mut SshSession) -> Result<Vec<UpdateEntry>> {
    let out = session
        .exec(
            "if command -v apt-get >/dev/null 2>&1; then apt list --upgradable 2>/dev/null; \
             elif command -v dnf >/dev/null 2>&1; then dnf -q check-update 2>/dev/null; \
             elif command -v yum >/dev/null 2>&1; then yum -q check-update 2>/dev/null; fi",
        )
        .await?;
    let mut entries = Vec::new();
    for line in out.stdout.lines() {
        let line = line.trim();
        if line.is_empty()
            || line.starts_with("Listing")
            || line.starts_with("Last metadata")
            || line.starts_with("WARNING")
            || line.starts_with("N:")
        {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(package) = parts.next() else {
            continue;
        };
        let package = package.split('/').next().unwrap_or(package).to_string();
        let Some(available) = parts.next() else {
            continue;
        };
        let rest = parts.collect::<Vec<_>>().join(" ");
        let current = rest
            .split("upgradable from:")
            .nth(1)
            .map(|value| {
                value
                    .trim_matches(|c: char| c == ']' || c.is_whitespace())
                    .to_string()
            })
            .unwrap_or_default();
        if current.is_empty() && !line.contains("[upgradable from:") {
            // dnf/yum check-update prints 3 columns: `package.arch  available_ver  repo`
            let mut dnf = line.split_whitespace();
            let package = dnf.next().unwrap_or(&package);
            let package = package
                .rsplit_once('.')
                .map(|(name, _)| name)
                .unwrap_or(package);
            let available = dnf.next().unwrap_or("").to_string();
            entries.push(UpdateEntry {
                package: package.to_string(),
                current: String::new(),
                available,
            });
            continue;
        }
        entries.push(UpdateEntry {
            package,
            current,
            available: available.to_string(),
        });
    }
    entries.sort_by(|a, b| a.package.cmp(&b.package));
    entries.dedup_by(|a, b| a.package == b.package);
    Ok(entries)
}

pub async fn set_hostname(session: &mut SshSession, hostname: &str) -> Result<()> {
    let hostname = hostname.trim();
    if !is_plain_domain(hostname) {
        return Err(Error::Invalid("invalid hostname".into()));
    }
    let cmd = format!(
        "if command -v hostnamectl >/dev/null 2>&1; then hostnamectl set-hostname {host}; \
         else hostname {host}; fi",
        host = sh_quote(hostname)
    );
    SshSession::expect_ok(session.sudo(&cmd).await?, "set hostname")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nginx_directive_replacement_preserves_indent() {
        let input = "events {\n    worker_connections 768;\n}\n";
        let out = replace_nginx_directive(input, "worker_connections", "2048").unwrap();
        assert!(out.contains("    worker_connections 2048;"));
        assert!(!out.contains("768"));
    }

    #[test]
    fn fail2ban_default_keys_preserve_other_sections() {
        let input = "[DEFAULT]\nbantime = 10m\n\n[sshd]\nenabled = true\n";
        let out = set_default_keys(input, &[("bantime", "1h".into()), ("maxretry", "3".into())]);
        assert!(out.contains("bantime = 1h"));
        assert!(out.contains("maxretry = 3"));
        assert!(out.contains("[sshd]"));
        assert!(out.contains("enabled = true"));
    }

    #[test]
    fn parses_apache_directives() {
        let mut settings = ApacheSettings::default();
        parse_apache(
            "KeepAlive Off\nKeepAliveTimeout 15\nServerTokens Prod\nTraceEnable On\n",
            &mut settings,
        );
        assert!(!settings.keep_alive);
        assert_eq!(settings.keep_alive_timeout, "15");
        assert_eq!(settings.server_tokens, "Prod");
        assert!(settings.trace_enable);
    }

    #[test]
    fn parses_nginx_directives() {
        let mut settings = NginxSettings::default();
        parse_nginx(
            "worker_processes 4;\nsendfile off;\ngzip_disable \"msie6\";\n",
            &mut settings,
        );
        assert_eq!(settings.worker_processes, "4");
        assert!(!settings.send_file);
        assert_eq!(settings.gzip_disabled, "msie6");
    }

    #[test]
    fn validates_memory_sizes() {
        assert!(is_memory_size("128M"));
        assert!(is_memory_size("1G"));
        assert!(!is_memory_size("M128"));
        assert!(!is_memory_size("128 MB"));
    }
}
