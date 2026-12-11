use eframe::egui;
use gopanel_core::model::ServiceCredential;
use gopanel_core::service::addons::{self, AddonInfo};
use gopanel_core::service::installers::ServiceId;
use gopanel_core::ssh::SshSession;

use crate::app::{App, Screen};
use crate::theme::{self, Icon};

#[derive(Clone, Copy)]
enum AddonAction {
    Enable,
    Disable,
    Restart,
    Ping,
    SelfUpdate,
    Info,
}

impl App {
    pub fn ui_addon_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, id: ServiceId) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };
        let load_key = (host.key.clone(), id);
        if self.addon_for.as_ref() != Some(&load_key) && !self.bus.loading.contains("addon.info") {
            self.spawn_addon_info(ctx, host.clone(), id);
        }

        if let Some(err) = &self.bus.addon_err {
            ui.colored_label(ui.visuals().error_fg_color, err);
            ui.add_space(6.0);
        }
        let Some(info) = self.bus.addon_info.clone() else {
            theme::card(ui, |ui| {
                if self.bus.loading.contains("addon.info") {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            egui::RichText::new(format!(
                                "Loading {} configuration…",
                                id.software()
                            ))
                            .size(crate::theme::fs(ui, 11.0))
                            .weak(),
                        );
                    });
                } else {
                    ui.label(
                        egui::RichText::new("Could not load service information.")
                            .size(crate::theme::fs(ui, 11.0))
                            .weak(),
                    );
                    if ui.button("Retry").clicked() {
                        self.addon_for = None;
                    }
                }
            });
            return;
        };

        self.addon_action_status(ui, ctx);

        let mut action: Option<AddonAction> = None;
        let installed = info.installed;
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::Vec2::splat(20.0), egui::Sense::hover());
                theme::paint_icon(
                    ui.painter(),
                    egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(18.0)),
                    icon_for(id),
                    theme::palette_for(ui).accent,
                );
                ui.add_space(24.0);
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(id.software())
                            .size(crate::theme::fs(ui, 18.0))
                            .strong()
                            .color(theme::palette_for(ui).text),
                    );
                    ui.label(
                        egui::RichText::new(id.label())
                            .size(crate::theme::fs(ui, 10.5))
                            .weak(),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let p = theme::palette_for(ui);
                    theme::status_pill(
                        ui,
                        if installed {
                            "Installed"
                        } else {
                            "Not installed"
                        },
                        if installed { p.success } else { p.warning },
                    );
                });
            });
            ui.add_space(8.0);
            if !info.version.is_empty() {
                ui.label(
                    egui::RichText::new(&info.version)
                        .monospace()
                        .size(crate::theme::fs(ui, 10.5))
                        .weak(),
                );
            }
            if !info.notes.is_empty() {
                for note in &info.notes {
                    ui.label(
                        egui::RichText::new(note)
                            .size(crate::theme::fs(ui, 10.5))
                            .weak(),
                    );
                }
            }
            if !installed {
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(
                        "This service is not installed. Install it from the Services page to enable its controls.",
                    )
                    .size(crate::theme::fs(ui, 11.0))
                    .weak(),
                );
                if theme::primary_button(ui, "Open Services").clicked() {
                    self.screen = Screen::Services;
                }
            }
        });

        if installed {
            ui.add_space(10.0);
            match id {
                ServiceId::PhpMyAdmin => {
                    self.phpmyadmin_cards(ui, ctx, &host, &info, &mut action);
                }
                ServiceId::Redis => {
                    self.redis_cards(ui, &info, &mut action);
                }
                ServiceId::Composer | ServiceId::NodeJs | ServiceId::WpCli => {
                    self.developer_cards(ui, id, &info, &mut action);
                }
                _ => {}
            }
        }

        if let Some(action) = action {
            self.handle_addon_action(ctx, host, id, action);
        }
    }

    fn addon_action_status(&self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tag = "addon.action";
        let loading = self.bus.loading.contains(tag);
        let error = self.bus.errors.get(tag).map(String::as_str);
        let text = self.bus.text.get(tag).map(String::as_str);
        if !loading && error.is_none() && text.is_none() {
            return;
        }
        let p = theme::palette_for(ui);
        let color = if error.is_some() {
            p.danger
        } else if loading {
            p.accent
        } else {
            p.success
        };
        egui::Frame::new()
            .fill(color.gamma_multiply(0.10))
            .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.4)))
            .corner_radius(9)
            .inner_margin(12)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if loading {
                        ui.spinner();
                        ctx.request_repaint();
                    } else {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::Vec2::splat(18.0), egui::Sense::hover());
                        theme::paint_icon(
                            ui.painter(),
                            egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(16.0)),
                            if error.is_some() {
                                Icon::Warning
                            } else {
                                Icon::Check
                            },
                            color,
                        );
                        ui.add_space(22.0);
                    }
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new(if loading {
                                "Applying service configuration…"
                            } else if error.is_some() {
                                "Service action failed"
                            } else {
                                "Service action completed"
                            })
                            .size(crate::theme::fs(ui, 12.0))
                            .strong()
                            .color(color),
                        );
                        if let Some(message) = error.or(text) {
                            ui.label(
                                egui::RichText::new(message)
                                    .monospace()
                                    .size(crate::theme::fs(ui, 10.0))
                                    .color(ui.visuals().weak_text_color()),
                            );
                        } else {
                            ui.label(
                                egui::RichText::new(
                                    "Refreshing service information after the change…",
                                )
                                .size(crate::theme::fs(ui, 10.5))
                                .weak(),
                            );
                        }
                    });
                });
            });
        ui.add_space(10.0);
    }

    fn phpmyadmin_credentials_card(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        host: &gopanel_core::Host,
    ) {
        let credentials = self
            .store
            .list_credentials(&host.key, "phpmyadmin")
            .unwrap_or_default();
        let loading = self.bus.loading.contains("pma.login");
        let error = self.bus.errors.get("pma.login").cloned();
        let message = self.bus.text.get("pma.login").cloned();
        let mut create = false;
        let mut reset: Option<String> = None;
        let mut forget: Option<(String, String)> = None;
        theme::card(ui, |ui| {
            theme::section_label(ui, "Login details");
            if credentials.is_empty() {
                ui.label(
                    egui::RichText::new(
                        "Create a dedicated MySQL/MariaDB administrator account for signing in to phpMyAdmin. The generated password is stored locally in RemotePanel.",
                    )
                    .size(crate::theme::fs(ui, 10.5))
                    .weak(),
                );
                ui.add_space(6.0);
                if ui
                    .add_enabled(!loading, egui::Button::new("Create phpMyAdmin login"))
                    .clicked()
                {
                    create = true;
                }
            } else {
                for credential in &credentials {
                    let key = credential_key(credential);
                    let revealed = self.revealed_credentials.contains(&key);
                    theme::subtle_card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    egui::RichText::new(&credential.label)
                                        .size(crate::theme::fs(ui, 11.5))
                                        .strong(),
                                );
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{}@{}",
                                        credential.username, credential.db_host
                                    ))
                                    .monospace()
                                    .size(crate::theme::fs(ui, 10.5))
                                    .weak(),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button("Forget").clicked() {
                                        forget = Some((
                                            credential.username.clone(),
                                            credential.db_host.clone(),
                                        ));
                                    }
                                    if ui
                                        .add_enabled(!loading, egui::Button::new("Reset password"))
                                        .clicked()
                                    {
                                        reset = Some(credential.username.clone());
                                    }
                                },
                            );
                        });
                        ui.add_space(4.0);
                        egui::Grid::new(format!("credential_grid_{}", credential.username))
                            .num_columns(2)
                            .spacing([16.0, 6.0])
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new("Username")
                                        .size(crate::theme::fs(ui, 10.5))
                                        .weak(),
                                );
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(&credential.username)
                                            .monospace()
                                            .size(crate::theme::fs(ui, 11.0)),
                                    );
                                    if ui.small_button("Copy").clicked() {
                                        ctx.copy_text(credential.username.clone());
                                    }
                                });
                                ui.end_row();
                                ui.label(
                                    egui::RichText::new("Password")
                                        .size(crate::theme::fs(ui, 10.5))
                                        .weak(),
                                );
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(if revealed {
                                            credential.password.clone()
                                        } else {
                                            "••••••••••••".into()
                                        })
                                        .monospace()
                                        .size(crate::theme::fs(ui, 11.0)),
                                    );
                                    if ui
                                        .small_button(if revealed { "Hide" } else { "Show" })
                                        .clicked()
                                    {
                                        if revealed {
                                            self.revealed_credentials.remove(&key);
                                        } else {
                                            self.revealed_credentials.insert(key.clone());
                                        }
                                    }
                                    if ui.small_button("Copy").clicked() {
                                        ctx.copy_text(credential.password.clone());
                                    }
                                });
                                ui.end_row();
                            });
                    });
                    ui.add_space(6.0);
                }
                ui.label(
                    egui::RichText::new(
                        "These credentials are stored in the local RemotePanel database. Use Show only when you are ready to copy the password.",
                    )
                    .size(crate::theme::fs(ui, 10.0))
                    .weak(),
                );
            }
            if loading {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        egui::RichText::new("Creating or resetting the phpMyAdmin login…")
                            .size(crate::theme::fs(ui, 10.5))
                            .weak(),
                    );
                });
                ctx.request_repaint();
            } else if let Some(error) = error {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(error)
                        .size(crate::theme::fs(ui, 10.0))
                        .color(ui.visuals().error_fg_color),
                );
            } else if let Some(message) = message {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(message)
                        .size(crate::theme::fs(ui, 10.0))
                        .color(theme::palette_for(ui).success),
                );
            }
        });

        if create {
            let username = "remotepanel_pma".to_string();
            let password = addons::generate_password();
            let credential = ServiceCredential::new(
                &host.key,
                "phpmyadmin",
                "phpMyAdmin login",
                &username,
                &password,
                "localhost",
            );
            self.revealed_credentials
                .insert(credential_key(&credential));
            self.spawn_phpmyadmin_login(ctx, host, credential);
        }
        if let Some(username) = reset {
            let target = host.clone();
            self.ask_confirm(
                "Reset phpMyAdmin login",
                format!(
                    "Generate a new password for {username}@localhost? The old password will stop working immediately."
                ),
                move |app, ctx| {
                    let password = addons::generate_password();
                    let credential = ServiceCredential::new(
                        &target.key,
                        "phpmyadmin",
                        "phpMyAdmin login",
                        &username,
                        &password,
                        "localhost",
                    );
                    app.revealed_credentials
                        .insert(credential_key(&credential));
                    app.spawn_phpmyadmin_login(ctx, &target, credential);
                },
            );
        }
        if let Some((username, db_host)) = forget {
            if let Err(err) =
                self.store
                    .delete_credential(&host.key, "phpmyadmin", &username, &db_host)
            {
                self.set_notice(format!("Could not forget login: {err}"), true);
            } else {
                self.revealed_credentials
                    .remove(&format!("phpmyadmin:{username}:{db_host}"));
            }
        }
    }

    fn spawn_phpmyadmin_login(
        &mut self,
        ctx: &egui::Context,
        host: &gopanel_core::Host,
        credential: ServiceCredential,
    ) {
        let target = host.clone();
        let user = credential.username.clone();
        let password = credential.password.clone();
        self.bus.text.remove("pma.login");
        self.bus.errors.remove("pma.login");
        self.spawn_text_with_credential(ctx, "pma.login", credential, async move {
            let mut session = SshSession::connect(&target).await?;
            let result = addons::create_phpmyadmin_login(&mut session, &user, &password).await;
            session.disconnect().await;
            result
        });
    }

    fn phpmyadmin_cards(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        host: &gopanel_core::Host,
        info: &AddonInfo,
        action: &mut Option<AddonAction>,
    ) {
        self.phpmyadmin_credentials_card(ui, ctx, host);

        let port = info
            .url_port
            .map(|port| format!(":{port}"))
            .unwrap_or_default();
        let url = format!("http://{}{}{}", host.hostname, port, info.url_path);
        theme::card(ui, |ui| {
            theme::section_label(ui, "Connection");
            ui.horizontal(|ui| {
                ui.label("phpMyAdmin URL");
                ui.label(
                    egui::RichText::new(&url)
                        .monospace()
                        .size(crate::theme::fs(ui, 11.0))
                        .color(theme::palette_for(ui).text),
                );
                if ui.button("Copy").clicked() {
                    ctx.copy_text(url.clone());
                }
                if theme::primary_button(ui, "Open phpMyAdmin").clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(url.clone()));
                }
            });
            ui.label(
                egui::RichText::new(
                    "Open this URL in a browser and sign in with a MySQL/MariaDB account. On nginx, phpMyAdmin is published on port 8081; allow that port in the firewall if needed.",
                )
                .size(crate::theme::fs(ui, 10.5))
                .weak(),
            );
        });

        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section_label(ui, "Web server integration");
            egui::Grid::new("phpmyadmin_integration")
                .num_columns(2)
                .spacing([24.0, 7.0])
                .show(ui, |ui| {
                    detail(
                        ui,
                        "Web server",
                        if info.web_server.is_empty() {
                            "Not active"
                        } else {
                            &info.web_server
                        },
                    );
                    detail(ui, "Service state", &info.service_state);
                    let published = if info.integration {
                        match info.url_port {
                            Some(port) => format!("port {port} (enabled)"),
                            None => "/phpmyadmin (enabled)".to_string(),
                        }
                    } else {
                        "Not enabled".to_string()
                    };
                    detail(ui, "Published at", &published);
                    detail(ui, "Configuration", &info.config_path);
                    if !info.auth_type.is_empty() {
                        detail(ui, "Auth mode", &info.auth_type);
                    }
                });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if info.integration {
                    if theme::danger_button(ui, "Disable web integration").clicked() {
                        *action = Some(AddonAction::Disable);
                    }
                } else if info.web_server.is_empty() {
                    ui.label(
                        egui::RichText::new("Activate Apache or nginx before publishing.")
                            .size(crate::theme::fs(ui, 10.5))
                            .weak(),
                    );
                } else if theme::primary_button(ui, "Enable web integration").clicked() {
                    *action = Some(AddonAction::Enable);
                }
                if ui.button("Open MySQL / MariaDB").clicked() {
                    self.screen = Screen::Mysql;
                }
                if ui.button("PHP settings").clicked() {
                    self.screen = Screen::Php;
                }
                if ui.button("SSL settings").clicked() {
                    self.screen = Screen::Ssl;
                }
            });
        });

        ui.add_space(10.0);
        self.common_addon_details(ui, info, action);
    }

    fn redis_cards(
        &mut self,
        ui: &mut egui::Ui,
        info: &AddonInfo,
        action: &mut Option<AddonAction>,
    ) {
        theme::card(ui, |ui| {
            theme::section_label(ui, "Connection");
            detail(ui, "Endpoint", &info.url_path);
            detail(ui, "Service state", &info.service_state);
            detail(ui, "Configuration", &info.config_path);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if theme::primary_button(ui, "Ping Redis").clicked() {
                    *action = Some(AddonAction::Ping);
                }
                if theme::danger_button(ui, "Restart Redis").clicked() {
                    *action = Some(AddonAction::Restart);
                }
            });
        });
        ui.add_space(10.0);
        self.common_addon_details(ui, info, action);
    }

    fn developer_cards(
        &mut self,
        ui: &mut egui::Ui,
        id: ServiceId,
        info: &AddonInfo,
        action: &mut Option<AddonAction>,
    ) {
        theme::card(ui, |ui| {
            theme::section_label(ui, "Runtime");
            detail(
                ui,
                "Binary",
                if info.binary.is_empty() {
                    "Not found"
                } else {
                    &info.binary
                },
            );
            detail(ui, "Configuration", &info.config_path);
            if !info.version.is_empty() {
                detail(ui, "Version", &info.version);
            }
            ui.add_space(8.0);
            match id {
                ServiceId::Composer => {
                    if theme::primary_button(ui, "Update Composer").clicked() {
                        *action = Some(AddonAction::SelfUpdate);
                    }
                }
                ServiceId::WpCli => {
                    if theme::primary_button(ui, "WP-CLI info").clicked() {
                        *action = Some(AddonAction::Info);
                    }
                    if ui.button("PHP settings").clicked() {
                        self.screen = Screen::Php;
                    }
                }
                ServiceId::NodeJs => {
                    ui.label(
                        egui::RichText::new(
                            "Node.js runtime settings are consumed by Node sites created in the Site Wizard. Use the Site Wizard to configure an application port.",
                        )
                        .size(crate::theme::fs(ui, 10.5))
                        .weak(),
                    );
                    if ui.button("Create Node site").clicked() {
                        self.screen = Screen::SiteWizard;
                    }
                }
                _ => {}
            }
        });
        ui.add_space(10.0);
        self.common_addon_details(ui, info, action);
    }

    fn common_addon_details(
        &mut self,
        ui: &mut egui::Ui,
        info: &AddonInfo,
        _action: &mut Option<AddonAction>,
    ) {
        theme::card(ui, |ui| {
            theme::section_label(ui, "Details");
            egui::Grid::new("addon_details")
                .num_columns(2)
                .spacing([24.0, 7.0])
                .show(ui, |ui| {
                    detail(ui, "Package", info.id.software());
                    detail(
                        ui,
                        "Binary / root",
                        if info.binary.is_empty() {
                            "—"
                        } else {
                            &info.binary
                        },
                    );
                    detail(
                        ui,
                        "Config path",
                        if info.config_path.is_empty() {
                            "—"
                        } else {
                            &info.config_path
                        },
                    );
                    detail(ui, "Service state", &info.service_state);
                });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button("Refresh").clicked() {
                    self.addon_for = None;
                }
                if ui.button("Services").clicked() {
                    self.screen = Screen::Services;
                }
            });
        });
    }

    fn handle_addon_action(
        &mut self,
        ctx: &egui::Context,
        host: gopanel_core::Host,
        id: ServiceId,
        action: AddonAction,
    ) {
        let (verb, confirm) = match action {
            AddonAction::Enable => ("enable", true),
            AddonAction::Disable => ("disable", true),
            AddonAction::Restart => ("restart", true),
            AddonAction::Ping => ("ping", false),
            AddonAction::SelfUpdate => ("self-update", true),
            AddonAction::Info => ("info", false),
        };
        let run = move |app: &mut App, ctx: &egui::Context| {
            app.bus.text.remove("addon.action");
            app.bus.errors.remove("addon.action");
            app.spawn_text(ctx, "addon.action", async move {
                let mut session = SshSession::connect(&host).await?;
                let result = addons::addon_action(&mut session, id, verb).await;
                session.disconnect().await;
                result
            });
        };
        if confirm {
            let message = match action {
                AddonAction::Enable => {
                    format!("Publish {} on the active web server?", id.software())
                }
                AddonAction::Disable => {
                    format!("Disable the web-server integration for {}?", id.software())
                }
                AddonAction::Restart => format!(
                    "Restart {}? Active clients may be interrupted.",
                    id.software()
                ),
                AddonAction::SelfUpdate => format!("Update {} on the server?", id.software()),
                _ => String::new(),
            };
            self.ask_confirm(format!("{} {}", verb, id.software()), message, run);
        } else {
            run(self, ctx);
        }
    }
}

fn detail(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.label(
        egui::RichText::new(label)
            .size(crate::theme::fs(ui, 10.5))
            .weak(),
    );
    ui.label(
        egui::RichText::new(value)
            .size(crate::theme::fs(ui, 11.0))
            .strong(),
    );
    ui.end_row();
}

fn icon_for(id: ServiceId) -> Icon {
    match id {
        ServiceId::PhpMyAdmin => Icon::Cylinder,
        ServiceId::Redis => Icon::Bolt,
        ServiceId::NodeJs | ServiceId::Composer | ServiceId::WpCli => Icon::Code,
        _ => Icon::Services,
    }
}

fn credential_key(credential: &ServiceCredential) -> String {
    format!(
        "{}:{}:{}",
        credential.service, credential.username, credential.db_host
    )
}
