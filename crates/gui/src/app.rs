use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use eframe::egui;
use gopanel_core::Result as CoreResult;
use gopanel_core::SshSession;
use gopanel_core::model::{Host, LogEntry, OperatingSystem, ServiceCredential, Site};
use gopanel_core::service::docker::Container;
use gopanel_core::service::firewall::{FirewallSnapshot, TrafficSnapshot};
use gopanel_core::service::installers::{ServiceId, ServiceStatus};
use gopanel_core::service::scripts::Script;
use gopanel_core::service::settings::{
    ApacheSettings, Fail2banSettings, NginxSettings, PhpModule, PhpSettings, UpdateEntry,
};
use gopanel_core::service::site::{SiteFile, SitePlan};
use gopanel_core::service::ssl::Certificate;
use gopanel_core::service::system::SystemInfo;
use gopanel_core::service::webserver::{WebServerKind, WebServers};
use gopanel_core::store::Store;

use crate::inputs::Inputs;
use crate::theme;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Servers,
    Dashboard,
    Configuration,
    SiteWizard,
    ManageSites,
    WebServer,
    Services,
    Apache,
    Nginx,
    Mysql,
    Postgres,
    Mongo,
    Php,
    Postfix,
    Cron,
    Ftp,
    Firewall,
    Fail2ban,
    Ssl,
    Docker,
    Backups,
    Scripts,
    Installers,
    Hosts,
    Dns,
    Varnish,
    Logs,
    Settings,
    Addon(ServiceId),
}

impl Screen {
    pub const ALL: [Screen; 28] = [
        Screen::Servers,
        Screen::Dashboard,
        Screen::Configuration,
        Screen::SiteWizard,
        Screen::ManageSites,
        Screen::WebServer,
        Screen::Services,
        Screen::Apache,
        Screen::Nginx,
        Screen::Mysql,
        Screen::Postgres,
        Screen::Mongo,
        Screen::Php,
        Screen::Postfix,
        Screen::Cron,
        Screen::Ftp,
        Screen::Firewall,
        Screen::Fail2ban,
        Screen::Ssl,
        Screen::Docker,
        Screen::Backups,
        Screen::Scripts,
        Screen::Installers,
        Screen::Hosts,
        Screen::Dns,
        Screen::Varnish,
        Screen::Logs,
        Screen::Settings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Screen::Servers => "Servers",
            Screen::Dashboard => "Dashboard",
            Screen::Configuration => "Configuration",
            Screen::SiteWizard => "Site Wizard",
            Screen::ManageSites => "Manage Site",
            Screen::WebServer => "Web Server",
            Screen::Services => "Services",
            Screen::Apache => "Apache",
            Screen::Nginx => "Nginx",
            Screen::Mysql => "MySQL / MariaDB",
            Screen::Postgres => "PostgreSQL",
            Screen::Mongo => "MongoDB",
            Screen::Php => "PHP",
            Screen::Postfix => "Postfix",
            Screen::Cron => "Cron",
            Screen::Ftp => "FTP",
            Screen::Firewall => "Firewall",
            Screen::Fail2ban => "Fail2ban",
            Screen::Ssl => "SSL",
            Screen::Docker => "Docker",
            Screen::Backups => "Backups",
            Screen::Scripts => "Scripts",
            Screen::Installers => "Installers",
            Screen::Hosts => "Hosts file",
            Screen::Dns => "DNS",
            Screen::Varnish => "Varnish",
            Screen::Logs => "Logs",
            Screen::Settings => "Settings",
            Screen::Addon(id) => id.software(),
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Screen::Servers => "Manage your SSH fleet and credentials",
            Screen::Dashboard => "System health, services, and quick actions",
            Screen::Configuration => "Apache, nginx, PHP, Fail2Ban, and system settings",
            Screen::SiteWizard => "Create a static, PHP, or Node website step by step",
            Screen::ManageSites => "Manage sites, files, SSL, and deletion",
            Screen::WebServer => "The active web server, virtual hosts, and service controls",
            Screen::Services => "Install and manage server software",
            Screen::Apache => "Virtual hosts and Apache health",
            Screen::Nginx => "Server blocks and nginx health",
            Screen::Mysql => "Databases, users, and grants",
            Screen::Postgres => "Databases, roles, and grants",
            Screen::Mongo => "Databases and collections",
            Screen::Php => "PHP runtimes and php.ini",
            Screen::Postfix => "Mail domains, mailboxes, and aliases",
            Screen::Cron => "Scheduled jobs and crontabs",
            Screen::Ftp => "Pure-FTPd accounts",
            Screen::Firewall => "Host firewall rules",
            Screen::Fail2ban => "Intrusion prevention and bans",
            Screen::Ssl => "Certificates, issuance, and renewal",
            Screen::Docker => "Containers and images",
            Screen::Backups => "Backup jobs, destinations, and archives",
            Screen::Scripts => "Community automation catalog",
            Screen::Installers => "Third-party installers and packages",
            Screen::Hosts => "/etc/hosts entries",
            Screen::Dns => "Resolver configuration",
            Screen::Varnish => "Cache status and operations",
            Screen::Logs => "Local audit history",
            Screen::Settings => "Application preferences and data",
            Screen::Addon(_) => "Installed service status, connection, and configuration",
        }
    }

    pub fn needs_host(self) -> bool {
        !matches!(
            self,
            Screen::Servers | Screen::Logs | Screen::Settings | Screen::Scripts
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ConfigTab {
    #[default]
    Mysql,
    Apache,
    Nginx,
    Php,
    Modules,
    Fail2ban,
    System,
}

impl ConfigTab {
    pub const ALL: [ConfigTab; 7] = [
        ConfigTab::Mysql,
        ConfigTab::Apache,
        ConfigTab::Nginx,
        ConfigTab::Php,
        ConfigTab::Modules,
        ConfigTab::Fail2ban,
        ConfigTab::System,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ConfigTab::Mysql => "MySQL",
            ConfigTab::Apache => "Apache",
            ConfigTab::Nginx => "Nginx",
            ConfigTab::Php => "PHP",
            ConfigTab::Modules => "Modules",
            ConfigTab::Fail2ban => "Fail2Ban",
            ConfigTab::System => "System",
        }
    }

    pub fn tag(self) -> &'static str {
        match self {
            ConfigTab::Mysql => "config.mysql",
            ConfigTab::Apache => "config.apache",
            ConfigTab::Nginx => "config.nginx",
            ConfigTab::Php => "config.php",
            ConfigTab::Modules => "config.modules",
            ConfigTab::Fail2ban => "config.fail2ban",
            ConfigTab::System => "config.system",
        }
    }
}

pub enum ConfigData {
    Apache(std::result::Result<ApacheSettings, String>),
    Nginx(std::result::Result<NginxSettings, String>),
    Php(std::result::Result<PhpSettings, String>),
    PhpModules {
        version: String,
        result: std::result::Result<Vec<PhpModule>, String>,
    },
    Fail2ban {
        settings: std::result::Result<Fail2banSettings, String>,
        jails: std::result::Result<Vec<String>, String>,
    },
    System {
        updates: std::result::Result<Vec<UpdateEntry>, String>,
        hostname: std::result::Result<String, String>,
    },
    Mysql(std::result::Result<String, String>),
}

impl ConfigData {
    fn tag(&self) -> &'static str {
        match self {
            ConfigData::Apache(_) => "config.apache",
            ConfigData::Nginx(_) => "config.nginx",
            ConfigData::Php(_) => "config.php",
            ConfigData::PhpModules { .. } => "config.modules",
            ConfigData::Fail2ban { .. } => "config.fail2ban",
            ConfigData::System { .. } => "config.system",
            ConfigData::Mysql(_) => "config.mysql",
        }
    }
}

pub enum Msg {
    Text {
        tag: String,
        result: std::result::Result<String, String>,
    },
    Docker(std::result::Result<Vec<Container>, String>),
    MysqlUsers(std::result::Result<Vec<(String, String)>, String>),
    Certs(std::result::Result<Vec<Certificate>, String>),
    Scripts(std::result::Result<Vec<Script>, String>),
    OsDetected {
        key: String,
        result: std::result::Result<OperatingSystem, String>,
    },
    Services(std::result::Result<Vec<ServiceStatus>, String>),
    SystemInfo {
        key: String,
        result: std::result::Result<SystemInfo, String>,
    },
    SystemUpdates(std::result::Result<Vec<UpdateEntry>, String>),
    WebServers(std::result::Result<WebServers, String>),
    SiteFiles(std::result::Result<Vec<SiteFile>, String>),
    SiteCreated {
        site: Site,
        result: std::result::Result<String, String>,
    },
    SiteDeleted {
        key: String,
        result: std::result::Result<String, String>,
    },
    SiteSslUpdated {
        site: Site,
        result: std::result::Result<String, String>,
    },
    FirewallSnapshot(std::result::Result<FirewallSnapshot, String>),
    AddonInfo(std::result::Result<gopanel_core::service::addons::AddonInfo, String>),
    CredentialSaved(std::result::Result<ServiceCredential, String>),
    Connected {
        host: Box<Host>,
        os: Option<OperatingSystem>,
        result: std::result::Result<(), String>,
    },
    Config(ConfigData),
    ConfigError {
        tab: ConfigTab,
        error: String,
    },
    HostStatus {
        key: String,
        hostname: String,
        online: bool,
        error: Option<String>,
    },
    Loaded {
        screen: String,
        content: std::result::Result<String, String>,
    },
    #[allow(dead_code)]
    Notice {
        text: String,
        error: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceOperationKind {
    Install,
    Uninstall,
}

#[derive(Debug, Clone)]
pub struct ServiceOperation {
    pub kind: ServiceOperationKind,
    pub ids: Vec<ServiceId>,
    pub started: Instant,
    pub finished: Option<Duration>,
    pub success: Option<bool>,
}

#[derive(Default)]
pub struct Bus {
    pub loading: HashSet<String>,
    pub errors: HashMap<String, String>,
    pub text: HashMap<String, String>,
    pub docker: Vec<Container>,
    pub docker_err: Option<String>,
    pub mysql_users: Vec<(String, String)>,
    pub mysql_users_err: Option<String>,
    pub certs: Vec<Certificate>,
    pub certs_err: Option<String>,
    pub scripts: Vec<Script>,
    pub scripts_err: Option<String>,
    pub services: Vec<ServiceStatus>,
    pub services_err: Option<String>,
    pub services_operation: Option<ServiceOperation>,
    pub system_info: Option<SystemInfo>,
    pub system_err: Option<String>,
    pub apache_settings: Option<ApacheSettings>,
    pub apache_settings_err: Option<String>,
    pub nginx_settings: Option<NginxSettings>,
    pub nginx_settings_err: Option<String>,
    pub php_settings: Option<PhpSettings>,
    pub php_settings_err: Option<String>,
    pub php_version: String,
    pub php_modules: Vec<PhpModule>,
    pub php_modules_err: Option<String>,
    pub fail2ban_settings: Option<Fail2banSettings>,
    pub fail2ban_settings_err: Option<String>,
    pub fail2ban_jails: Vec<String>,
    pub fail2ban_jails_err: Option<String>,
    pub updates: Vec<UpdateEntry>,
    pub updates_err: Option<String>,
    pub updates_message: Option<String>,
    pub config_hostname: String,
    pub mysql_version: Option<String>,
    pub mysql_version_err: Option<String>,
    pub webservers: WebServers,
    pub webservers_err: Option<String>,
    pub site_files: Vec<SiteFile>,
    pub site_files_err: Option<String>,
    pub firewall_snapshot: Option<FirewallSnapshot>,
    pub firewall_err: Option<String>,
    pub addon_info: Option<gopanel_core::service::addons::AddonInfo>,
    pub addon_err: Option<String>,
    pub connect_err: Option<String>,
    pub logs: Vec<LogEntry>,
    pub logs_err: Option<String>,
}

type ConfirmAction = Box<dyn FnOnce(&mut App, &egui::Context)>;

/// A pending destructive action shown in a modal confirmation window.
pub struct Confirm {
    pub title: String,
    pub message: String,
    pub action: ConfirmAction,
}

pub struct App {
    pub rt: Arc<tokio::runtime::Runtime>,
    /// Long-lived session reused by the dashboard and firewall pollers.
    pub poller: gopanel_core::ssh::PollSession,
    pub tx: Sender<(Option<u64>, Msg)>,
    pub rx: Receiver<(Option<u64>, Msg)>,
    /// Incremented whenever the active host changes or logs out so stale
    /// in-flight responses from a previous host are discarded.
    pub host_gen: u64,
    pub store: Store,
    pub store_error: Option<String>,
    pub db_path: String,
    pub hosts: Vec<Host>,
    pub selected: Option<String>,
    pub last_selected: Option<String>,
    pub screen: Screen,
    pub bus: Bus,
    pub input: Inputs,
    pub dark: bool,
    pub applied_dark: Option<bool>,
    pub font_size: theme::FontSize,
    pub applied_font_size: Option<theme::FontSize>,
    pub sidebar_collapsed: bool,
    pub logs_loaded: bool,
    pub notice: String,
    pub notice_error: bool,
    pub confirm: Option<Confirm>,
    pub palette_open: bool,
    pub palette_query: String,
    pub system_for: Option<String>,
    pub services_for: Option<String>,
    pub addon_for: Option<(String, ServiceId)>,
    pub revealed_credentials: HashSet<String>,
    pub config_tab: ConfigTab,
    pub config_loaded: Option<(String, ConfigTab)>,
    pub webserver_for: Option<String>,
    pub web_server_choice: Option<WebServerKind>,
    pub system_last_refresh: Option<Instant>,
    pub site_files_for: Option<String>,
    pub firewall_for: Option<String>,
    pub firewall_last_refresh: Option<Instant>,
    pub firewall_last_traffic: Option<(Instant, TrafficSnapshot)>,
    pub firewall_history: Vec<(f64, f64)>,
    pub connected: bool,
    pub connect_for: Option<String>,
    pub updates_checked_at: Option<Instant>,
    pub update_install_started: Option<Instant>,
    pub update_install_finished: Option<Duration>,
}

const NAV_GROUPS: &[(&str, &[(Screen, theme::Icon)])] = &[
    (
        "Overview",
        &[
            (Screen::Dashboard, theme::Icon::Dashboard),
            (Screen::Servers, theme::Icon::Server),
            (Screen::Configuration, theme::Icon::Gear),
            (Screen::Services, theme::Icon::Services),
        ],
    ),
    (
        "Web",
        &[
            (Screen::SiteWizard, theme::Icon::Plus),
            (Screen::ManageSites, theme::Icon::List),
            (Screen::WebServer, theme::Icon::Globe),
            (Screen::Php, theme::Icon::Code),
        ],
    ),
    (
        "Data",
        &[
            (Screen::Mysql, theme::Icon::Cylinder),
            (Screen::Postgres, theme::Icon::Cylinder),
            (Screen::Mongo, theme::Icon::Cylinder),
        ],
    ),
    (
        "Mail & Files",
        &[
            (Screen::Postfix, theme::Icon::Mail),
            (Screen::Ftp, theme::Icon::Folder),
            (Screen::Cron, theme::Icon::Clock),
        ],
    ),
    (
        "Security",
        &[
            (Screen::Firewall, theme::Icon::Shield),
            (Screen::Fail2ban, theme::Icon::Shield),
            (Screen::Ssl, theme::Icon::Lock),
        ],
    ),
    (
        "Platform",
        &[
            (Screen::Docker, theme::Icon::Box),
            (Screen::Varnish, theme::Icon::Layers),
            (Screen::Hosts, theme::Icon::List),
            (Screen::Dns, theme::Icon::Globe),
        ],
    ),
    (
        "Automation",
        &[
            (Screen::Backups, theme::Icon::Archive),
            (Screen::Scripts, theme::Icon::Code),
            (Screen::Installers, theme::Icon::Download),
        ],
    ),
    (
        "System",
        &[
            (Screen::Logs, theme::Icon::Logs),
            (Screen::Settings, theme::Icon::Gear),
        ],
    ),
];

impl App {
    pub fn new() -> Self {
        let path = std::env::var("REMOTEPANEL_DB")
            .or_else(|_| std::env::var("GOPANEL_DB"))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| Store::default_path());
        let (store, open_error) = match Store::open(&path) {
            Ok(store) => (store, None),
            Err(err) => (
                Store::open_in_memory().expect("in-memory store"),
                Some(format!("Could not open {}: {err}", path.display())),
            ),
        };
        gopanel_core::ssh::set_store_path(&path);
        let hosts = store.list_hosts().unwrap_or_default();
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        let (tx, rx) = channel();
        let mut input = Inputs::default();
        if let Some(layout_path) = dashboard_layout_path(&path)
            && let Ok(text) = std::fs::read_to_string(&layout_path)
        {
            input.dashboard = crate::inputs::DashboardLayout::deserialize(&text);
        }
        let font_size = font_size_path(&path)
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|text| theme::FontSize::from_id(&text))
            .unwrap_or(theme::FontSize::Small);
        Self {
            rt: Arc::new(rt),
            poller: gopanel_core::ssh::PollSession::new(),
            tx,
            rx,
            host_gen: 0,
            store,
            store_error: open_error.clone(),
            db_path: path.display().to_string(),
            hosts,
            selected: None,
            last_selected: None,
            screen: Screen::Servers,
            bus: Bus::default(),
            input,
            dark: std::env::var("REMOTEPANEL_THEME")
                .map(|value| !value.eq_ignore_ascii_case("light"))
                .unwrap_or(true),
            applied_dark: None,
            font_size,
            applied_font_size: None,
            sidebar_collapsed: false,
            logs_loaded: false,
            notice_error: open_error.is_some(),
            notice: open_error.unwrap_or_default(),
            confirm: None,
            palette_open: false,
            palette_query: String::new(),
            system_for: None,
            services_for: None,
            addon_for: None,
            revealed_credentials: HashSet::new(),
            config_tab: ConfigTab::Mysql,
            config_loaded: None,
            webserver_for: None,
            web_server_choice: None,
            system_last_refresh: None,
            site_files_for: None,
            firewall_for: None,
            firewall_last_refresh: None,
            firewall_last_traffic: None,
            firewall_history: Vec::new(),
            connected: false,
            connect_for: None,
            updates_checked_at: None,
            update_install_started: None,
            update_install_finished: None,
        }
    }

    pub fn current_host(&self) -> Option<&Host> {
        self.selected
            .as_ref()
            .and_then(|key| self.hosts.iter().find(|h| &h.key == key))
    }

    pub fn host_for_action(&self, ui: &mut egui::Ui) -> Option<Host> {
        match self.current_host() {
            Some(host) => Some(host.clone()),
            None => {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "Connect to a server from the server list.",
                );
                None
            }
        }
    }

    pub fn set_notice(&mut self, text: impl Into<String>, error: bool) {
        self.notice = text.into();
        self.notice_error = error;
    }

    /// Queue a destructive action behind a confirmation modal.
    pub fn ask_confirm(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
        action: impl FnOnce(&mut App, &egui::Context) + 'static,
    ) {
        self.confirm = Some(Confirm {
            title: title.into(),
            message: message.into(),
            action: Box::new(action),
        });
    }

    fn show_confirm(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.confirm.take() else {
            return;
        };
        let style = ctx.style_of(ctx.theme());
        let frame = egui::Frame::new()
            .fill(style.visuals.window_fill)
            .stroke(style.visuals.window_stroke)
            .corner_radius(12)
            .inner_margin(20);
        let mut confirmed = false;
        let mut cancelled = false;
        egui::Modal::new(egui::Id::new("confirm_modal"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(440.0);
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(34.0), egui::Sense::hover());
                    ui.painter().rect_filled(
                        rect,
                        10,
                        style.visuals.error_fg_color.gamma_multiply(0.14),
                    );
                    theme::paint_icon(
                        ui.painter(),
                        egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(20.0)),
                        theme::Icon::Warning,
                        style.visuals.error_fg_color,
                    );
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new(&pending.title)
                                .size(crate::theme::fs(ui, 16.0))
                                .strong(),
                        );
                        ui.label(
                            egui::RichText::new("Review this action before continuing.")
                                .size(crate::theme::fs(ui, 10.5))
                                .weak(),
                        );
                    });
                });
                ui.add_space(10.0);
                ui.label(egui::RichText::new(&pending.message).size(crate::theme::fs(ui, 12.0)));
                ui.add_space(14.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::danger_button(ui, "Confirm").clicked() {
                        confirmed = true;
                    }
                    if ui.button("Cancel").clicked()
                        || ui.input(|input| input.key_pressed(egui::Key::Escape))
                    {
                        cancelled = true;
                    }
                });
            });
        if confirmed {
            (pending.action)(self, ctx);
        } else if !cancelled {
            self.confirm = Some(pending);
        }
    }

    pub fn save_dashboard_layout(&self) {
        let db = std::path::PathBuf::from(&self.db_path);
        if let Some(path) = dashboard_layout_path(&db) {
            let _ = std::fs::write(path, self.input.dashboard.serialize());
        }
    }

    pub fn save_font_size(&self) {
        let db = std::path::PathBuf::from(&self.db_path);
        if let Some(path) = font_size_path(&db) {
            let _ = std::fs::write(path, self.font_size.id());
        }
    }

    pub fn set_font_size(&mut self, size: theme::FontSize) {
        if self.font_size != size {
            self.font_size = size;
            self.save_font_size();
        }
    }

    pub fn reload_hosts(&mut self) {
        match self.store.list_hosts() {
            Ok(hosts) => {
                self.hosts = hosts;
                if self
                    .selected
                    .as_ref()
                    .is_some_and(|key| !self.hosts.iter().any(|host| &host.key == key))
                {
                    self.selected = self.hosts.first().map(|host| host.key.clone());
                }
            }
            Err(err) => self.set_notice(err.to_string(), true),
        }
    }

    pub fn clear_results(&mut self) {
        self.host_gen = self.host_gen.wrapping_add(1);
        // Host changed or logged out: release the pooled polling session.
        let poller = self.poller.clone();
        self.rt.spawn(async move { poller.close().await });
        self.bus = Bus::default();
        self.system_for = None;
        self.services_for = None;
        self.addon_for = None;
        self.revealed_credentials.clear();
        self.config_loaded = None;
        self.webserver_for = None;
        self.web_server_choice = None;
        self.system_last_refresh = None;
        self.site_files_for = None;
        self.firewall_for = None;
        self.firewall_last_refresh = None;
        self.firewall_last_traffic = None;
        self.firewall_history.clear();
        self.updates_checked_at = None;
        self.update_install_started = None;
        self.update_install_finished = None;
        self.logs_loaded = false;
    }

    pub fn spawn_text<F>(&mut self, ctx: &egui::Context, tag: &str, fut: F)
    where
        F: Future<Output = CoreResult<String>> + Send + 'static,
    {
        let tag = tag.to_string();
        self.bus.loading.insert(tag.clone());
        self.bus.errors.remove(&tag);
        let tx = self.tx.clone();
        let generation = Some(self.host_gen);
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let result = fut.await.map_err(|err| err.to_string());
            let _ = tx.send((generation, Msg::Text { tag, result }));
            ctx.request_repaint();
        });
    }

    /// Like `spawn_text`, but persists a credential only when the remote
    /// operation succeeds.
    pub fn spawn_text_with_credential<F>(
        &mut self,
        ctx: &egui::Context,
        tag: &str,
        credential: ServiceCredential,
        fut: F,
    ) where
        F: Future<Output = CoreResult<String>> + Send + 'static,
    {
        let tag = tag.to_string();
        self.bus.loading.insert(tag.clone());
        self.bus.errors.remove(&tag);
        let tx = self.tx.clone();
        let generation = Some(self.host_gen);
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let result = fut.await.map_err(|err| err.to_string());
            if result.is_ok() {
                let _ = tx.send((None, Msg::CredentialSaved(Ok(credential))));
            }
            let _ = tx.send((generation, Msg::Text { tag, result }));
            ctx.request_repaint();
        });
    }

    pub fn save_credential(&mut self, credential: ServiceCredential) {
        if let Err(err) = self.store.upsert_credential(&credential) {
            self.set_notice(format!("Could not save service login: {err}"), true);
        }
    }

    #[allow(dead_code)]
    pub fn spawn_notice<F>(&mut self, ctx: &egui::Context, fut: F)
    where
        F: Future<Output = CoreResult<String>> + Send + 'static,
    {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let msg = match fut.await {
                Ok(text) => Msg::Notice { text, error: false },
                Err(err) => Msg::Notice {
                    text: err.to_string(),
                    error: true,
                },
            };
            let _ = tx.send((None, msg));
            ctx.request_repaint();
        });
    }

    pub fn spawn_connection_test(&mut self, ctx: &egui::Context, host: Host) {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let key = host.key.clone();
            let hostname = host.hostname.clone();
            let (online, error) = match SshSession::connect(&host).await {
                Ok(session) => {
                    session.disconnect().await;
                    (true, None)
                }
                Err(err) => (false, Some(err.to_string())),
            };
            let _ = tx.send((
                None,
                Msg::HostStatus {
                    key,
                    hostname,
                    online,
                    error,
                },
            ));
            ctx.request_repaint();
        });
    }

    pub fn spawn_os<F>(&mut self, ctx: &egui::Context, key: String, fut: F)
    where
        F: Future<Output = CoreResult<OperatingSystem>> + Send + 'static,
    {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let result = fut.await.map_err(|err| err.to_string());
            let _ = tx.send((None, Msg::OsDetected { key, result }));
            ctx.request_repaint();
        });
    }

    pub fn spawn_loaded<F>(&mut self, ctx: &egui::Context, screen: &str, fut: F)
    where
        F: Future<Output = CoreResult<String>> + Send + 'static,
    {
        let tag = format!("{screen}.read");
        self.bus.loading.insert(tag.clone());
        self.bus.errors.remove(&tag);
        let tx = self.tx.clone();
        let generation = Some(self.host_gen);
        let ctx = ctx.clone();
        let screen = screen.to_string();
        self.rt.spawn(async move {
            let content = fut.await.map_err(|err| err.to_string());
            let _ = tx.send((generation, Msg::Loaded { screen, content }));
            ctx.request_repaint();
        });
    }

    pub fn spawn_docker<F>(&mut self, ctx: &egui::Context, fut: F)
    where
        F: Future<Output = CoreResult<Vec<Container>>> + Send + 'static,
    {
        self.bus.loading.insert("docker.list".into());
        self.bus.docker_err = None;
        let tx = self.tx.clone();
        let generation = Some(self.host_gen);
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let result = fut.await.map_err(|err| err.to_string());
            let _ = tx.send((generation, Msg::Docker(result)));
            ctx.request_repaint();
        });
    }

    pub fn spawn_mysql_users<F>(&mut self, ctx: &egui::Context, fut: F)
    where
        F: Future<Output = CoreResult<Vec<(String, String)>>> + Send + 'static,
    {
        self.bus.loading.insert("mysql.users".into());
        self.bus.mysql_users_err = None;
        let tx = self.tx.clone();
        let generation = Some(self.host_gen);
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let result = fut.await.map_err(|err| err.to_string());
            let _ = tx.send((generation, Msg::MysqlUsers(result)));
            ctx.request_repaint();
        });
    }

    pub fn spawn_certs<F>(&mut self, ctx: &egui::Context, fut: F)
    where
        F: Future<Output = CoreResult<Vec<Certificate>>> + Send + 'static,
    {
        self.bus.loading.insert("ssl.list".into());
        self.bus.certs_err = None;
        let tx = self.tx.clone();
        let generation = Some(self.host_gen);
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let result = fut.await.map_err(|err| err.to_string());
            let _ = tx.send((generation, Msg::Certs(result)));
            ctx.request_repaint();
        });
    }

    pub fn spawn_scripts<F>(&mut self, ctx: &egui::Context, fut: F)
    where
        F: Future<Output = CoreResult<Vec<Script>>> + Send + 'static,
    {
        self.bus.loading.insert("scripts.list".into());
        self.bus.scripts_err = None;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let result = fut.await.map_err(|err| err.to_string());
            let _ = tx.send((None, Msg::Scripts(result)));
            ctx.request_repaint();
        });
    }

    pub fn spawn_services<F>(&mut self, ctx: &egui::Context, fut: F)
    where
        F: Future<Output = CoreResult<Vec<ServiceStatus>>> + Send + 'static,
    {
        let tag = "services.status".to_string();
        self.bus.loading.insert(tag);
        self.bus.services_err = None;
        let tx = self.tx.clone();
        let generation = Some(self.host_gen);
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let result = fut.await.map_err(|err| err.to_string());
            let _ = tx.send((generation, Msg::Services(result)));
            ctx.request_repaint();
        });
    }

    pub fn spawn_system_info<F>(&mut self, ctx: &egui::Context, key: String, fut: F)
    where
        F: Future<Output = CoreResult<SystemInfo>> + Send + 'static,
    {
        let tag = "system.info".to_string();
        self.bus.loading.insert(tag);
        self.bus.system_err = None;
        let tx = self.tx.clone();
        let generation = Some(self.host_gen);
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let result = fut.await.map_err(|err| err.to_string());
            let _ = tx.send((generation, Msg::SystemInfo { key, result }));
            ctx.request_repaint();
        });
    }

    pub fn spawn_webservers<F>(&mut self, ctx: &egui::Context, fut: F)
    where
        F: Future<Output = CoreResult<WebServers>> + Send + 'static,
    {
        self.bus.loading.insert("webservers".into());
        self.bus.webservers_err = None;
        let tx = self.tx.clone();
        let generation = Some(self.host_gen);
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let result = fut.await.map_err(|err| err.to_string());
            let _ = tx.send((generation, Msg::WebServers(result)));
            ctx.request_repaint();
        });
    }

    pub fn spawn_config<F>(&mut self, ctx: &egui::Context, tab: ConfigTab, fut: F)
    where
        F: Future<Output = CoreResult<ConfigData>> + Send + 'static,
    {
        let tag = tab.tag().to_string();
        self.bus.loading.insert(tag);
        let tx = self.tx.clone();
        let generation = Some(self.host_gen);
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let msg = match fut.await {
                Ok(data) => Msg::Config(data),
                Err(err) => Msg::ConfigError {
                    tab,
                    error: err.to_string(),
                },
            };
            let _ = tx.send((generation, msg));
            ctx.request_repaint();
        });
    }

    pub fn spawn_site_create(
        &mut self,
        ctx: &egui::Context,
        host: Host,
        site: Site,
        plan: SitePlan,
    ) {
        self.bus.loading.insert("site.create".into());
        self.bus.errors.remove("site.create");
        let tx = self.tx.clone();
        let generation = Some(self.host_gen);
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let mut session = match SshSession::connect(&host).await {
                Ok(session) => session,
                Err(err) => {
                    let _ = tx.send((
                        generation,
                        Msg::SiteCreated {
                            site,
                            result: Err(err.to_string()),
                        },
                    ));
                    ctx.request_repaint();
                    return;
                }
            };
            let result = gopanel_core::service::site::create_site(&mut session, &plan)
                .await
                .map_err(|err| err.to_string());
            session.disconnect().await;
            let _ = tx.send((generation, Msg::SiteCreated { site, result }));
            ctx.request_repaint();
        });
    }

    pub fn spawn_site_files(
        &mut self,
        ctx: &egui::Context,
        host: Host,
        site: Site,
        subdir: String,
    ) {
        self.bus.loading.insert("site.files".into());
        self.bus.site_files_err = None;
        let tx = self.tx.clone();
        let generation = Some(self.host_gen);
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let mut session = match SshSession::connect(&host).await {
                Ok(session) => session,
                Err(err) => {
                    let _ = tx.send((generation, Msg::SiteFiles(Err(err.to_string()))));
                    ctx.request_repaint();
                    return;
                }
            };
            let result = gopanel_core::service::site::list_files(&mut session, &site, &subdir)
                .await
                .map_err(|err| err.to_string());
            session.disconnect().await;
            let _ = tx.send((generation, Msg::SiteFiles(result)));
            ctx.request_repaint();
        });
    }

    pub fn spawn_site_delete(
        &mut self,
        ctx: &egui::Context,
        host: Host,
        site: Site,
        delete_files: bool,
    ) {
        self.bus.loading.insert("site.delete".into());
        self.bus.errors.remove("site.delete");
        let tx = self.tx.clone();
        let generation = Some(self.host_gen);
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let mut session = match SshSession::connect(&host).await {
                Ok(session) => session,
                Err(err) => {
                    let _ = tx.send((
                        generation,
                        Msg::SiteDeleted {
                            key: site.key,
                            result: Err(err.to_string()),
                        },
                    ));
                    ctx.request_repaint();
                    return;
                }
            };
            let result =
                gopanel_core::service::site::delete_site(&mut session, &site, delete_files)
                    .await
                    .map_err(|err| err.to_string());
            session.disconnect().await;
            let _ = tx.send((
                generation,
                Msg::SiteDeleted {
                    key: site.key,
                    result,
                },
            ));
            ctx.request_repaint();
        });
    }

    pub fn spawn_site_ssl(
        &mut self,
        ctx: &egui::Context,
        host: Host,
        site: Site,
        mode: gopanel_core::service::site::SslMode,
        email: String,
    ) {
        self.bus.loading.insert("site.ssl".into());
        self.bus.errors.remove("site.ssl");
        let mut updated = site.clone();
        updated.ssl_mode = mode.id().to_string();
        updated.email = email.clone();
        updated.updated_at = chrono::Utc::now().timestamp();
        let tx = self.tx.clone();
        let generation = Some(self.host_gen);
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let mut session = match SshSession::connect(&host).await {
                Ok(session) => session,
                Err(err) => {
                    let _ = tx.send((
                        generation,
                        Msg::SiteSslUpdated {
                            site: updated,
                            result: Err(err.to_string()),
                        },
                    ));
                    ctx.request_repaint();
                    return;
                }
            };
            let result =
                gopanel_core::service::site::reconfigure_ssl(&mut session, &site, mode, &email)
                    .await
                    .map_err(|err| err.to_string());
            session.disconnect().await;
            let _ = tx.send((
                generation,
                Msg::SiteSslUpdated {
                    site: updated,
                    result,
                },
            ));
            ctx.request_repaint();
        });
    }

    pub fn spawn_connect(&mut self, ctx: &egui::Context, host: Host) {
        let key = host.key.clone();
        self.bus.loading.insert("server.connect".into());
        self.connect_for = Some(key);
        self.bus.connect_err = None;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            match SshSession::connect(&host).await {
                Ok(mut session) => {
                    let os = gopanel_core::service::system::detect_os(&mut session)
                        .await
                        .ok();
                    session.disconnect().await;
                    let _ = tx.send((
                        None,
                        Msg::Connected {
                            host: Box::new(host),
                            os,
                            result: Ok(()),
                        },
                    ));
                }
                Err(err) => {
                    let _ = tx.send((
                        None,
                        Msg::Connected {
                            host: Box::new(host),
                            os: None,
                            result: Err(err.to_string()),
                        },
                    ));
                }
            }
            ctx.request_repaint();
        });
    }

    fn logout(&mut self) {
        self.connected = false;
        self.selected = None;
        self.last_selected = None;
        self.screen = Screen::Servers;
        self.connect_for = None;
        self.input.server.open = false;
        self.input.manage.selected = None;
        self.input.firewall.selected = None;
        self.palette_open = false;
        self.confirm = None;
        self.clear_results();
        self.bus.connect_err = None;
        self.set_notice("Logged out of the server.", false);
    }

    pub fn spawn_addon_info(&mut self, ctx: &egui::Context, host: Host, id: ServiceId) {
        self.bus.loading.insert("addon.info".into());
        self.bus.addon_err = None;
        self.bus.addon_info = None;
        self.addon_for = Some((host.key.clone(), id));
        let tx = self.tx.clone();
        let generation = Some(self.host_gen);
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let result = match SshSession::connect(&host).await {
                Ok(mut session) => {
                    let result = gopanel_core::service::addons::inspect(&mut session, id)
                        .await
                        .map_err(|err| err.to_string());
                    session.disconnect().await;
                    result
                }
                Err(err) => Err(err.to_string()),
            };
            let _ = tx.send((generation, Msg::AddonInfo(result)));
            ctx.request_repaint();
        });
    }

    pub fn spawn_system_updates(&mut self, ctx: &egui::Context, host: Host) {
        self.bus.loading.insert("config.system.updates".into());
        self.bus.updates_err = None;
        self.bus.updates_message = None;
        self.bus.text.remove("config.system.upgrade");
        self.bus.errors.remove("config.system.upgrade");
        self.updates_checked_at = None;
        self.update_install_started = None;
        self.update_install_finished = None;
        let tx = self.tx.clone();
        let generation = Some(self.host_gen);
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let result = match SshSession::connect(&host).await {
                Ok(mut session) => {
                    let result = gopanel_core::service::settings::list_update_details(&mut session)
                        .await
                        .map_err(|err| err.to_string());
                    session.disconnect().await;
                    result
                }
                Err(err) => Err(err.to_string()),
            };
            let _ = tx.send((generation, Msg::SystemUpdates(result)));
            ctx.request_repaint();
        });
    }

    pub fn spawn_system_upgrade(&mut self, ctx: &egui::Context, host: Host) {
        self.bus.loading.insert("config.system.upgrade".into());
        self.bus.errors.remove("config.system.upgrade");
        self.bus.text.remove("config.system.upgrade");
        self.bus.updates_message = None;
        self.bus.updates_err = None;
        self.update_install_started = Some(Instant::now());
        self.update_install_finished = None;
        let tx = self.tx.clone();
        let generation = Some(self.host_gen);
        let ctx = ctx.clone();
        self.rt.spawn(async move {
            let result = match SshSession::connect(&host).await {
                Ok(mut session) => {
                    let result = gopanel_core::service::system::upgrade(&mut session)
                        .await
                        .map_err(|err| err.to_string());
                    session.disconnect().await;
                    result
                }
                Err(err) => Err(err.to_string()),
            };
            let _ = tx.send((
                generation,
                Msg::Text {
                    tag: "config.system.upgrade".into(),
                    result,
                },
            ));
            ctx.request_repaint();
        });
    }

    pub fn spawn_firewall_snapshot(&mut self, ctx: &egui::Context, host: Host) {
        self.bus.loading.insert("fw.snapshot".into());
        self.bus.firewall_err = None;
        let tx = self.tx.clone();
        let generation = Some(self.host_gen);
        let ctx = ctx.clone();
        let poller = self.poller.clone();
        self.rt.spawn(async move {
            // Reuse one session for the 2-second refresh instead of logging
            // in to the server on every tick. Retry once on a stale session.
            let mut attempts = 0;
            let result = loop {
                attempts += 1;
                let mut guard = match poller.acquire(&host).await {
                    Ok(guard) => guard,
                    Err(err) => break Err(err.to_string()),
                };
                let attempt = match guard.session() {
                    Ok(session) => gopanel_core::service::firewall::snapshot(session)
                        .await
                        .map_err(|err| err.to_string()),
                    Err(err) => Err(err.to_string()),
                };
                if attempt.is_ok() {
                    break attempt;
                }
                guard.invalidate().await;
                if attempts >= 2 {
                    break attempt;
                }
            };
            let _ = tx.send((generation, Msg::FirewallSnapshot(result)));
            ctx.request_repaint();
        });
    }

    pub fn pump(&mut self) {
        while let Ok((generation, msg)) = self.rx.try_recv() {
            if generation.is_some_and(|g| g != self.host_gen) {
                continue;
            }
            match msg {
                Msg::Text { tag, result } => {
                    self.bus.loading.remove(&tag);
                    match result {
                        Ok(text) => {
                            if (tag == "services.install" || tag == "services.uninstall")
                                && let Some(operation) = &mut self.bus.services_operation
                            {
                                operation.finished = Some(operation.started.elapsed());
                                operation.success = Some(true);
                            }
                            if tag.starts_with("webserver.") {
                                self.webserver_for = None;
                            }
                            if tag == "services.install" || tag == "services.uninstall" {
                                self.services_for = None;
                                self.webserver_for = None;
                                self.addon_for = None;
                            }
                            if tag == "site.file" {
                                self.site_files_for = None;
                            }
                            if tag == "addon.action" {
                                self.addon_for = None;
                            }
                            if tag.starts_with("fw.") {
                                self.firewall_for = None;
                                self.firewall_last_refresh = Some(Instant::now());
                            }
                            if tag == "config.system.upgrade" {
                                if let Some(started) = self.update_install_started {
                                    self.update_install_finished = Some(started.elapsed());
                                }
                                self.bus.updates_message = None;
                                self.config_loaded = None;
                                self.set_notice("All updates installed successfully.", false);
                            }
                            if tag == "system.power"
                                && let Some(key) = self.selected.clone()
                                && let Some(host) =
                                    self.hosts.iter_mut().find(|host| host.key == key)
                            {
                                host.status = "offline".into();
                                let updated = host.clone();
                                let _ = self.store.upsert_host(&updated);
                                self.set_notice(
                                    "Power command accepted; the server is going offline.",
                                    false,
                                );
                            }
                            self.bus.errors.remove(&tag);
                            self.bus.text.insert(tag, text);
                        }
                        Err(err) => {
                            if (tag == "services.install" || tag == "services.uninstall")
                                && let Some(operation) = &mut self.bus.services_operation
                            {
                                operation.finished = Some(operation.started.elapsed());
                                operation.success = Some(false);
                            }
                            if tag == "config.system.upgrade" {
                                if let Some(started) = self.update_install_started {
                                    self.update_install_finished = Some(started.elapsed());
                                }
                                self.bus.updates_message = None;
                                self.set_notice("System update failed.", true);
                            }
                            self.bus.errors.insert(tag, err);
                        }
                    }
                }
                Msg::Docker(result) => {
                    self.bus.loading.remove("docker.list");
                    match result {
                        Ok(list) => {
                            self.bus.docker = list;
                            self.bus.docker_err = None;
                        }
                        Err(err) => self.bus.docker_err = Some(err),
                    }
                }
                Msg::MysqlUsers(result) => {
                    self.bus.loading.remove("mysql.users");
                    match result {
                        Ok(list) => {
                            self.bus.mysql_users = list;
                            self.bus.mysql_users_err = None;
                        }
                        Err(err) => self.bus.mysql_users_err = Some(err),
                    }
                }
                Msg::Certs(result) => {
                    self.bus.loading.remove("ssl.list");
                    match result {
                        Ok(list) => {
                            self.bus.certs = list;
                            self.bus.certs_err = None;
                        }
                        Err(err) => self.bus.certs_err = Some(err),
                    }
                }
                Msg::Scripts(result) => {
                    self.bus.loading.remove("scripts.list");
                    match result {
                        Ok(list) => {
                            self.bus.scripts = list;
                            self.bus.scripts_err = None;
                        }
                        Err(err) => self.bus.scripts_err = Some(err),
                    }
                }
                Msg::OsDetected { key, result } => match result {
                    Ok(os) => {
                        if let Some(host) = self.hosts.iter_mut().find(|host| host.key == key) {
                            host.operating_system = os.release_pretty_name.clone();
                            host.operating_system_key = os.id.clone();
                            host.operating_system_version = os.release_version_id.clone();
                            host.operating_system_arch = os.arch.clone();
                            host.status = "online".into();
                            let updated = host.clone();
                            if let Err(err) = self.store.upsert_host(&updated) {
                                self.set_notice(err.to_string(), true);
                            } else {
                                self.set_notice(
                                    format!("Detected {} ({})", os.release_pretty_name, os.id),
                                    false,
                                );
                            }
                        }
                    }
                    Err(err) => self.set_notice(err, true),
                },
                Msg::HostStatus {
                    key,
                    hostname,
                    online,
                    error,
                } => {
                    if let Some(host) = self.hosts.iter_mut().find(|host| host.key == key) {
                        host.status = if online { "online" } else { "offline" }.into();
                        let updated = host.clone();
                        let _ = self.store.upsert_host(&updated);
                    }
                    if let Some(err) = error {
                        self.set_notice(format!("Connection to {hostname} failed: {err}"), true);
                    } else {
                        self.set_notice(format!("Connected to {hostname}"), false);
                    }
                }
                Msg::Services(result) => {
                    self.bus.loading.remove("services.status");
                    match result {
                        Ok(list) => {
                            self.bus.services = list;
                            self.bus.services_err = None;
                        }
                        Err(err) => self.bus.services_err = Some(err),
                    }
                }
                Msg::SystemInfo { key, result } => {
                    self.bus.loading.remove("system.info");
                    if self.selected.as_deref() != Some(key.as_str()) {
                        continue;
                    }
                    match result {
                        Ok(info) => {
                            self.bus.system_info = Some(info);
                            self.bus.system_err = None;
                            self.system_last_refresh = Some(Instant::now());
                            if let Some(host) = self.hosts.iter_mut().find(|host| host.key == key)
                                && host.status != "online"
                            {
                                host.status = "online".into();
                                let updated = host.clone();
                                let _ = self.store.upsert_host(&updated);
                            }
                        }
                        Err(err) => {
                            self.bus.system_err = Some(err);
                            self.system_last_refresh = Some(Instant::now());
                        }
                    }
                }
                Msg::WebServers(result) => {
                    self.bus.loading.remove("webservers");
                    match result {
                        Ok(servers) => {
                            self.bus.webservers = servers;
                            self.bus.webservers_err = None;
                        }
                        Err(err) => self.bus.webservers_err = Some(err),
                    }
                }
                Msg::CredentialSaved(result) => match result {
                    Ok(credential) => self.save_credential(credential),
                    Err(err) => self.set_notice(err, true),
                },
                Msg::AddonInfo(result) => {
                    self.bus.loading.remove("addon.info");
                    match result {
                        Ok(info) => {
                            self.bus.addon_info = Some(info);
                            self.bus.addon_err = None;
                        }
                        Err(err) => self.bus.addon_err = Some(err),
                    }
                }
                Msg::SystemUpdates(result) => {
                    self.bus.loading.remove("config.system.updates");
                    self.updates_checked_at = Some(Instant::now());
                    match result {
                        Ok(updates) => {
                            self.bus.updates = updates;
                            self.bus.updates_err = None;
                            self.bus.updates_message = Some(if self.bus.updates.is_empty() {
                                "System is up to date. No updates are available.".into()
                            } else {
                                format!(
                                    "{} update{} available.",
                                    self.bus.updates.len(),
                                    if self.bus.updates.len() == 1 { "" } else { "s" }
                                )
                            });
                        }
                        Err(err) => {
                            self.bus.updates_err = Some(err);
                            self.bus.updates_message = None;
                        }
                    }
                }
                Msg::Config(data) => {
                    self.bus.loading.remove(data.tag());
                    match data {
                        ConfigData::Apache(result) => match result {
                            Ok(settings) => {
                                self.bus.apache_settings = Some(settings);
                                self.bus.apache_settings_err = None;
                            }
                            Err(err) => self.bus.apache_settings_err = Some(err),
                        },
                        ConfigData::Nginx(result) => match result {
                            Ok(settings) => {
                                self.bus.nginx_settings = Some(settings);
                                self.bus.nginx_settings_err = None;
                            }
                            Err(err) => self.bus.nginx_settings_err = Some(err),
                        },
                        ConfigData::Php(result) => match result {
                            Ok(settings) => {
                                self.bus.php_version = settings.version.clone();
                                self.bus.php_settings = Some(settings);
                                self.bus.php_settings_err = None;
                            }
                            Err(err) => self.bus.php_settings_err = Some(err),
                        },
                        ConfigData::PhpModules { version, result } => {
                            self.bus.php_version = version;
                            match result {
                                Ok(modules) => {
                                    self.bus.php_modules = modules;
                                    self.bus.php_modules_err = None;
                                }
                                Err(err) => self.bus.php_modules_err = Some(err),
                            }
                        }
                        ConfigData::Fail2ban { settings, jails } => {
                            match settings {
                                Ok(settings) => {
                                    self.bus.fail2ban_settings = Some(settings);
                                    self.bus.fail2ban_settings_err = None;
                                }
                                Err(err) => self.bus.fail2ban_settings_err = Some(err),
                            }
                            match jails {
                                Ok(jails) => {
                                    self.bus.fail2ban_jails = jails;
                                    self.bus.fail2ban_jails_err = None;
                                }
                                Err(err) => self.bus.fail2ban_jails_err = Some(err),
                            }
                        }
                        ConfigData::System { updates, hostname } => {
                            self.updates_checked_at = Some(Instant::now());
                            match updates {
                                Ok(updates) => {
                                    self.bus.updates = updates;
                                    self.bus.updates_err = None;
                                }
                                Err(err) => self.bus.updates_err = Some(err),
                            }
                            if let Ok(hostname) = hostname {
                                self.bus.config_hostname = hostname;
                            }
                        }
                        ConfigData::Mysql(result) => match result {
                            Ok(version) => {
                                self.bus.mysql_version = Some(version);
                                self.bus.mysql_version_err = None;
                            }
                            Err(err) => self.bus.mysql_version_err = Some(err),
                        },
                    }
                }
                Msg::ConfigError { tab, error } => {
                    self.bus.loading.remove(tab.tag());
                    match tab {
                        ConfigTab::Apache => self.bus.apache_settings_err = Some(error),
                        ConfigTab::Nginx => self.bus.nginx_settings_err = Some(error),
                        ConfigTab::Php => self.bus.php_settings_err = Some(error),
                        ConfigTab::Modules => self.bus.php_modules_err = Some(error),
                        ConfigTab::Fail2ban => self.bus.fail2ban_settings_err = Some(error),
                        ConfigTab::System => self.bus.updates_err = Some(error),
                        ConfigTab::Mysql => self.bus.mysql_version_err = Some(error),
                    }
                }
                Msg::SiteFiles(result) => {
                    self.bus.loading.remove("site.files");
                    match result {
                        Ok(files) => {
                            self.bus.site_files = files;
                            self.bus.site_files_err = None;
                        }
                        Err(err) => self.bus.site_files_err = Some(err),
                    }
                }
                Msg::SiteCreated { site, result } => {
                    self.bus.loading.remove("site.create");
                    match result {
                        Ok(text) => {
                            if let Err(err) = self.store.upsert_site(&site) {
                                self.bus
                                    .errors
                                    .insert("site.create".into(), err.to_string());
                            } else {
                                self.bus.errors.remove("site.create");
                                self.bus.text.insert("site.create".into(), text);
                                self.input.manage.selected = Some(site.key.clone());
                                self.input.manage.tab = crate::inputs::ManageSiteTab::Files;
                                self.input.manage.subdir.clear();
                                self.input.manage.upload_local.clear();
                                self.input.manage.upload_name.clear();
                                self.input.manage.ssl =
                                    gopanel_core::service::site::SslMode::from_id(&site.ssl_mode)
                                        .unwrap_or_default();
                                self.input.manage.email = site.email.clone();
                                self.input.manage.delete_files = false;
                                self.site_files_for = None;
                                self.bus.site_files.clear();
                                self.bus.site_files_err = None;
                            }
                        }
                        Err(err) => {
                            self.bus.errors.insert("site.create".into(), err);
                        }
                    }
                }
                Msg::SiteDeleted { key, result } => {
                    self.bus.loading.remove("site.delete");
                    match result {
                        Ok(text) => {
                            let _ = self.store.delete_site(&key);
                            if self.input.manage.selected.as_deref() == Some(key.as_str()) {
                                self.input.manage.selected = None;
                            }
                            self.site_files_for = None;
                            self.bus.errors.remove("site.delete");
                            self.bus.text.insert("site.delete".into(), text);
                        }
                        Err(err) => {
                            self.bus.errors.insert("site.delete".into(), err);
                        }
                    }
                }
                Msg::SiteSslUpdated { site, result } => {
                    self.bus.loading.remove("site.ssl");
                    match result {
                        Ok(text) => {
                            if let Err(err) = self.store.upsert_site(&site) {
                                self.bus.errors.insert("site.ssl".into(), err.to_string());
                            } else {
                                self.bus.errors.remove("site.ssl");
                                self.bus.text.insert("site.ssl".into(), text);
                            }
                        }
                        Err(err) => {
                            self.bus.errors.insert("site.ssl".into(), err);
                        }
                    }
                }
                Msg::FirewallSnapshot(result) => {
                    self.bus.loading.remove("fw.snapshot");
                    match result {
                        Ok(snapshot) => {
                            let now = Instant::now();
                            if let Some((last_at, last)) = self.firewall_last_traffic.take() {
                                let seconds = now.duration_since(last_at).as_secs_f64().max(0.1);
                                let rx = snapshot.traffic.rx_bytes.saturating_sub(last.rx_bytes)
                                    as f64
                                    / seconds;
                                let tx = snapshot.traffic.tx_bytes.saturating_sub(last.tx_bytes)
                                    as f64
                                    / seconds;
                                self.firewall_history.push((rx, tx));
                                if self.firewall_history.len() > 90 {
                                    self.firewall_history.remove(0);
                                }
                            }
                            self.firewall_last_traffic = Some((now, snapshot.traffic.clone()));
                            self.firewall_last_refresh = Some(now);
                            self.bus.firewall_snapshot = Some(snapshot);
                            self.bus.firewall_err = None;
                        }
                        Err(err) => {
                            self.bus.firewall_err = Some(err);
                            self.firewall_last_refresh = Some(Instant::now());
                        }
                    }
                }
                Msg::Connected { host, os, result } => {
                    let host = *host;
                    self.bus.loading.remove("server.connect");
                    self.connect_for = None;
                    match result {
                        Ok(()) => {
                            if let Some(existing) = self
                                .hosts
                                .iter_mut()
                                .find(|existing| existing.key == host.key)
                            {
                                existing.status = "online".into();
                                if let Some(os) = &os {
                                    existing.operating_system = os.release_pretty_name.clone();
                                    existing.operating_system_key = os.id.clone();
                                    existing.operating_system_version =
                                        os.release_version_id.clone();
                                    existing.operating_system_arch = os.arch.clone();
                                }
                                let updated = existing.clone();
                                let _ = self.store.upsert_host(&updated);
                            }
                            self.selected = Some(host.key.clone());
                            self.last_selected = Some(host.key.clone());
                            self.connected = true;
                            self.screen = Screen::Dashboard;
                            self.clear_results();
                            self.bus.connect_err = None;
                            self.set_notice(format!("Connected to {}", host.hostname), false);
                        }
                        Err(err) => {
                            if let Some(existing) = self
                                .hosts
                                .iter_mut()
                                .find(|existing| existing.key == host.key)
                            {
                                existing.status = "offline".into();
                                let updated = existing.clone();
                                let _ = self.store.upsert_host(&updated);
                            }
                            self.bus.connect_err = Some(err);
                        }
                    }
                }
                Msg::Loaded { screen, content } => {
                    let tag = format!("{screen}.read");
                    self.bus.loading.remove(&tag);
                    match content {
                        Ok(text) => {
                            self.bus.errors.remove(&tag);
                            match screen.as_str() {
                                "apache" => self.input.apache.content = text,
                                "nginx" => self.input.nginx.content = text,
                                _ => {
                                    self.bus.text.insert(tag, text);
                                }
                            }
                        }
                        Err(err) => {
                            self.bus.errors.insert(tag, err);
                        }
                    }
                }
                Msg::Notice { text, error } => self.set_notice(text, error),
            }
        }
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette_for(ui);
        let d = theme::font_delta(ui);
        let current = self.current_host().cloned();
        let ctx = ui.ctx().clone();
        egui::Panel::top("top_bar")
            .exact_size(56.0 + d * 2.0)
            .frame(
                egui::Frame::new()
                    .fill(p.panel)
                    .stroke(egui::Stroke::new(1.0, p.divider))
                    .inner_margin(egui::Margin::symmetric(18, 10)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (icon, tip) = if self.sidebar_collapsed {
                        (theme::Icon::ChevronRight, "Expand sidebar  ⌘B")
                    } else {
                        (theme::Icon::ChevronLeft, "Collapse sidebar  ⌘B")
                    };
                    if theme::icon_button(ui, icon, tip).clicked() {
                        self.sidebar_collapsed = !self.sidebar_collapsed;
                    }
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new("Workspace")
                            .size(crate::theme::fs(ui, 11.0))
                            .color(p.muted),
                    );
                    ui.label(
                        egui::RichText::new("/")
                            .size(crate::theme::fs(ui, 11.0))
                            .color(p.muted),
                    );
                    ui.label(
                        egui::RichText::new(self.screen.label())
                            .size(crate::theme::fs(ui, 13.0))
                            .strong()
                            .color(p.text),
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::icon_button(
                            ui,
                            if self.dark {
                                theme::Icon::Sun
                            } else {
                                theme::Icon::Moon
                            },
                            "Toggle light / dark theme",
                        )
                        .clicked()
                        {
                            self.dark = !self.dark;
                        }
                        if theme::font_size_selector(ui, &mut self.font_size, true) {
                            self.save_font_size();
                        }
                        if theme::icon_button(ui, theme::Icon::Search, "Command palette  ⌘K")
                            .clicked()
                        {
                            self.palette_open = true;
                            self.palette_query.clear();
                        }
                        if ui.button("Log out").clicked() {
                            self.logout();
                        }
                        if theme::icon_button(ui, theme::Icon::Play, "Test SSH connection")
                            .clicked()
                            && let Some(host) = current.clone()
                        {
                            self.spawn_connection_test(&ctx, host);
                        }
                        if let Some(host) = &current {
                            if self.hosts.len() > 1 {
                                let label = format!("{}  ·  {}  ▾", host.name, host.hostname);
                                let hosts_list = self.hosts.clone();
                                let mut switch_to: Option<Host> = None;
                                ui.menu_button(
                                    egui::RichText::new(label)
                                        .size(crate::theme::fs(ui, 12.0))
                                        .strong(),
                                    |ui| {
                                        ui.set_min_width(220.0);
                                        theme::section_label(ui, "Switch server");
                                        ui.separator();
                                        for candidate in &hosts_list {
                                            let is_current = candidate.key == host.key;
                                            let dot_color = match candidate.status.as_str() {
                                                "online" => p.success,
                                                "offline" => p.danger,
                                                _ => p.warning,
                                            };
                                            let resp = ui.horizontal(|ui| {
                                                let (dot, _) = ui.allocate_exact_size(
                                                    egui::Vec2::splat(8.0),
                                                    egui::Sense::hover(),
                                                );
                                                ui.painter().circle_filled(
                                                    dot.center(),
                                                    3.5,
                                                    dot_color,
                                                );
                                                ui.selectable_label(
                                                    is_current,
                                                    format!(
                                                        "{}  ({})",
                                                        candidate.name, candidate.hostname
                                                    ),
                                                )
                                            });
                                            if resp.inner.clicked() && !is_current {
                                                switch_to = Some(candidate.clone());
                                                ui.close();
                                            }
                                        }
                                    },
                                );
                                if let Some(target) = switch_to {
                                    self.spawn_connect(&ctx, target);
                                }
                            } else {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(format!(
                                            "{}  ·  {}",
                                            host.name, host.hostname
                                        ))
                                        .size(crate::theme::fs(ui, 12.0))
                                        .strong(),
                                    )
                                    .truncate(),
                                );
                            }
                        }

                        if let Some(host) = &current {
                            let (color, text) = match host.status.as_str() {
                                "online" => (p.success, "Online"),
                                "offline" => (p.danger, "Offline"),
                                _ => (p.warning, "Unknown"),
                            };
                            theme::status_pill(ui, text, color);
                        } else {
                            theme::status_pill(ui, "No host", p.muted);
                        }
                    });
                });
            });
    }

    fn nav_group(&mut self, ui: &mut egui::Ui, label: &str, items: &[(Screen, theme::Icon)]) {
        theme::section_label(ui, label);
        for (screen, icon) in items {
            if theme::nav_row(ui, self.screen == *screen, *icon, screen.label()).clicked() {
                self.screen = *screen;
            }
        }
        ui.add_space(4.0);
        ui.separator();
        ui.add_space(4.0);
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette_for(ui);
        let d = theme::font_delta(ui);
        let host = self.current_host().cloned();
        let collapsed = self.sidebar_collapsed;
        let width = if collapsed { 64.0 } else { 238.0 + d * 8.0 };
        let margin = if collapsed { 8 } else { 12 };
        egui::Panel::left("nav")
            .resizable(false)
            .exact_size(width)
            .frame(
                egui::Frame::new()
                    .fill(p.panel)
                    .stroke(egui::Stroke::new(1.0, p.divider))
                    .inner_margin(egui::Margin::symmetric(margin, 14)),
            )
            .show(ui, |ui| {
                if collapsed {
                    ui.vertical_centered(|ui| {
                        let (rect, response) =
                            ui.allocate_exact_size(egui::Vec2::splat(38.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 11, p.accent);
                        theme::paint_icon(
                            ui.painter(),
                            egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(22.0)),
                            theme::Icon::Server,
                            egui::Color32::WHITE,
                        );
                        response.on_hover_text("RemotePanel");
                    });
                } else {
                    ui.horizontal(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::Vec2::splat(34.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 10, p.accent);
                        theme::paint_icon(
                            ui.painter(),
                            egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(20.0)),
                            theme::Icon::Server,
                            egui::Color32::WHITE,
                        );
                        ui.vertical(|ui| {
                            ui.label(
                                egui::RichText::new("RemotePanel")
                                    .size(crate::theme::fs(ui, 16.0))
                                    .strong()
                                    .color(p.text),
                            );
                            ui.label(
                                egui::RichText::new("SERVER CONTROL")
                                    .size(crate::theme::fs(ui, 9.0))
                                    .color(p.muted),
                            );
                        });
                    });
                }
                ui.add_space(if collapsed { 10.0 } else { 12.0 });
                ui.separator();
                ui.add_space(6.0);

                let bottom_reserve = if collapsed { 84.0 } else { 150.0 + d * 8.0 };
                let nav_height = (ui.available_height() - bottom_reserve).max(160.0);
                egui::ScrollArea::vertical()
                    .max_height(nav_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (label, items) in NAV_GROUPS {
                            if collapsed {
                                self.nav_rail_group(ui, items);
                            } else {
                                self.nav_group(ui, label, items);
                            }
                        }
                        let addons = self.installed_addon_screens();
                        if !addons.is_empty() {
                            if collapsed {
                                self.nav_rail_group(ui, &addons);
                            } else {
                                self.nav_group(ui, "Installed services", &addons);
                            }
                        }
                    });

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(8.0);
                if collapsed {
                    ui.vertical_centered(|ui| match &host {
                        Some(host) => {
                            let (rect, response) = ui
                                .allocate_exact_size(egui::Vec2::splat(18.0), egui::Sense::hover());
                            let color = match host.status.as_str() {
                                "online" => p.success,
                                "offline" => p.danger,
                                _ => p.warning,
                            };
                            ui.painter().circle_filled(rect.center(), 4.0, color);
                            response.on_hover_text(format!("{} · {}", host.name, host.status));
                        }
                        None => {
                            let (rect, response) = ui
                                .allocate_exact_size(egui::Vec2::splat(18.0), egui::Sense::hover());
                            ui.painter().circle_filled(rect.center(), 4.0, p.warning);
                            response.on_hover_text("No server selected");
                        }
                    });
                } else {
                    theme::subtle_card(ui, |ui| {
                        ui.set_width(ui.available_width());
                        match &host {
                            Some(host) => {
                                ui.horizontal(|ui| {
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::Vec2::splat(8.0),
                                        egui::Sense::hover(),
                                    );
                                    let color = match host.status.as_str() {
                                        "online" => p.success,
                                        "offline" => p.danger,
                                        _ => p.warning,
                                    };
                                    ui.painter().circle_filled(rect.center(), 3.5, color);
                                    ui.label(
                                        egui::RichText::new(&host.name)
                                            .size(crate::theme::fs(ui, 13.0))
                                            .strong()
                                            .color(p.text),
                                    );
                                });
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{}@{}:{}",
                                        host.username, host.hostname, host.port
                                    ))
                                    .size(crate::theme::fs(ui, 10.5))
                                    .color(p.muted),
                                );
                            }
                            None => {
                                ui.label(
                                    egui::RichText::new("No server selected")
                                        .size(crate::theme::fs(ui, 12.0))
                                        .color(p.muted),
                                );
                                if theme::primary_button(ui, "Add server").clicked() {
                                    self.input.server.start_add();
                                }
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(format!("v{}  ·  MIT", env!("CARGO_PKG_VERSION")))
                            .size(crate::theme::fs(ui, 9.5))
                            .color(p.muted),
                    );
                }
            });
    }

    fn installed_addon_screens(&self) -> Vec<(Screen, theme::Icon)> {
        let mut screens = Vec::new();
        for status in &self.bus.services {
            if !status.installed {
                continue;
            }
            let icon = match status.id {
                ServiceId::PhpMyAdmin => theme::Icon::Cylinder,
                ServiceId::Redis => theme::Icon::Bolt,
                ServiceId::NodeJs | ServiceId::Composer | ServiceId::WpCli => theme::Icon::Code,
                _ => continue,
            };
            let screen = Screen::Addon(status.id);
            if !screens.iter().any(|(existing, _)| *existing == screen) {
                screens.push((screen, icon));
            }
        }
        screens
    }

    fn nav_rail_group(&mut self, ui: &mut egui::Ui, items: &[(Screen, theme::Icon)]) {
        for (screen, icon) in items {
            if theme::nav_rail_button(ui, self.screen == *screen, *icon, screen.label()).clicked() {
                self.screen = *screen;
            }
        }
        ui.add_space(3.0);
        ui.separator();
        ui.add_space(3.0);
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        let p = theme::palette_for(ui);
        let d = theme::font_delta(ui);
        egui::Panel::bottom("status")
            .exact_size(30.0 + d * 2.0)
            .frame(
                egui::Frame::new()
                    .fill(p.panel2)
                    .stroke(egui::Stroke::new(1.0, p.divider))
                    .inner_margin(egui::Margin::symmetric(16, 4)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(8.0), egui::Sense::hover());
                    ui.painter().circle_filled(
                        rect.center(),
                        3.5,
                        if self.notice_error {
                            p.danger
                        } else {
                            p.success
                        },
                    );
                    let text = if self.notice.is_empty() {
                        "Ready"
                    } else {
                        self.notice.as_str()
                    };
                    ui.label(
                        egui::RichText::new(text)
                            .size(crate::theme::fs(ui, 10.5))
                            .color(if self.notice_error { p.danger } else { p.muted }),
                    );
                    if !self.notice.is_empty()
                        && ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("×")
                                        .size(crate::theme::fs(ui, 11.0))
                                        .color(p.muted),
                                )
                                .frame(false),
                            )
                            .on_hover_text("Dismiss notice")
                            .clicked()
                    {
                        self.notice.clear();
                        self.notice_error = false;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(&self.db_path)
                                .size(crate::theme::fs(ui, 9.5))
                                .color(p.muted),
                        );
                        ui.label(
                            egui::RichText::new("SSH · 0600 store")
                                .size(crate::theme::fs(ui, 9.5))
                                .color(p.muted),
                        );
                    });
                });
            });
    }

    fn show_palette(&mut self, ctx: &egui::Context) {
        if !self.palette_open {
            return;
        }
        enum PaletteAction {
            Screen(Screen),
            AddServer,
            SwitchServer(Box<Host>),
            ToggleTheme,
            ToggleSidebar,
            FontSize(theme::FontSize),
        }
        let style = ctx.style_of(ctx.theme());
        let frame = egui::Frame::new()
            .fill(style.visuals.window_fill)
            .stroke(style.visuals.window_stroke)
            .corner_radius(12)
            .inner_margin(18);
        let mut close = false;
        let mut chosen: Option<PaletteAction> = None;
        let hosts_snapshot = self.hosts.clone();
        let current_key = self.selected.clone();
        egui::Modal::new(egui::Id::new("command_palette"))
            .frame(frame)
            .show(ctx, |ui| {
                let p = theme::palette_for(ui);
                ui.set_width(580.0);
                ui.horizontal(|ui| {
                    theme::badge_icon(ui, theme::Icon::Search, p.accent);
                    ui.label(
                        egui::RichText::new("COMMAND PALETTE")
                            .size(crate::theme::fs(ui, 10.5))
                            .strong()
                            .color(p.muted),
                    );
                });
                ui.add_space(6.0);
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.palette_query)
                        .hint_text("Jump to screen, switch server, or run action…")
                        .desired_width(f32::INFINITY)
                        .font(egui::TextStyle::Body),
                );
                if !response.has_focus() {
                    response.request_focus();
                }
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                let query = self.palette_query.trim().to_ascii_lowercase();
                let mut entries: Vec<(String, String, &'static str, PaletteAction)> = Vec::new();
                for screen in Screen::ALL {
                    if matches!(screen, Screen::Apache | Screen::Nginx) {
                        continue;
                    }
                    entries.push((
                        screen.label().to_string(),
                        screen.subtitle().to_string(),
                        "Screen",
                        PaletteAction::Screen(screen),
                    ));
                }
                for host in &hosts_snapshot {
                    if current_key.as_deref() != Some(host.key.as_str()) {
                        entries.push((
                            format!("Switch to {}", host.name),
                            format!("{}@{}:{}", host.username, host.hostname, host.port),
                            "Server",
                            PaletteAction::SwitchServer(Box::new(host.clone())),
                        ));
                    }
                }
                entries.push((
                    "Add SSH server".to_string(),
                    "Open the new server dialog".to_string(),
                    "Action",
                    PaletteAction::AddServer,
                ));
                entries.push((
                    if self.dark {
                        "Switch to Light theme".to_string()
                    } else {
                        "Switch to Dark theme".to_string()
                    },
                    "Toggle dark and light appearance".to_string(),
                    "Action",
                    PaletteAction::ToggleTheme,
                ));
                entries.push((
                    if self.sidebar_collapsed {
                        "Expand sidebar".to_string()
                    } else {
                        "Collapse sidebar".to_string()
                    },
                    "Toggle navigation sidebar  ⌘B".to_string(),
                    "Action",
                    PaletteAction::ToggleSidebar,
                ));
                for size in theme::FontSize::ALL {
                    entries.push((
                        format!("Font size: {} ({}pt)", size.label(), size.body_pt() as u32),
                        "Change application-wide text size".to_string(),
                        "View",
                        PaletteAction::FontSize(size),
                    ));
                }

                let filtered: Vec<_> = entries
                    .into_iter()
                    .filter(|(title, sub, cat, _)| {
                        query.is_empty()
                            || title.to_ascii_lowercase().contains(&query)
                            || sub.to_ascii_lowercase().contains(&query)
                            || cat.to_ascii_lowercase().contains(&query)
                    })
                    .collect();

                let mut clicked_idx: Option<usize> = None;
                egui::ScrollArea::vertical()
                    .max_height(340.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if filtered.is_empty() {
                            ui.label(
                                egui::RichText::new("No matching screens or actions.")
                                    .size(crate::theme::fs(ui, 12.0))
                                    .weak(),
                            );
                        }
                        for (idx, (title, sub, cat, _)) in filtered.iter().enumerate() {
                            let is_top = idx == 0;
                            let row_frame = egui::Frame::new()
                                .fill(if is_top {
                                    p.accent_dim.gamma_multiply(0.65)
                                } else {
                                    egui::Color32::TRANSPARENT
                                })
                                .corner_radius(7)
                                .inner_margin(egui::Margin::symmetric(10, 6));
                            let resp = row_frame
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(title)
                                                .size(crate::theme::fs(ui, 12.5))
                                                .strong()
                                                .color(p.text),
                                        );
                                        ui.label(
                                            egui::RichText::new(sub)
                                                .size(crate::theme::fs(ui, 10.5))
                                                .color(p.muted),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    egui::RichText::new(*cat)
                                                        .size(crate::theme::fs(ui, 9.5))
                                                        .strong()
                                                        .color(if is_top {
                                                            p.accent
                                                        } else {
                                                            p.muted
                                                        }),
                                                );
                                            },
                                        );
                                    });
                                })
                                .response
                                .interact(egui::Sense::click())
                                .on_hover_cursor(egui::CursorIcon::PointingHand);
                            if resp.clicked() {
                                clicked_idx = Some(idx);
                            }
                        }
                    });

                let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
                if let Some(idx) = clicked_idx.or(if enter && !filtered.is_empty() {
                    Some(0)
                } else {
                    None
                }) && let Some((_, _, _, action)) = filtered.into_iter().nth(idx)
                {
                    chosen = Some(action);
                    close = true;
                }

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("Enter select top match  ·  Esc close  ·  ⌘K toggle")
                        .size(crate::theme::fs(ui, 9.5))
                        .weak(),
                );
                if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                    close = true;
                }
            });
        if let Some(action) = chosen {
            match action {
                PaletteAction::Screen(screen) => self.screen = screen,
                PaletteAction::AddServer => {
                    self.screen = Screen::Servers;
                    self.input.server.start_add();
                }
                PaletteAction::SwitchServer(host) => self.spawn_connect(ctx, *host),
                PaletteAction::ToggleTheme => self.dark = !self.dark,
                PaletteAction::ToggleSidebar => self.sidebar_collapsed = !self.sidebar_collapsed,
                PaletteAction::FontSize(size) => self.set_font_size(size),
            }
        }
        if close {
            self.palette_open = false;
            self.palette_query.clear();
        }
    }

    pub fn tag_output(&self, ui: &mut egui::Ui, tag: &str) {
        let p = theme::palette_for(ui);
        if self.bus.loading.contains(tag) {
            theme::subtle_card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        egui::RichText::new("Working…")
                            .size(crate::theme::fs(ui, 11.5))
                            .weak(),
                    );
                });
            });
            ui.add_space(4.0);
        }
        if let Some(err) = self.bus.errors.get(tag) {
            theme::banner(ui, theme::BannerKind::Danger, "", err);
            ui.add_space(4.0);
        }
        if let Some(text) = self
            .bus
            .text
            .get(tag)
            .filter(|text| !text.trim().is_empty())
        {
            theme::card(ui, |ui| {
                ui.horizontal(|ui| {
                    theme::badge_icon(ui, theme::Icon::Terminal, p.accent);
                    theme::section_label(ui, "Output");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Copy").clicked() {
                            ui.ctx().copy_text(text.clone());
                        }
                    });
                });
                ui.separator();
                ui.add_space(4.0);
                egui::ScrollArea::vertical()
                    .max_height(240.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(text)
                                .monospace()
                                .size(crate::theme::fs(ui, 11.0))
                                .color(p.muted),
                        );
                    });
            });
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.connected && self.selected != self.last_selected {
            self.clear_results();
            self.last_selected = self.selected.clone();
        }
        self.pump();
        if ctx.input_mut(|input| {
            input.consume_key(egui::Modifiers::COMMAND, egui::Key::Plus)
                || input.consume_key(egui::Modifiers::COMMAND, egui::Key::Equals)
        }) {
            self.set_font_size(self.font_size.increase());
        }
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::Minus)) {
            self.set_font_size(self.font_size.decrease());
        }
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::Num0)) {
            self.set_font_size(theme::FontSize::Small);
        }
        if self.applied_dark != Some(self.dark) || self.applied_font_size != Some(self.font_size) {
            theme::apply(&ctx, self.dark, self.font_size);
            self.applied_dark = Some(self.dark);
            self.applied_font_size = Some(self.font_size);
        }

        if let Some(err) = self.store_error.clone() {
            let p = theme::palette_for(ui);
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(p.bg)
                        .inner_margin(egui::Margin::same(32)),
                )
                .show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(80.0);
                        theme::card(ui, |ui| {
                            ui.set_max_width(520.0);
                            ui.label(
                                egui::RichText::new("Unable to open local database")
                                    .size(crate::theme::fs(ui, 18.0))
                                    .strong()
                                    .color(p.danger),
                            );
                            ui.add_space(8.0);
                            ui.label(egui::RichText::new(&err).size(crate::theme::fs(ui, 12.0)).color(p.text));
                            ui.add_space(8.0);
                            ui.label(
                                egui::RichText::new(
                                    "RemotePanel refuses to run with a temporary in-memory database so your servers and credentials are never silently lost.",
                                )
                                .size(crate::theme::fs(ui, 11.0))
                                .color(p.muted),
                            );
                            ui.add_space(12.0);
                            if theme::primary_button(ui, "Retry").clicked() {
                                let path = std::path::PathBuf::from(&self.db_path);
                                match Store::open(&path) {
                                    Ok(store) => {
                                        gopanel_core::ssh::set_store_path(&path);
                                        self.hosts = store.list_hosts().unwrap_or_default();
                                        self.store = store;
                                        self.store_error = None;
                                        self.notice.clear();
                                        self.notice_error = false;
                                    }
                                    Err(new_err) => {
                                        self.store_error = Some(format!(
                                            "Could not open {}: {new_err}",
                                            path.display()
                                        ));
                                    }
                                }
                            }
                        });
                    });
                });
            return;
        }

        if !self.connected {
            self.connect_page(ui, &ctx);
            self.show_server_modal(&ctx);
            self.show_confirm(&ctx);
            return;
        }

        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::K)) {
            self.palette_open = !self.palette_open;
            self.palette_query.clear();
        }
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::B)) {
            self.sidebar_collapsed = !self.sidebar_collapsed;
        }

        if let Some(host) = self.current_host().cloned()
            && self.webserver_for.as_deref() != Some(host.key.as_str())
            && !self.bus.loading.contains("webservers")
        {
            self.webserver_for = Some(host.key.clone());
            self.spawn_webservers(&ctx, async move {
                let mut session = SshSession::connect(&host).await?;
                let result = gopanel_core::service::webserver::detect(&mut session).await;
                session.disconnect().await;
                result
            });
        }

        self.sidebar(ui);
        self.top_bar(ui);
        self.status_bar(ui);

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::palette_for(ui).bg)
                    .inner_margin(egui::Margin::same(24)),
            )
            .show(ui, |ui| {
                let subtitle = self
                    .current_host()
                    .map(|host| format!("{}  ·  {}", self.screen.subtitle(), host.name))
                    .unwrap_or_else(|| self.screen.subtitle().to_string());
                theme::page_header(ui, self.screen.label(), &subtitle);
                if self.screen.needs_host() && self.current_host().is_none() {
                    let add = theme::empty_state(
                        ui,
                        crate::theme::Icon::Server,
                        "No server selected",
                        "Add an SSH server or choose one from the top bar to begin.",
                        Some("Add server"),
                    );
                    if add {
                        self.screen = Screen::Servers;
                        self.input.server.start_add();
                    }
                    return;
                }
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.screen {
                        Screen::Servers => self.ui_servers(ui, &ctx),
                        Screen::Dashboard => self.ui_dashboard(ui, &ctx),
                        Screen::Configuration => self.ui_configuration(ui, &ctx),
                        Screen::SiteWizard => self.ui_site_wizard(ui, &ctx),
                        Screen::ManageSites => self.ui_manage_sites(ui, &ctx),
                        Screen::WebServer => self.ui_web_server(ui, &ctx),
                        Screen::Services => self.ui_services(ui, &ctx),
                        Screen::Apache => self.ui_apache(ui, &ctx),
                        Screen::Nginx => self.ui_nginx(ui, &ctx),
                        Screen::Mysql => self.ui_mysql(ui, &ctx),
                        Screen::Postgres => self.ui_postgres(ui, &ctx),
                        Screen::Mongo => self.ui_mongo(ui, &ctx),
                        Screen::Php => self.ui_php(ui, &ctx),
                        Screen::Postfix => self.ui_postfix(ui, &ctx),
                        Screen::Cron => self.ui_cron(ui, &ctx),
                        Screen::Ftp => self.ui_ftp(ui, &ctx),
                        Screen::Firewall => self.ui_firewall(ui, &ctx),
                        Screen::Fail2ban => self.ui_fail2ban(ui, &ctx),
                        Screen::Ssl => self.ui_ssl(ui, &ctx),
                        Screen::Docker => self.ui_docker(ui, &ctx),
                        Screen::Backups => self.ui_backups(ui, &ctx),
                        Screen::Scripts => self.ui_scripts(ui, &ctx),
                        Screen::Installers => self.ui_installers(ui, &ctx),
                        Screen::Hosts => self.ui_hosts(ui, &ctx),
                        Screen::Dns => self.ui_dns(ui, &ctx),
                        Screen::Varnish => self.ui_varnish(ui, &ctx),
                        Screen::Logs => self.ui_logs(ui, &ctx),
                        Screen::Settings => self.ui_settings(ui, &ctx),
                        Screen::Addon(id) => self.ui_addon_page(ui, &ctx, id),
                    });
            });
        self.show_server_modal(&ctx);
        self.show_palette(&ctx);
        self.show_confirm(&ctx);
    }
}

fn dashboard_layout_path(db_path: &std::path::Path) -> Option<std::path::PathBuf> {
    let parent = db_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())?;
    Some(parent.join("dashboard_layout.txt"))
}

fn font_size_path(db_path: &std::path::Path) -> Option<std::path::PathBuf> {
    let parent = db_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())?;
    Some(parent.join("font_size.txt"))
}
