use gopanel_core::model::Host;
use gopanel_core::service::backup::Destination;
use gopanel_core::service::installers::ServiceId;
use gopanel_core::service::site::{SiteKind, SslMode};
use std::collections::HashSet;

#[derive(Default)]
pub struct Inputs {
    pub server: ServerForm,
    pub apache: VhostForm,
    pub nginx: VhostForm,
    pub mysql: MysqlForm,
    pub pg: PgForm,
    pub mongo: MongoForm,
    pub php: PhpForm,
    pub mail: MailForm,
    pub cron: CronForm,
    pub ftp: FtpForm,
    pub firewall: FirewallForm,
    pub f2b: Fail2banForm,
    pub ssl: SslForm,
    pub backup: BackupForm,
    pub scripts: ScriptsForm,
    pub install: InstallForm,
    pub hosts: HostsForm,
    pub dns: NameForm,
    pub io: IoForm,
    pub services: ServicesForm,
    pub site_wizard: SiteWizardForm,
    pub manage: ManageSiteForm,
    pub dashboard: DashboardLayout,
    pub server_filter: String,
    pub command: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum AuthMode {
    #[default]
    Password,
    Key,
    Agent,
}

pub struct ServerForm {
    pub open: bool,
    pub editing: Option<String>,
    pub error: Option<String>,
    pub name: String,
    pub hostname: String,
    pub port: String,
    pub username: String,
    pub password: String,
    pub auth: AuthMode,
    pub key_pem: String,
    pub key_password: String,
    pub sudo_password: String,
    pub key_path: String,
}

impl Default for ServerForm {
    fn default() -> Self {
        Self {
            open: false,
            editing: None,
            error: None,
            name: String::new(),
            hostname: String::new(),
            port: "22".into(),
            username: "root".into(),
            password: String::new(),
            auth: AuthMode::Password,
            key_pem: String::new(),
            key_password: String::new(),
            sudo_password: String::new(),
            key_path: String::new(),
        }
    }
}

impl ServerForm {
    pub fn start_add(&mut self) {
        *self = ServerForm {
            open: true,
            ..ServerForm::default()
        };
    }

    pub fn start_edit(&mut self, host: &Host) {
        *self = ServerForm {
            open: true,
            editing: Some(host.key.clone()),
            error: None,
            name: host.name.clone(),
            hostname: host.hostname.clone(),
            port: host.port.to_string(),
            username: host.username.clone(),
            password: host.password.clone(),
            auth: match host.authentication.as_str() {
                "key" => AuthMode::Key,
                "agent" => AuthMode::Agent,
                _ => AuthMode::Password,
            },
            key_pem: host.private_key.clone(),
            key_password: host.key_password.clone(),
            sudo_password: host.sudo_password.clone(),
            key_path: String::new(),
        };
    }

    pub fn to_host(&self, existing: Option<Host>) -> Result<Host, String> {
        if self.name.trim().is_empty() {
            return Err("name is required".into());
        }
        if self.hostname.trim().is_empty() {
            return Err("hostname is required".into());
        }
        let hostname = self.hostname.trim();
        if !(gopanel_core::service::is_plain_domain(hostname)
            || gopanel_core::service::is_ip(hostname))
        {
            return Err("hostname must be a DNS name or IP address".into());
        }
        let username = self.username.trim();
        if !username.is_empty() && !gopanel_core::service::is_safe_token(username) {
            return Err("username contains unsupported characters".into());
        }
        let port: u16 = self
            .port
            .trim()
            .parse()
            .map_err(|_| "port must be a number".to_string())?;
        if port == 0 {
            return Err("port must be between 1 and 65535".into());
        }
        let mut host = match existing {
            Some(h) => h,
            None => Host::new(self.name.trim(), self.hostname.trim(), self.username.trim()),
        };
        host.name = self.name.trim().to_string();
        host.hostname = self.hostname.trim().to_string();
        host.port = port;
        host.username = if self.username.trim().is_empty() {
            "root".into()
        } else {
            self.username.trim().to_string()
        };
        host.sudo_password = self.sudo_password.clone();
        match self.auth {
            AuthMode::Key => {
                if self.key_pem.trim().is_empty() {
                    return Err("paste or load a private key".into());
                }
                host.authentication = "key".into();
                host.private_key = self.key_pem.clone();
                host.key_password = self.key_password.clone();
                host.password.clear();
            }
            AuthMode::Agent => {
                host.authentication = "agent".into();
                host.password.clear();
                host.private_key.clear();
                host.key_password.clear();
            }
            AuthMode::Password => {
                host.authentication = "password".into();
                host.password = self.password.clone();
                host.private_key.clear();
                host.key_password.clear();
            }
        }
        Ok(host)
    }
}

#[derive(Default)]
pub struct VhostForm {
    pub name: String,
    pub content: String,
}

#[derive(Default)]
pub struct MysqlForm {
    pub db: String,
    pub charset: String,
    pub user: String,
    pub host: String,
    pub password: String,
    pub grant_db: String,
    pub grant_dbs: HashSet<String>,
    pub privilege: String,
}

impl MysqlForm {
    pub fn ensure_defaults(&mut self) {
        if self.charset.is_empty() {
            self.charset = "utf8mb4".into();
        }
        if self.host.is_empty() {
            self.host = "localhost".into();
        }
        if self.privilege.is_empty() {
            self.privilege = "readwrite".into();
        }
    }
}

#[derive(Default)]
pub struct PgForm {
    pub db: String,
    pub owner: String,
    pub role: String,
    pub password: String,
    pub grant_db: String,
    pub grant_dbs: HashSet<String>,
    pub privilege: String,
}

impl PgForm {
    pub fn ensure_defaults(&mut self) {
        if self.privilege.is_empty() {
            self.privilege = "readwrite".into();
        }
    }
}

pub struct MongoForm {
    pub db: String,
    pub user: String,
    pub password: String,
    pub grant_db: String,
    pub grant_dbs: HashSet<String>,
    pub privilege: String,
}

impl Default for MongoForm {
    fn default() -> Self {
        Self {
            db: String::new(),
            user: String::new(),
            password: String::new(),
            grant_db: String::new(),
            grant_dbs: HashSet::new(),
            privilege: "readwrite".into(),
        }
    }
}

impl MongoForm {
    pub fn ensure_defaults(&mut self) {
        if self.privilege.is_empty() {
            self.privilege = "readwrite".into();
        }
    }
}

#[derive(Default)]
pub struct NameForm {
    pub name: String,
}

#[derive(Default)]
pub struct PhpForm {
    pub version: String,
    pub sapi: String,
    pub key: String,
    pub value: String,
}

impl PhpForm {
    pub fn ensure_defaults(&mut self) {
        if self.sapi.is_empty() {
            self.sapi = "fpm".into();
        }
    }
}

#[derive(Default)]
pub struct MailForm {
    pub domain: String,
    pub email: String,
    pub password: String,
    pub alias_from: String,
    pub alias_to: String,
}

#[derive(Default)]
pub struct CronForm {
    pub user: String,
    pub schedule: String,
    pub command: String,
    pub needle: String,
}

impl CronForm {
    pub fn ensure_defaults(&mut self) {
        if self.user.is_empty() {
            self.user = "root".into();
        }
    }
}

#[derive(Default)]
pub struct FtpForm {
    pub user: String,
    pub uid: String,
    pub gid: String,
    pub home: String,
    pub password: String,
}

impl FtpForm {
    pub fn ensure_defaults(&mut self) {
        if self.uid.is_empty() {
            self.uid = "1000".into();
        }
        if self.gid.is_empty() {
            self.gid = "1000".into();
        }
        if self.home.is_empty() {
            self.home = "/var/www".into();
        }
    }
}

#[derive(Default)]
pub struct FirewallForm {
    pub ip: String,
    pub filter: String,
    pub show_loopback: bool,
    pub selected: Option<String>,
}

#[derive(Default)]
pub struct Fail2banForm {
    pub jail: String,
    pub ip: String,
}

#[derive(Default)]
pub struct SslForm {
    pub domains: String,
    pub email: String,
    pub webserver: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BackupTarget {
    Local,
    Ftp,
    S3,
}

pub struct BackupForm {
    pub name: String,
    pub paths: String,
    pub schedule: String,
    pub keep: String,
    pub restore_archive: String,
    pub restore_target: String,
    pub target: BackupTarget,
    pub local_path: String,
    pub ftp_host: String,
    pub ftp_port: String,
    pub ftp_user: String,
    pub ftp_password: String,
    pub ftp_dir: String,
    pub s3_bucket: String,
    pub region: String,
    pub access_key: String,
    pub secret_key: String,
}

impl Default for BackupForm {
    fn default() -> Self {
        Self {
            name: "backup".into(),
            paths: "/var/www".into(),
            schedule: "0 3 * * *".into(),
            keep: "7".into(),
            restore_archive: String::new(),
            restore_target: "/".into(),
            target: BackupTarget::Local,
            local_path: "/var/backups".into(),
            ftp_host: String::new(),
            ftp_port: "21".into(),
            ftp_user: String::new(),
            ftp_password: String::new(),
            ftp_dir: "/".into(),
            s3_bucket: String::new(),
            region: "us-east-1".into(),
            access_key: String::new(),
            secret_key: String::new(),
        }
    }
}

impl BackupForm {
    pub fn destination(&self) -> Result<Destination, String> {
        match self.target {
            BackupTarget::Local => Ok(Destination::Local {
                path: self.local_path.clone(),
            }),
            BackupTarget::Ftp => {
                let port = self
                    .ftp_port
                    .trim()
                    .parse::<u16>()
                    .map_err(|_| "bad FTP port".to_string())?;
                if port == 0 {
                    return Err("FTP port must be between 1 and 65535".to_string());
                }
                Ok(Destination::Ftp {
                    host: self.ftp_host.clone(),
                    port,
                    user: self.ftp_user.clone(),
                    password: self.ftp_password.clone(),
                    dir: self.ftp_dir.clone(),
                })
            }
            BackupTarget::S3 => Ok(Destination::S3 {
                bucket: self.s3_bucket.clone(),
                access_key: self.access_key.clone(),
                secret_key: self.secret_key.clone(),
                region: self.region.clone(),
            }),
        }
    }

    pub fn path_list(&self) -> Vec<String> {
        self.paths
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    }
}

pub struct ScriptsForm {
    pub base: String,
    pub deploy_path: String,
    pub deploy_run: bool,
    pub title: String,
    pub content: String,
    pub notes: String,
    pub email: String,
    pub sender: String,
    pub os_key: String,
    pub os_ver: String,
    pub ws_name: String,
    pub thumbs_id: String,
}

impl Default for ScriptsForm {
    fn default() -> Self {
        Self {
            base: String::new(),
            deploy_path: "/usr/local/sbin/remotepanel-script.sh".into(),
            deploy_run: false,
            title: String::new(),
            content: String::new(),
            notes: String::new(),
            email: String::new(),
            sender: String::new(),
            os_key: "linux".into(),
            os_ver: String::new(),
            ws_name: "apache_nginx".into(),
            thumbs_id: String::new(),
        }
    }
}

pub struct InstallForm {
    pub webserver: String,
    pub webroot: String,
    pub roundcube_version: String,
    pub packages: String,
}

impl Default for InstallForm {
    fn default() -> Self {
        Self {
            webserver: "apache".into(),
            webroot: "/var/www/roundcube".into(),
            roundcube_version: "1.6.11".into(),
            packages: String::new(),
        }
    }
}

#[derive(Default)]
pub struct HostsForm {
    pub ip: String,
    pub hostname: String,
}

pub struct SiteWizardForm {
    pub step: usize,
    pub domain: String,
    pub directory: String,
    /// Last domain for which `directory` was auto-filled as `/var/www/<domain>`.
    pub auto_dir_domain: String,
    pub kind: SiteKind,
    pub php_version: String,
    pub node_port: String,
    pub ssl: SslMode,
    pub email: String,
}

impl Default for SiteWizardForm {
    fn default() -> Self {
        Self {
            step: 0,
            domain: String::new(),
            directory: String::new(),
            auto_dir_domain: String::new(),
            kind: SiteKind::Static,
            php_version: String::new(),
            node_port: "3000".into(),
            ssl: SslMode::SelfSigned,
            email: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ManageSiteTab {
    #[default]
    Files,
    Settings,
}

pub struct ManageSiteForm {
    pub selected: Option<String>,
    pub tab: ManageSiteTab,
    pub subdir: String,
    pub upload_local: String,
    pub upload_name: String,
    pub download_dir: String,
    pub ssl: SslMode,
    pub email: String,
    pub delete_files: bool,
}

impl Default for ManageSiteForm {
    fn default() -> Self {
        Self {
            selected: None,
            tab: ManageSiteTab::Files,
            subdir: String::new(),
            upload_local: String::new(),
            upload_name: String::new(),
            download_dir: "~/Downloads".into(),
            ssl: SslMode::SelfSigned,
            email: String::new(),
            delete_files: false,
        }
    }
}

pub struct ServicesForm {
    pub selected: HashSet<ServiceId>,
}

impl Default for ServicesForm {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl ServicesForm {
    pub fn with_defaults() -> Self {
        let selected = [
            ServiceId::Apache,
            ServiceId::Mysql,
            ServiceId::Php,
            ServiceId::Certbot,
        ]
        .into_iter()
        .collect();
        Self { selected }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum DashboardZone {
    Full,
    Left,
    Right,
}

impl DashboardZone {
    pub fn id(self) -> &'static str {
        match self {
            DashboardZone::Full => "full",
            DashboardZone::Left => "left",
            DashboardZone::Right => "right",
        }
    }

    pub fn from_id(s: &str) -> Option<Self> {
        match s {
            "full" => Some(DashboardZone::Full),
            "left" => Some(DashboardZone::Left),
            "right" => Some(DashboardZone::Right),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum DashboardWidget {
    Gauges,
    SystemInfo,
    Services,
    QuickActions,
    WebServer,
    ManagedSites,
    Firewall,
    SslCerts,
    Docker,
    Updates,
    RecentLogs,
}

impl DashboardWidget {
    pub const ALL: [DashboardWidget; 11] = [
        DashboardWidget::Gauges,
        DashboardWidget::SystemInfo,
        DashboardWidget::Services,
        DashboardWidget::QuickActions,
        DashboardWidget::WebServer,
        DashboardWidget::ManagedSites,
        DashboardWidget::Firewall,
        DashboardWidget::SslCerts,
        DashboardWidget::Docker,
        DashboardWidget::Updates,
        DashboardWidget::RecentLogs,
    ];

    pub fn id(self) -> &'static str {
        match self {
            DashboardWidget::Gauges => "gauges",
            DashboardWidget::SystemInfo => "system_info",
            DashboardWidget::Services => "services",
            DashboardWidget::QuickActions => "quick_actions",
            DashboardWidget::WebServer => "web_server",
            DashboardWidget::ManagedSites => "managed_sites",
            DashboardWidget::Firewall => "firewall",
            DashboardWidget::SslCerts => "ssl_certs",
            DashboardWidget::Docker => "docker",
            DashboardWidget::Updates => "updates",
            DashboardWidget::RecentLogs => "recent_logs",
        }
    }

    pub fn from_id(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.id() == s)
    }

    pub fn title(self) -> &'static str {
        match self {
            DashboardWidget::Gauges => "Resource gauges",
            DashboardWidget::SystemInfo => "System information",
            DashboardWidget::Services => "Services",
            DashboardWidget::QuickActions => "Quick actions",
            DashboardWidget::WebServer => "Web server",
            DashboardWidget::ManagedSites => "Managed sites",
            DashboardWidget::Firewall => "Firewall & traffic",
            DashboardWidget::SslCerts => "SSL certificates",
            DashboardWidget::Docker => "Docker containers",
            DashboardWidget::Updates => "System updates",
            DashboardWidget::RecentLogs => "Recent audit logs",
        }
    }

    pub fn source_tab(self) -> &'static str {
        match self {
            DashboardWidget::Gauges
            | DashboardWidget::SystemInfo
            | DashboardWidget::QuickActions => "Overview",
            DashboardWidget::Services => "Services",
            DashboardWidget::WebServer => "Web Server",
            DashboardWidget::ManagedSites => "Manage Site",
            DashboardWidget::Firewall => "Firewall",
            DashboardWidget::SslCerts => "SSL",
            DashboardWidget::Docker => "Docker",
            DashboardWidget::Updates => "Configuration",
            DashboardWidget::RecentLogs => "Logs",
        }
    }

    pub fn default_zone(self) -> DashboardZone {
        match self {
            DashboardWidget::Gauges => DashboardZone::Full,
            DashboardWidget::SystemInfo
            | DashboardWidget::Services
            | DashboardWidget::WebServer
            | DashboardWidget::ManagedSites
            | DashboardWidget::Docker => DashboardZone::Left,
            DashboardWidget::QuickActions
            | DashboardWidget::Firewall
            | DashboardWidget::SslCerts
            | DashboardWidget::Updates
            | DashboardWidget::RecentLogs => DashboardZone::Right,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DashboardItem {
    pub widget: DashboardWidget,
    pub zone: DashboardZone,
}

#[derive(Clone, Debug)]
pub struct DashboardLayout {
    pub editing: bool,
    pub items: Vec<DashboardItem>,
}

impl Default for DashboardLayout {
    fn default() -> Self {
        Self {
            editing: false,
            items: vec![
                DashboardItem {
                    widget: DashboardWidget::Gauges,
                    zone: DashboardZone::Full,
                },
                DashboardItem {
                    widget: DashboardWidget::SystemInfo,
                    zone: DashboardZone::Left,
                },
                DashboardItem {
                    widget: DashboardWidget::Services,
                    zone: DashboardZone::Left,
                },
                DashboardItem {
                    widget: DashboardWidget::QuickActions,
                    zone: DashboardZone::Right,
                },
                DashboardItem {
                    widget: DashboardWidget::RecentLogs,
                    zone: DashboardZone::Right,
                },
            ],
        }
    }
}

impl DashboardLayout {
    pub fn contains(&self, widget: DashboardWidget) -> bool {
        self.items.iter().any(|item| item.widget == widget)
    }

    pub fn add(&mut self, widget: DashboardWidget, zone: DashboardZone) {
        if !self.contains(widget) {
            self.items.push(DashboardItem { widget, zone });
        }
    }

    pub fn remove(&mut self, widget: DashboardWidget) {
        self.items.retain(|item| item.widget != widget);
    }

    pub fn set_zone(&mut self, widget: DashboardWidget, zone: DashboardZone) {
        if let Some(item) = self.items.iter_mut().find(|item| item.widget == widget) {
            item.zone = zone;
        }
    }

    /// Move `widget` up (`delta = -1`) or down (`delta = 1`) among widgets in
    /// the same zone.
    pub fn move_in_zone(&mut self, widget: DashboardWidget, up: bool) {
        let Some(pos) = self.items.iter().position(|item| item.widget == widget) else {
            return;
        };
        let zone = self.items[pos].zone;
        let same_zone: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.zone == zone)
            .map(|(idx, _)| idx)
            .collect();
        let Some(zpos) = same_zone.iter().position(|&idx| idx == pos) else {
            return;
        };
        let swap_with = if up && zpos > 0 {
            Some(same_zone[zpos - 1])
        } else if !up && zpos + 1 < same_zone.len() {
            Some(same_zone[zpos + 1])
        } else {
            None
        };
        if let Some(other) = swap_with {
            self.items.swap(pos, other);
        }
    }

    pub fn serialize(&self) -> String {
        self.items
            .iter()
            .map(|item| format!("{}:{}", item.zone.id(), item.widget.id()))
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn deserialize(text: &str) -> Self {
        let mut items = Vec::new();
        for line in text.lines() {
            let line = line.trim();
            let Some((zone_id, widget_id)) = line.split_once(':') else {
                continue;
            };
            if let (Some(zone), Some(widget)) = (
                DashboardZone::from_id(zone_id.trim()),
                DashboardWidget::from_id(widget_id.trim()),
            ) && !items
                .iter()
                .any(|existing: &DashboardItem| existing.widget == widget)
            {
                items.push(DashboardItem { widget, zone });
            }
        }
        if items.is_empty() {
            Self::default()
        } else {
            Self {
                editing: false,
                items,
            }
        }
    }
}

#[derive(Default)]
pub struct IoForm {
    pub export_path: String,
    pub import_path: String,
    pub log_export_path: String,
    pub log_filter: String,
}

impl IoForm {
    pub fn ensure_defaults(&mut self) {
        if self.export_path.is_empty() {
            self.export_path = "remotepanel-export.remotepanel".into();
        }
        if self.import_path.is_empty() {
            self.import_path = "remotepanel-export.remotepanel".into();
        }
        if self.log_export_path.is_empty() {
            self.log_export_path = "remotepanel-logs.json".into();
        }
    }
}
