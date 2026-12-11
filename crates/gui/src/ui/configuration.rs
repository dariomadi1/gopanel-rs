use std::time::Duration;

use eframe::egui;
use gopanel_core::service::{php, settings};
use gopanel_core::ssh::SshSession;

use crate::app::{App, ConfigData, ConfigTab, Screen};
use crate::theme::{self, Icon};

impl App {
    pub fn ui_configuration(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };

        let web = self.bus.webservers.clone();
        let show_apache = web.apache.is_some();
        let show_nginx = web.nginx.is_some();
        let tabs: Vec<ConfigTab> = ConfigTab::ALL
            .into_iter()
            .filter(|tab| match tab {
                ConfigTab::Apache => show_apache,
                ConfigTab::Nginx => show_nginx,
                _ => true,
            })
            .collect();
        if !tabs.contains(&self.config_tab) {
            self.config_tab = *tabs.first().unwrap_or(&ConfigTab::Mysql);
        }
        let tab = self.config_tab;
        let load_key = (host.key.clone(), tab);
        if self.config_loaded.as_ref() != Some(&load_key) && !self.bus.loading.contains(tab.tag()) {
            self.config_loaded = Some(load_key);
            let target = host.clone();
            match tab {
                ConfigTab::Apache => self.spawn_config(ctx, tab, async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = settings::load_apache(&mut session)
                        .await
                        .map_err(|err| err.to_string());
                    session.disconnect().await;
                    Ok(ConfigData::Apache(result))
                }),
                ConfigTab::Nginx => self.spawn_config(ctx, tab, async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = settings::load_nginx(&mut session)
                        .await
                        .map_err(|err| err.to_string());
                    session.disconnect().await;
                    Ok(ConfigData::Nginx(result))
                }),
                ConfigTab::Php => self.spawn_config(ctx, tab, async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = settings::load_php(&mut session)
                        .await
                        .map_err(|err| err.to_string());
                    session.disconnect().await;
                    Ok(ConfigData::Php(result))
                }),
                ConfigTab::Modules => self.spawn_config(ctx, tab, async move {
                    let mut session = SshSession::connect(&target).await?;
                    let versions = php::list_versions(&mut session).await?;
                    let version = versions.last().cloned().unwrap_or_default();
                    let result = if version.is_empty() {
                        Err("No installed PHP version.".into())
                    } else {
                        settings::list_php_modules(&mut session, &version)
                            .await
                            .map_err(|err| err.to_string())
                    };
                    session.disconnect().await;
                    Ok(ConfigData::PhpModules { version, result })
                }),
                ConfigTab::Fail2ban => self.spawn_config(ctx, tab, async move {
                    let mut session = SshSession::connect(&target).await?;
                    let settings_result = settings::load_fail2ban(&mut session)
                        .await
                        .map_err(|err| err.to_string());
                    let jails_result = settings::list_jails(&mut session)
                        .await
                        .map_err(|err| err.to_string());
                    session.disconnect().await;
                    Ok(ConfigData::Fail2ban {
                        settings: settings_result,
                        jails: jails_result,
                    })
                }),
                ConfigTab::System => self.spawn_config(ctx, tab, async move {
                    let mut session = SshSession::connect(&target).await?;
                    let updates = settings::list_update_details(&mut session)
                        .await
                        .map_err(|err| err.to_string());
                    let hostname = session
                        .exec("hostname")
                        .await
                        .map(|out| out.stdout.trim().to_string())
                        .map_err(|err| err.to_string());
                    session.disconnect().await;
                    Ok(ConfigData::System { updates, hostname })
                }),
                ConfigTab::Mysql => self.spawn_config(ctx, tab, async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = match session
                        .sudo("mysql -N -B -e 'SELECT VERSION()'")
                        .await
                    {
                        Ok(out) if out.ok() => Ok(out.stdout.trim().to_string()),
                        Ok(out) => Err(format!(
                            "Cannot connect to the database server with the provided root password. {}",
                            out.detail()
                        )),
                        Err(err) => Err(err.to_string()),
                    };
                    session.disconnect().await;
                    Ok(ConfigData::Mysql(result))
                }),
            }
        }

        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                for tab in &tabs {
                    if theme::tab(ui, self.config_tab == *tab, tab.label()).clicked() {
                        self.config_tab = *tab;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::icon_button(ui, Icon::Refresh, "Reload this tab").clicked() {
                        self.config_loaded = None;
                    }
                });
            });
        });
        if !show_apache && !show_nginx {
            ui.add_space(8.0);
            theme::subtle_card(ui, |ui| {
                ui.label(
                    egui::RichText::new(
                        "No web server detected. Install Apache or nginx from the Web Server page to enable those settings.",
                    )
                    .size(crate::theme::fs(ui, 11.0))
                    .weak(),
                );
            });
        } else if web.both_running() {
            ui.add_space(8.0);
            theme::subtle_card(ui, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Both Apache and nginx are running. Only one can listen on ports 80/443; stop or remove the unused one from the Web Server page.",
                    )
                    .size(crate::theme::fs(ui, 11.0))
                    .color(theme::palette_for(ui).warning),
                );
            });
        }
        ui.add_space(10.0);

        match self.config_tab {
            ConfigTab::Mysql => self.config_mysql(ui),
            ConfigTab::Apache => self.config_apache(ui, ctx, &host),
            ConfigTab::Nginx => self.config_nginx(ui, ctx, &host),
            ConfigTab::Php => self.config_php(ui, ctx, &host),
            ConfigTab::Modules => self.config_modules(ui, ctx, &host),
            ConfigTab::Fail2ban => self.config_fail2ban(ui, ctx, &host),
            ConfigTab::System => self.config_system(ui, ctx, &host),
        }

        self.tag_output(ui, "config.apache.save");
        self.tag_output(ui, "config.nginx.save");
        self.tag_output(ui, "config.php.save");
        self.tag_output(ui, "config.php.install");
        self.tag_output(ui, "config.php.module");
        self.tag_output(ui, "config.fail2ban.save");
        self.tag_output(ui, "config.fail2ban.jail");
        self.tag_output(ui, "config.system.hostname");
        self.tag_output(ui, "config.system.upgrade");
    }

    fn config_mysql(&mut self, ui: &mut egui::Ui) {
        if let Some(err) = &self.bus.mysql_version_err {
            unavailable(ui, "MySQL", err);
            return;
        }
        let Some(version) = &self.bus.mysql_version else {
            loading(ui, "Checking MySQL");
            return;
        };
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                theme::status_pill(ui, "Connected", ui.visuals().widgets.active.bg_stroke.color);
                ui.label(
                    egui::RichText::new(version)
                        .size(crate::theme::fs(ui, 12.0))
                        .strong(),
                );
            });
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(
                    "Database settings live in the MySQL configuration files. Use the Databases screen to manage databases and users, or the advanced editor for raw configuration.",
                )
                .size(crate::theme::fs(ui, 11.5))
                .weak(),
            );
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if theme::primary_button(ui, "Open Databases").clicked() {
                    self.screen = Screen::Mysql;
                }
                if ui.button("Refresh").clicked() {
                    self.config_loaded = None;
                }
            });
        });
    }

    fn config_apache(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, host: &gopanel_core::Host) {
        if let Some(err) = &self.bus.apache_settings_err {
            unavailable(ui, "Apache", err);
            return;
        }
        let Some(mut value) = self.bus.apache_settings.clone() else {
            loading(ui, "Loading Apache settings");
            return;
        };

        ui.horizontal(|ui| {
            if ui.button("Advanced Editor").clicked() {
                self.screen = Screen::Apache;
            }
            ui.label(
                egui::RichText::new(
                    "Managed include: /etc/apache2/conf-available/gopanel-settings.conf",
                )
                .size(crate::theme::fs(ui, 10.5))
                .weak(),
            );
        });
        ui.add_space(8.0);

        settings_card(ui, "GLOBAL SETTINGS", |ui| {
            row_text(
                ui,
                "AccessFileName",
                "The name of the file to look for in each directory for additional configuration directives.",
                &mut value.access_file_name,
                220.0,
            );
            row_toggle(
                ui,
                "HostnameLookups",
                "Log the names of clients instead of just their IP addresses.",
                &mut value.hostname_lookups,
            );
            row_toggle(
                ui,
                "KeepAlive",
                "Allow persistent connections (more than one request per connection).",
                &mut value.keep_alive,
            );
            row_text(
                ui,
                "KeepAliveTimeout",
                "Seconds to wait for the next request on a persistent connection.",
                &mut value.keep_alive_timeout,
                160.0,
            );
            row_select(
                ui,
                "LogLevel",
                "Severity of messages logged to the error log.",
                &mut value.log_level,
                &[
                    "emerg", "alert", "crit", "error", "warn", "notice", "info", "debug",
                ],
                160.0,
            );
            row_text(
                ui,
                "MaxKeepAliveRequests",
                "Maximum requests per persistent connection; 0 means unlimited.",
                &mut value.max_keep_alive_requests,
                160.0,
            );
            row_text(
                ui,
                "Timeout",
                "Seconds the server waits for certain events before failing a request.",
                &mut value.timeout,
                160.0,
            );
        });
        ui.add_space(10.0);
        settings_card(ui, "SECURITY SETTINGS", |ui| {
            row_toggle(
                ui,
                "ServerSignature",
                "Add a line with the server version and virtual host name to server-generated pages.",
                &mut value.server_signature,
            );
            row_select(
                ui,
                "ServerTokens",
                "Information returned in the Server HTTP response header.",
                &mut value.server_tokens,
                &[
                    "Full",
                    "OS",
                    "Minimal",
                    "Minor",
                    "Major",
                    "Prod",
                    "ProductOnly",
                ],
                160.0,
            );
            row_toggle(
                ui,
                "TraceEnable",
                "Allow the TRACE method.",
                &mut value.trace_enable,
            );
        });

        self.bus.apache_settings = Some(value.clone());
        ui.add_space(10.0);
        if save_bar(ui) {
            let target = host.clone();
            let value = value.clone();
            self.spawn_text(ctx, "config.apache.save", async move {
                let mut session = SshSession::connect(&target).await?;
                let result = settings::save_apache(&mut session, &value).await;
                session.disconnect().await;
                result
            });
        }
    }

    fn config_nginx(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, host: &gopanel_core::Host) {
        if let Some(err) = &self.bus.nginx_settings_err {
            unavailable(ui, "nginx", err);
            return;
        }
        let Some(mut value) = self.bus.nginx_settings.clone() else {
            loading(ui, "Loading nginx settings");
            return;
        };

        ui.horizontal(|ui| {
            if ui.button("Advanced Editor").clicked() {
                self.screen = Screen::Nginx;
            }
            ui.label(
                egui::RichText::new("Worker directives are written to nginx.conf; HTTP settings use conf.d/gopanel-settings.conf.")
                    .size(crate::theme::fs(ui, 10.5))
                    .weak(),
            );
        });
        ui.add_space(8.0);

        settings_card(ui, "GENERAL", |ui| {
            row_text(
                ui,
                "Worker Processes",
                "Number of worker processes.",
                &mut value.worker_processes,
                160.0,
            );
        });
        ui.add_space(10.0);
        settings_card(ui, "EVENTS", |ui| {
            row_text(
                ui,
                "Worker Connections",
                "Maximum simultaneous connections that can be opened by a worker process.",
                &mut value.worker_connections,
                160.0,
            );
        });
        ui.add_space(10.0);
        settings_card(ui, "HTTP", |ui| {
            row_toggle(
                ui,
                "SendFile",
                "Enables or disables the use of sendfile().",
                &mut value.send_file,
            );
            row_toggle(
                ui,
                "TCP Nopush",
                "Enables or disables the use of TCP_CORK.",
                &mut value.tcp_nopush,
            );
            row_toggle(
                ui,
                "TCP No Delay",
                "Enables or disables the use of TCP_NODELAY.",
                &mut value.tcp_nodelay,
            );
            row_text(
                ui,
                "Keep Alive Timeout",
                "Timeout during which a keep-alive client connection stays open.",
                &mut value.keepalive_timeout,
                160.0,
            );
            row_text(
                ui,
                "Types Hash Tables Maximum Size",
                "Sets the maximum size of the types hash tables.",
                &mut value.types_hash_max_size,
                160.0,
            );
            row_toggle(
                ui,
                "Server Tokens",
                "Emit the nginx version in error pages and the Server header.",
                &mut value.server_tokens,
            );
            row_toggle(
                ui,
                "Gzip",
                "Enables or disables gzipping of responses.",
                &mut value.gzip,
            );
            row_text(
                ui,
                "Gzip Disabled",
                "Disables gzipping for requests whose User-Agent matches these expressions.",
                &mut value.gzip_disabled,
                260.0,
            );
            row_text(
                ui,
                "Client Max Body Size",
                "Maximum allowed size of the client request body.",
                &mut value.client_max_body_size,
                160.0,
            );
        });

        self.bus.nginx_settings = Some(value.clone());
        ui.add_space(10.0);
        if save_bar(ui) {
            let target = host.clone();
            let value = value.clone();
            self.spawn_text(ctx, "config.nginx.save", async move {
                let mut session = SshSession::connect(&target).await?;
                let result = settings::save_nginx(&mut session, &value).await;
                session.disconnect().await;
                result
            });
        }
    }

    fn config_php(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, host: &gopanel_core::Host) {
        if let Some(err) = &self.bus.php_settings_err {
            unavailable(ui, "PHP", err);
            return;
        }
        let Some(mut value) = self.bus.php_settings.clone() else {
            loading(ui, "Loading PHP settings");
            return;
        };

        ui.horizontal(|ui| {
            if ui.button("Advanced Editor").clicked() {
                self.screen = Screen::Php;
            }
            ui.label(
                egui::RichText::new("php.ini edits are applied to the primary FPM/Apache SAPI.")
                    .size(crate::theme::fs(ui, 10.5))
                    .weak(),
            );
        });
        ui.add_space(8.0);

        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("INSTALLED VERSIONS")
                        .size(crate::theme::fs(ui, 10.0))
                        .strong()
                        .color(ui.visuals().weak_text_color()),
                );
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let version_label = if value.version_full.is_empty() {
                    value.version.clone()
                } else {
                    value.version_full.clone()
                };
                theme::status_pill(
                    ui,
                    &format!("PHP {version_label}"),
                    ui.visuals().selection.bg_fill,
                );
                theme::status_pill(ui, "Primary", ui.visuals().selection.bg_fill);
                if value.sapi == "fpm" {
                    theme::status_pill(ui, "FPM", ui.visuals().widgets.active.bg_stroke.color);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Restart FPM").clicked() {
                        let target = host.clone();
                        let version = value.version.clone();
                        self.spawn_text(ctx, "config.php.save", async move {
                            let mut session = SshSession::connect(&target).await?;
                            let result = php::restart(&mut session, &version).await;
                            session.disconnect().await;
                            result.map(|_| format!("PHP {version} FPM restarted"))
                        });
                    }
                });
            });
        });

        ui.add_space(10.0);
        theme::card(ui, |ui| {
            ui.label(
                egui::RichText::new("AVAILABLE TO INSTALL")
                    .size(crate::theme::fs(ui, 10.0))
                    .strong()
                    .color(ui.visuals().weak_text_color()),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for version in ["7.4", "8.0", "8.1", "8.2", "8.3", "8.4"] {
                    if version == value.version {
                        theme::status_pill(ui, "Installed", ui.visuals().selection.bg_fill);
                    } else {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(format!("PHP {version}   +")).size(crate::theme::fs(ui, 11.5)),
                                )
                                .min_size(egui::vec2(140.0, 30.0)),
                            )
                            .clicked()
                        {
                            let target = host.clone();
                            let version = version.to_string();
                            self.ask_confirm(
                                "Install PHP version",
                                format!(
                                    "Install PHP {version} from the distribution repositories? It may not be available without an additional repository."
                                ),
                                move |app, ctx| {
                                    app.spawn_text(ctx, "config.php.install", async move {
                                        let mut session = SshSession::connect(&target).await?;
                                        let result = settings::install_php_version(&mut session, &version).await;
                                        session.disconnect().await;
                                        result
                                    });
                                },
                            );
                        }
                    }
                }
            });
        });

        ui.add_space(10.0);
        settings_card(ui, "MISCELLANEOUS", |ui| {
            row_toggle(
                ui,
                "short_open_tag",
                "Allow the use of short open tags (<? ?>).",
                &mut value.short_open_tag,
            );
            row_toggle(
                ui,
                "allow_url_fopen",
                "Enable URL-aware fopen wrappers.",
                &mut value.allow_url_fopen,
            );
            row_toggle(
                ui,
                "allow_url_include",
                "Allow URL-aware include/require.",
                &mut value.allow_url_include,
            );
            row_toggle(
                ui,
                "display_errors",
                "Show PHP errors in the browser. Off in production.",
                &mut value.display_errors,
            );
            row_toggle(
                ui,
                "log_errors",
                "Log PHP errors to the server error log.",
                &mut value.log_errors,
            );
            row_toggle(
                ui,
                "expose_php",
                "Add the X-Powered-By header. Off for hardening.",
                &mut value.expose_php,
            );
            row_text(
                ui,
                "precision",
                "Number of significant digits displayed in floating point numbers.",
                &mut value.precision,
                160.0,
            );
        });
        ui.add_space(10.0);
        settings_card(ui, "RESOURCES", |ui| {
            row_text(
                ui,
                "max_execution_time",
                "Maximum script execution time in seconds. 0 = disabled.",
                &mut value.max_execution_time,
                160.0,
            );
            row_text(
                ui,
                "memory_limit",
                "Maximum memory a script may consume.",
                &mut value.memory_limit,
                160.0,
            );
            row_text(
                ui,
                "post_max_size",
                "Maximum size of POST data.",
                &mut value.post_max_size,
                160.0,
            );
            row_text(
                ui,
                "upload_max_filesize",
                "Maximum size of an uploaded file.",
                &mut value.upload_max_filesize,
                160.0,
            );
        });

        self.bus.php_settings = Some(value.clone());
        ui.add_space(10.0);
        if save_bar(ui) {
            let target = host.clone();
            let value = value.clone();
            self.spawn_text(ctx, "config.php.save", async move {
                let mut session = SshSession::connect(&target).await?;
                let result = settings::save_php(&mut session, &value).await;
                session.disconnect().await;
                result
            });
        }
    }

    fn config_modules(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        host: &gopanel_core::Host,
    ) {
        if let Some(err) = &self.bus.php_modules_err {
            unavailable(ui, "PHP modules", err);
            return;
        }
        if self.bus.php_modules.is_empty() {
            loading(ui, "Loading PHP modules");
            return;
        }
        let version = self.bus.php_version.clone();
        ui.label(
            egui::RichText::new(format!(
                "PHP {version} modules. Toggling runs phpenmod/phpdismod and restarts PHP-FPM."
            ))
            .size(crate::theme::fs(ui, 11.0))
            .weak(),
        );
        ui.add_space(8.0);
        let mut modules = self.bus.php_modules.clone();
        theme::card(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(560.0)
                .show(ui, |ui| {
                    for module in &mut modules {
                        let description = module_description(&module.name);
                        let changed =
                            row_toggle_response(ui, &module.name, description, &mut module.enabled);
                        if changed {
                            let target = host.clone();
                            let version = version.clone();
                            let name = module.name.clone();
                            let enabled = module.enabled;
                            self.spawn_text(ctx, "config.php.module", async move {
                                let mut session = SshSession::connect(&target).await?;
                                let result = settings::set_php_module(
                                    &mut session,
                                    &version,
                                    &name,
                                    enabled,
                                )
                                .await;
                                session.disconnect().await;
                                result.map(|_| {
                                    format!(
                                        "{} {}",
                                        name,
                                        if enabled { "enabled" } else { "disabled" }
                                    )
                                })
                            });
                        }
                    }
                });
        });
        self.bus.php_modules = modules;
    }

    fn config_fail2ban(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        host: &gopanel_core::Host,
    ) {
        if let Some(err) = &self.bus.fail2ban_settings_err {
            unavailable(ui, "Fail2Ban", err);
            return;
        }
        let Some(mut value) = self.bus.fail2ban_settings.clone() else {
            loading(ui, "Loading Fail2Ban settings");
            return;
        };
        settings_card(ui, "GLOBAL SETTINGS", |ui| {
            row_text(
                ui,
                "bantime",
                "Duration of the ban (e.g. 10m, 1h, 1d).",
                &mut value.bantime,
                200.0,
            );
            row_text(
                ui,
                "findtime",
                "Window in which failures are counted.",
                &mut value.findtime,
                200.0,
            );
            row_text(
                ui,
                "maxretry",
                "Number of failures before a ban.",
                &mut value.maxretry,
                200.0,
            );
            row_text(
                ui,
                "ignoreip",
                "Addresses/CIDRs that are never banned.",
                &mut value.ignoreip,
                320.0,
            );
        });

        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section_label(ui, "Jails");
            if let Some(err) = &self.bus.fail2ban_jails_err {
                ui.colored_label(ui.visuals().error_fg_color, err);
            }
            if self.bus.fail2ban_jails.is_empty() {
                ui.label(
                    egui::RichText::new("No active jails.")
                        .weak()
                        .size(crate::theme::fs(ui, 11.5)),
                );
            } else {
                let jails = self.bus.fail2ban_jails.clone();
                for jail in &jails {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(jail).size(crate::theme::fs(ui, 12.0)));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Stop").clicked() {
                                let target = host.clone();
                                let jail = jail.clone();
                                self.spawn_text(ctx, "config.fail2ban.jail", async move {
                                    let mut session = SshSession::connect(&target).await?;
                                    let result =
                                        settings::set_jail(&mut session, &jail, false).await;
                                    session.disconnect().await;
                                    result.map(|_| format!("Stopped jail {jail}"))
                                });
                            }
                            theme::status_pill(
                                ui,
                                "Active",
                                ui.visuals().widgets.active.bg_stroke.color,
                            );
                        });
                    });
                    ui.separator();
                }
            }
            ui.label(
                egui::RichText::new("Jail buttons change runtime state. Save Settings writes the [DEFAULT] block to jail.local.")
                    .size(crate::theme::fs(ui, 10.5))
                    .weak(),
            );
        });

        self.bus.fail2ban_settings = Some(value.clone());
        ui.add_space(10.0);
        if save_bar(ui) {
            let target = host.clone();
            let value = value.clone();
            self.spawn_text(ctx, "config.fail2ban.save", async move {
                let mut session = SshSession::connect(&target).await?;
                let result = settings::save_fail2ban(&mut session, &value).await;
                session.disconnect().await;
                result
            });
        }
    }

    fn config_system(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, host: &gopanel_core::Host) {
        let mut hostname = self.bus.config_hostname.clone();
        let mut save_hostname = false;
        theme::card(ui, |ui| {
            theme::section_label(ui, "System settings");
            save_hostname = row_text_with_button(
                ui,
                "Hostname",
                "The server's hostname.",
                &mut hostname,
                260.0,
                "Save",
            );
        });
        self.bus.config_hostname = hostname.clone();
        if save_hostname {
            let target = host.clone();
            let name = hostname.clone();
            self.spawn_text(ctx, "config.system.hostname", async move {
                let mut session = SshSession::connect(&target).await?;
                let result = settings::set_hostname(&mut session, &name).await;
                session.disconnect().await;
                result.map(|_| format!("Hostname set to {name}"))
            });
        }

        ui.add_space(10.0);
        let checking = self.bus.loading.contains("config.system.updates");
        let installing = self.bus.loading.contains("config.system.upgrade");
        let loading_tab = self.bus.loading.contains("config.system");
        let busy = checking || installing || loading_tab;
        let can_install = !busy && !self.bus.updates.is_empty();
        let count = self.bus.updates.len();
        let last_checked = self
            .updates_checked_at
            .map(|at| format_elapsed(at.elapsed()))
            .unwrap_or_else(|| "not checked yet".into());
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                theme::section_label(ui, "System updates");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(if checking {
                            "Checking…".to_string()
                        } else {
                            format!("{count} available  ·  checked {last_checked}")
                        })
                        .size(crate::theme::fs(ui, 10.5))
                        .weak(),
                    );
                });
            });
            if let Some(err) = &self.bus.updates_err {
                ui.colored_label(ui.visuals().error_fg_color, err);
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        !busy,
                        egui::Button::new(if checking {
                            "Checking…"
                        } else {
                            "Check for updates"
                        }),
                    )
                    .clicked()
                {
                    self.spawn_system_updates(ctx, host.clone());
                }
                let install_label = if installing {
                    "Installing…"
                } else if self.updates_checked_at.is_some() && self.bus.updates.is_empty() {
                    "All Updates Installed"
                } else {
                    "Install All Updates"
                };
                if ui
                    .add_enabled(
                        can_install,
                        egui::Button::new(
                            egui::RichText::new(install_label)
                                .strong()
                                .color(egui::Color32::WHITE),
                        )
                        .fill(ui.visuals().selection.bg_fill)
                        .corner_radius(8)
                        .min_size(egui::Vec2::new(0.0, 32.0)),
                    )
                    .clicked()
                {
                    let target = host.clone();
                    self.ask_confirm(
                        "Install system updates",
                        "Run a full package upgrade on this server? This can take a long time and may restart services.",
                        move |app, ctx| {
                            app.spawn_system_upgrade(ctx, target);
                        },
                    );
                }
            });

            if checking {
                ctx.request_repaint_after(Duration::from_millis(150));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        egui::RichText::new("Refreshing package index…")
                            .size(crate::theme::fs(ui, 10.5))
                            .weak(),
                    );
                });
            } else if installing {
                ctx.request_repaint_after(Duration::from_millis(150));
                let elapsed = self
                    .update_install_started
                    .map(|started| started.elapsed())
                    .unwrap_or_default();
                let fraction = (0.05 + elapsed.as_secs_f32() / 900.0 * 0.85).clamp(0.05, 0.92);
                ui.add_space(8.0);
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .animate(true)
                        .desired_height(16.0)
                        .fill(ui.visuals().selection.bg_fill),
                );
                ui.label(
                    egui::RichText::new(format!(
                        "Installing all updates… estimated {:.0}% · elapsed {}. Keep this screen open; the SSH session remains active.",
                        fraction * 100.0,
                        format_duration(elapsed)
                    ))
                    .size(crate::theme::fs(ui, 10.5))
                    .weak(),
                );
            } else if loading_tab {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        egui::RichText::new("Loading update status…")
                            .size(crate::theme::fs(ui, 10.5))
                            .weak(),
                    );
                });
            }

            let install_error = self.bus.errors.get("config.system.upgrade");
            let install_output = self.bus.text.get("config.system.upgrade");
            if !installing {
                if let Some(err) = install_error {
                    ui.add_space(8.0);
                    update_banner(ui, false, "System update failed", Some(err), None);
                } else if install_output.is_some() {
                    ui.add_space(8.0);
                    update_banner(
                        ui,
                        true,
                        "All updates installed successfully",
                        Some(&format!(
                            "Package upgrade finished{}. The update list has been refreshed.",
                            self.update_install_finished
                                .map(|duration| format!(" in {}", format_duration(duration)))
                                .unwrap_or_default()
                        )),
                        None,
                    );
                    if let Some(log) = install_output.filter(|log| !log.trim().is_empty()) {
                        egui::CollapsingHeader::new(
                            egui::RichText::new("Installation log")
                                .size(crate::theme::fs(ui, 11.0)),
                        )
                        .id_salt("system_upgrade_log")
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(220.0)
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(log)
                                            .monospace()
                                            .size(crate::theme::fs(ui, 10.0))
                                            .color(ui.visuals().weak_text_color()),
                                    );
                                });
                        });
                    }
                } else if let Some(message) = &self.bus.updates_message {
                    ui.add_space(8.0);
                    update_banner(ui, count == 0, message, None, None);
                }
            }

            ui.add_space(8.0);
            if self.bus.updates.is_empty() {
                ui.label(
                    egui::RichText::new(if checking {
                        "Querying the package manager…"
                    } else if self.updates_checked_at.is_some() {
                        "System is up to date. No package updates are available."
                    } else {
                        "Run “Check for updates” to query the server."
                    })
                    .size(crate::theme::fs(ui, 11.5))
                    .weak(),
                );
            } else {
                egui::ScrollArea::vertical()
                    .max_height(440.0)
                    .show(ui, |ui| {
                        egui::Grid::new("updates_grid")
                            .striped(true)
                            .num_columns(3)
                            .spacing([24.0, 7.0])
                            .show(ui, |ui| {
                                for header in ["PACKAGE", "CURRENT", "AVAILABLE"] {
                                    ui.label(
                                        egui::RichText::new(header)
                                            .size(crate::theme::fs(ui, 9.5))
                                            .strong()
                                            .color(ui.visuals().weak_text_color()),
                                    );
                                }
                                ui.end_row();
                                for entry in &self.bus.updates {
                                    ui.label(
                                        egui::RichText::new(&entry.package)
                                            .size(crate::theme::fs(ui, 11.0)),
                                    );
                                    ui.label(
                                        egui::RichText::new(&entry.current)
                                            .monospace()
                                            .size(crate::theme::fs(ui, 10.0))
                                            .weak(),
                                    );
                                    ui.label(
                                        egui::RichText::new(&entry.available)
                                            .monospace()
                                            .size(crate::theme::fs(ui, 10.0)),
                                    );
                                    ui.end_row();
                                }
                            });
                    });
            }
        });
    }
}

// ---------------------------------------------------------------------------
// Row helpers
// ---------------------------------------------------------------------------

fn update_banner(
    ui: &mut egui::Ui,
    success: bool,
    title: &str,
    detail: Option<&str>,
    duration: Option<std::time::Duration>,
) {
    let p = theme::palette_for(ui);
    let color = if success { p.success } else { p.danger };
    egui::Frame::new()
        .fill(color.gamma_multiply(0.10))
        .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.42)))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::Vec2::splat(18.0), egui::Sense::hover());
                theme::paint_icon(
                    ui.painter(),
                    egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(16.0)),
                    if success { Icon::Check } else { Icon::Warning },
                    color,
                );
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(title)
                            .size(crate::theme::fs(ui, 12.0))
                            .strong()
                            .color(color),
                    );
                    if let Some(detail) = detail {
                        ui.label(
                            egui::RichText::new(detail)
                                .size(crate::theme::fs(ui, 10.5))
                                .color(ui.visuals().weak_text_color()),
                        );
                    }
                    if let Some(duration) = duration {
                        ui.label(
                            egui::RichText::new(format!(
                                "Completed in {}.",
                                format_duration(duration)
                            ))
                            .size(crate::theme::fs(ui, 10.5))
                            .color(ui.visuals().weak_text_color()),
                        );
                    }
                });
            });
        });
}

fn format_duration(duration: std::time::Duration) -> String {
    let seconds = duration.as_secs();
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds < 3600 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else {
        format!("{}h {}m", seconds / 3600, (seconds % 3600) / 60)
    }
}

fn format_elapsed(duration: std::time::Duration) -> String {
    if duration.as_secs() < 2 {
        "just now".into()
    } else {
        format!("{} ago", format_duration(duration))
    }
}

fn module_description(name: &str) -> &'static str {
    match name.to_ascii_lowercase().as_str() {
        "bcmath" => {
            "Arbitrary precision mathematics. Required by WooCommerce for price calculations."
        }
        "curl" => "Client URL library. Connect to many different servers and protocols.",
        "gd" => "Create and manipulate image files in GIF, PNG, JPEG, WBMP, and XPM formats.",
        "imagick" => "Create and modify images using the ImageMagick API.",
        "imap" => "Operate with IMAP, POP3, and NNTP mail protocols.",
        "intl" => "Internationalization functions for locale-aware formatting and transliteration.",
        "ldap" => "Lightweight Directory Access Protocol for directory servers and authentication.",
        "mbstring" => {
            "Handle multibyte character encodings. Required by WordPress and most frameworks."
        }
        "mysqli" => "Access MySQL and MariaDB databases with the standard MySQL driver.",
        "pdo" => "PHP Data Objects — unified database access interface.",
        "pdo_mysql" => "PDO driver for MySQL and MariaDB databases.",
        "pdo_sqlite" => "PDO driver for SQLite databases.",
        "soap" => "SOAP web services client and server.",
        "sqlite3" => "SQLite version 3 database support.",
        "xsl" => "XSL transformations using the libxslt library.",
        "zip" => "Read, write, and extract ZIP archives. Required for WordPress uploads.",
        "redis" => "Communicate with the Redis key-value store for caching and sessions.",
        "opcache" => "Bytecode cache for improved PHP performance.",
        _ => "PHP extension.",
    }
}

fn settings_card(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    theme::card(ui, |ui| {
        theme::section_label(ui, title);
        add(ui);
    });
}

fn row_text(ui: &mut egui::Ui, label: &str, description: &str, value: &mut String, width: f32) {
    row_layout(ui, label, description, width + 12.0, |ui| {
        ui.add(
            egui::TextEdit::singleline(value)
                .desired_width(width)
                .horizontal_align(egui::Align::RIGHT),
        );
    });
}

fn row_toggle(ui: &mut egui::Ui, label: &str, description: &str, value: &mut bool) {
    row_toggle_response(ui, label, description, value);
}

fn row_toggle_response(
    ui: &mut egui::Ui,
    label: &str,
    description: &str,
    value: &mut bool,
) -> bool {
    let mut changed = false;
    row_layout(ui, label, description, 60.0, |ui| {
        if theme::toggle(ui, value).changed() {
            changed = true;
        }
    });
    changed
}

fn row_select(
    ui: &mut egui::Ui,
    label: &str,
    description: &str,
    value: &mut String,
    options: &[&str],
    width: f32,
) {
    row_layout(ui, label, description, width + 12.0, |ui| {
        egui::ComboBox::from_id_salt(label)
            .selected_text(value.clone())
            .width(width)
            .show_ui(ui, |ui| {
                for option in options {
                    ui.selectable_value(value, option.to_string(), *option);
                }
            });
    });
}

fn row_text_with_button(
    ui: &mut egui::Ui,
    label: &str,
    description: &str,
    value: &mut String,
    width: f32,
    button: &str,
) -> bool {
    let mut clicked = false;
    row_layout(ui, label, description, width + 80.0, |ui| {
        if ui.button(button).clicked() {
            clicked = true;
        }
        ui.add(
            egui::TextEdit::singleline(value)
                .desired_width(width)
                .horizontal_align(egui::Align::RIGHT),
        );
    });
    clicked
}

fn row_layout(
    ui: &mut egui::Ui,
    label: &str,
    description: &str,
    control_width: f32,
    control: impl FnOnce(&mut egui::Ui),
) {
    let left_width = (ui.available_width() - control_width - 24.0).max(220.0);
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(left_width, 60.0),
            egui::Layout::top_down(egui::Align::LEFT),
            |ui| {
                ui.label(
                    egui::RichText::new(label)
                        .size(crate::theme::fs(ui, 12.5))
                        .strong(),
                );
                ui.label(
                    egui::RichText::new(description)
                        .size(crate::theme::fs(ui, 10.5))
                        .weak(),
                );
            },
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            control(ui);
        });
    });
    ui.separator();
}

fn save_bar(ui: &mut egui::Ui) -> bool {
    let mut save = false;
    ui.horizontal(|ui| {
        save = theme::primary_button(ui, "Save Settings").clicked();
        ui.label(
            egui::RichText::new(
                "Changes are validated with configtest and rolled back on failure.",
            )
            .size(crate::theme::fs(ui, 10.5))
            .weak(),
        );
    });
    save
}

fn loading(ui: &mut egui::Ui, what: &str) {
    theme::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(
                egui::RichText::new(format!("{what}…"))
                    .size(crate::theme::fs(ui, 11.5))
                    .weak(),
            );
        });
    });
}

fn unavailable(ui: &mut egui::Ui, service: &str, error: &str) {
    theme::card(ui, |ui| {
        ui.vertical_centered(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(46.0), egui::Sense::hover());
            ui.painter().circle_stroke(
                rect.center(),
                21.0,
                egui::Stroke::new(1.5, ui.visuals().weak_text_color()),
            );
            theme::paint_icon(
                ui.painter(),
                egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(22.0)),
                Icon::Warning,
                ui.visuals().weak_text_color(),
            );
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new("Not Available")
                    .size(crate::theme::fs(ui, 20.0))
                    .strong(),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(error)
                    .size(crate::theme::fs(ui, 11.5))
                    .color(ui.visuals().weak_text_color()),
            );
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(format!(
                    "Install or repair {service} from the Services screen, then reload this tab."
                ))
                .size(crate::theme::fs(ui, 10.5))
                .weak(),
            );
        });
    });
}
