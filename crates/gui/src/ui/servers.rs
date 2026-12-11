use eframe::egui;
use gopanel_core::ssh::SshSession;

use crate::app::App;
use crate::inputs::AuthMode;
use crate::theme::{self, Icon};

impl App {
    pub fn ui_servers(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = theme::palette_for(ui);
        let online = self.hosts.iter().filter(|h| h.status == "online").count();
        let total = self.hosts.len();
        theme::toolbar(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if theme::primary_button(ui, "+  Add server").clicked() {
                    self.input.server.start_add();
                }
                if ui.button("Reload").clicked() {
                    self.reload_hosts();
                }
                if total > 1 {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.server_filter)
                            .hint_text("Filter servers…")
                            .desired_width(200.0),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    theme::status_pill(
                        ui,
                        &format!("{total} total · {online} online"),
                        if online > 0 { p.success } else { p.muted },
                    );
                });
            });
        });
        ui.add_space(10.0);

        let hosts = self.hosts.clone();
        if hosts.is_empty() {
            let add = theme::empty_state(
                ui,
                Icon::Server,
                "No servers yet",
                "Add your first SSH server to start managing services, files, and security.",
                Some("Add SSH Server"),
            );
            if add {
                self.input.server.start_add();
            }
            return;
        }

        let query = self.input.server_filter.trim().to_ascii_lowercase();
        let hosts: Vec<_> = hosts
            .into_iter()
            .filter(|h| {
                query.is_empty()
                    || h.name.to_ascii_lowercase().contains(&query)
                    || h.hostname.to_ascii_lowercase().contains(&query)
                    || h.username.to_ascii_lowercase().contains(&query)
                    || os_label(h).to_ascii_lowercase().contains(&query)
            })
            .collect();

        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            if hosts.is_empty() {
                ui.label(
                    egui::RichText::new("No servers match your filter.")
                        .size(crate::theme::fs(ui, 12.0))
                        .weak(),
                );
                return;
            }
            egui::Grid::new("servers_grid")
                .striped(true)
                .num_columns(6)
                .spacing([18.0, 10.0])
                .show(ui, |ui| {
                    for header in ["SERVER", "ENDPOINT", "AUTH", "OPERATING SYSTEM", "STATUS", "ACTIONS"] {
                        ui.label(
                            egui::RichText::new(header)
                                .size(crate::theme::fs(ui, 10.0))
                                .strong()
                                .color(ui.visuals().weak_text_color()),
                        );
                    }
                    ui.end_row();

                    for host in hosts {
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(&host.name).strong());
                            ui.label(
                                egui::RichText::new(format!("{}:{}", host.hostname, host.port))
                                    .size(crate::theme::fs(ui, 10.5))
                                    .weak(),
                            );
                        });
                        ui.vertical(|ui| {
                            ui.label(
                                egui::RichText::new(format!("{}@{}", host.username, host.hostname))
                                    .monospace()
                                    .size(crate::theme::fs(ui, 11.5)),
                            );
                            ui.label(
                                egui::RichText::new(if host.authentication == "key" {
                                    "public key"
                                } else if host.authentication == "agent" {
                                    "ssh agent"
                                } else {
                                    "password"
                                })
                                .size(crate::theme::fs(ui, 10.0))
                                .weak(),
                            );
                        });
                        ui.label(egui::RichText::new(auth_label(&host)).size(crate::theme::fs(ui, 12.0)));
                        ui.label(egui::RichText::new(os_label(&host)).size(crate::theme::fs(ui, 12.0)));
                        let (color, label) = match host.status.as_str() {
                            "online" => (theme::palette_for(ui).success, "Online"),
                            "offline" => (theme::palette_for(ui).danger, "Offline"),
                            _ => (theme::palette_for(ui).warning, "Unknown"),
                        };
                        theme::status_pill(ui, label, color);
                        let is_current = self.selected.as_deref() == Some(host.key.as_str());
                        ui.horizontal(|ui| {
                            if is_current {
                                theme::status_pill(
                                    ui,
                                    "Active",
                                    theme::palette_for(ui).accent,
                                );
                            } else if ui
                                .add_enabled(
                                    !self.bus.loading.contains("server.connect"),
                                    egui::Button::new("Connect"),
                                )
                                .clicked()
                            {
                                self.spawn_connect(ctx, host.clone());
                            }
                            if theme::icon_button(ui, Icon::Gear, "Edit server").clicked() {
                                self.input.server.start_edit(&host);
                            }
                            if theme::icon_button(ui, Icon::Play, "Test connection").clicked() {
                                self.spawn_connection_test(ctx, host.clone());
                            }
                            if theme::icon_button(ui, Icon::Refresh, "Detect operating system").clicked() {
                                let target = host.clone();
                                let key = target.key.clone();
                                self.spawn_os(ctx, key, async move {
                                    let mut session = SshSession::connect(&target).await?;
                                    let os = gopanel_core::service::system::detect_os(&mut session)
                                        .await;
                                    session.disconnect().await;
                                    os
                                });
                            }
                            if theme::icon_button(ui, Icon::Warning, "Delete server").clicked() {
                                let target = host.clone();
                                self.ask_confirm(
                                    "Delete server",
                                    format!(
                                        "Delete '{}' ({}) and its stored logs/config backups? This cannot be undone.",
                                        target.name, target.hostname
                                    ),
                                    move |app, _ctx| match app.store.delete_host(&target.key) {
                                        Ok(_) => {
                                            app.reload_hosts();
                                            app.set_notice(
                                                format!("Deleted {}", target.name),
                                                false,
                                            );
                                        }
                                        Err(err) => app.set_notice(err.to_string(), true),
                                    },
                                );
                            }
                        });
                        ui.end_row();
                    }
                });
        });
    }

    pub fn show_server_modal(&mut self, ctx: &egui::Context) {
        if !self.input.server.open {
            return;
        }
        let editing = self.input.server.editing.is_some();
        let style = ctx.style_of(ctx.theme());
        let frame = egui::Frame::new()
            .fill(style.visuals.window_fill)
            .stroke(style.visuals.window_stroke)
            .corner_radius(12)
            .inner_margin(22);
        egui::Modal::new(egui::Id::new("server_modal"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(600.0);
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(38.0), egui::Sense::hover());
                    ui.painter()
                        .rect_filled(rect, 10, style.visuals.selection.bg_fill);
                    theme::paint_icon(
                        ui.painter(),
                        egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(22.0)),
                        Icon::Server,
                        egui::Color32::WHITE,
                    );
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new(if editing {
                                "Edit SSH server"
                            } else {
                                "Add SSH Server"
                            })
                            .size(crate::theme::fs(ui, 22.0))
                            .strong(),
                        );
                        ui.label(
                            egui::RichText::new(
                                "Connect over SSH. Credentials stay in the local encrypted-volume store.",
                            )
                            .size(crate::theme::fs(ui, 11.5))
                            .weak(),
                        );
                    });
                });
                ui.add_space(14.0);
                if let Some(err) = self.input.server.error.clone() {
                    let p = theme::palette_for(ui);
                    egui::Frame::new()
                        .fill(p.danger.gamma_multiply(0.10))
                        .stroke(egui::Stroke::new(1.0, p.danger.gamma_multiply(0.45)))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(10))
                        .show(ui, |ui| {
                            ui.label(egui::RichText::new(err).size(crate::theme::fs(ui, 11.5)).color(p.danger));
                        });
                    ui.add_space(10.0);
                }
                if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                    self.input.server.open = false;
                }
                egui::ScrollArea::vertical()
                    .max_height(640.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| self.server_form(ui));
            });
    }

    fn server_form(&mut self, ui: &mut egui::Ui) {
        let editing = self.input.server.editing.is_some();
        egui::Grid::new("server_form_grid")
            .num_columns(2)
            .spacing([14.0, 9.0])
            .show(ui, |ui| {
                ui.label("Name");
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.server.name)
                        .hint_text("Web server 01")
                        .desired_width(360.0),
                );
                ui.end_row();

                ui.label("Hostname");
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.server.hostname)
                            .hint_text("192.0.2.10 or server.example.com")
                            .desired_width(300.0),
                    );
                    if ui.button("From ~/.ssh/config").clicked() {
                        let alias = self.input.server.hostname.trim().to_string();
                        match gopanel_core::ssh_config::lookup(&alias) {
                            Some(entry) => {
                                if let Some(value) = entry.hostname {
                                    self.input.server.hostname = value;
                                }
                                if let Some(value) = entry.user {
                                    self.input.server.username = value;
                                }
                                if let Some(value) = entry.port {
                                    self.input.server.port = value.to_string();
                                }
                                if let Some(path) = entry.identity_file {
                                    match std::fs::read_to_string(&path) {
                                        Ok(text) => {
                                            self.input.server.auth = AuthMode::Key;
                                            self.input.server.key_pem = text;
                                            self.input.server.key_path = path.display().to_string();
                                            self.set_notice(
                                                format!("Loaded SSH config for {alias}"),
                                                false,
                                            );
                                        }
                                        Err(err) => self.set_notice(
                                            format!(
                                                "Loaded {alias}, but could not read {}: {err}",
                                                path.display()
                                            ),
                                            true,
                                        ),
                                    }
                                } else {
                                    self.set_notice(
                                        format!("Loaded SSH config for {alias}"),
                                        false,
                                    );
                                }
                            }
                            None => self.set_notice(
                                format!(
                                    "No matching Host entry for '{alias}' in {}",
                                    gopanel_core::ssh_config::config_path().display()
                                ),
                                true,
                            ),
                        }
                    }
                });
                ui.end_row();

                ui.label("Port");
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.server.port).desired_width(100.0),
                );
                ui.end_row();

                ui.label("Username");
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.server.username)
                        .hint_text("root")
                        .desired_width(240.0),
                );
                ui.end_row();

                ui.label("Authentication");
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.input.server.auth,
                        AuthMode::Password,
                        "Password",
                    );
                    ui.selectable_value(&mut self.input.server.auth, AuthMode::Key, "Private key");
                    ui.selectable_value(&mut self.input.server.auth, AuthMode::Agent, "SSH agent");
                });
                ui.end_row();
            });

        ui.add_space(6.0);
        if self.input.server.auth == AuthMode::Agent {
            theme::subtle_card(ui, |ui| {
                ui.label(
                    egui::RichText::new(
                        "Uses the local SSH agent via SSH_AUTH_SOCK. The sudo password is still separate.",
                    )
                    .size(crate::theme::fs(ui, 11.5))
                    .weak(),
                );
            });
        } else if self.input.server.auth == AuthMode::Key {
            ui.label(
                egui::RichText::new("Private key (OpenSSH or PEM)")
                    .size(crate::theme::fs(ui, 11.5))
                    .weak(),
            );
            ui.add(
                egui::TextEdit::multiline(&mut self.input.server.key_pem)
                    .desired_rows(5)
                    .code_editor()
                    .desired_width(f32::INFINITY),
            );
            ui.horizontal(|ui| {
                ui.label("Key path");
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.server.key_path)
                        .desired_width(320.0),
                );
                if ui.button("Load").clicked() {
                    match std::fs::read_to_string(self.input.server.key_path.trim()) {
                        Ok(text) => {
                            self.input.server.key_pem = text;
                            self.set_notice("Key loaded", false);
                        }
                        Err(err) => self.set_notice(err.to_string(), true),
                    }
                }
            });
            ui.label(
                egui::RichText::new("Key passphrase (optional)")
                    .size(crate::theme::fs(ui, 11.5))
                    .weak(),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.input.server.key_password)
                    .password(true)
                    .desired_width(320.0),
            );
        } else {
            ui.label(
                egui::RichText::new("Password")
                    .size(crate::theme::fs(ui, 11.5))
                    .weak(),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.input.server.password)
                    .password(true)
                    .desired_width(320.0),
            );
        }

        ui.add_space(6.0);
        ui.label(
            egui::RichText::new("Sudo password (optional)")
                .size(crate::theme::fs(ui, 11.5))
                .weak(),
        );
        ui.add(
            egui::TextEdit::singleline(&mut self.input.server.sudo_password)
                .password(true)
                .hint_text("Falls back to the SSH password")
                .desired_width(320.0),
        );

        if !editing {
            ui.add_space(10.0);
            let p = theme::palette_for(ui);
            theme::subtle_card(ui, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(20.0), egui::Sense::hover());
                    theme::paint_icon(
                        ui.painter(),
                        egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(16.0)),
                        Icon::Warning,
                        p.warning,
                    );
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("Before installing services").strong().size(crate::theme::fs(ui, 12.0)));
                        ui.label(
                            egui::RichText::new(
                                "Use a fresh Linux installation. Installing Apache/MySQL/PHP on a server that already has them can overwrite configuration.",
                            )
                            .size(crate::theme::fs(ui, 11.0))
                            .weak(),
                        );
                    });
                });
            });
        }

        ui.add_space(14.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if theme::primary_button(
                ui,
                if editing {
                    "Save changes"
                } else {
                    "Add & Connect"
                },
            )
            .clicked()
            {
                let existing = self
                    .input
                    .server
                    .editing
                    .as_ref()
                    .and_then(|key| self.hosts.iter().find(|h| &h.key == key).cloned());
                match self.input.server.to_host(existing) {
                    Ok(host) => match self.store.upsert_host(&host) {
                        Ok(()) => {
                            let target = host.clone();
                            self.reload_hosts();
                            self.input.server.error = None;
                            self.input.server.open = false;
                            self.set_notice(format!("Saved {}", host.name), false);
                            if !editing {
                                self.selected = Some(host.key.clone());
                                let ctx = ui.ctx().clone();
                                self.spawn_connect(&ctx, target);
                            }
                        }
                        Err(err) => {
                            let msg = err.to_string();
                            self.input.server.error = Some(msg.clone());
                            self.set_notice(msg, true);
                        }
                    },
                    Err(err) => {
                        self.input.server.error = Some(err.clone());
                        self.set_notice(err, true);
                    }
                }
            }
            if ui.button("Test connection").clicked() {
                let existing = self
                    .input
                    .server
                    .editing
                    .as_ref()
                    .and_then(|key| self.hosts.iter().find(|h| &h.key == key).cloned());
                match self.input.server.to_host(existing) {
                    Ok(host) => {
                        self.input.server.error = None;
                        let ctx = ui.ctx().clone();
                        self.spawn_connection_test(&ctx, host);
                    }
                    Err(err) => {
                        self.input.server.error = Some(err.clone());
                        self.set_notice(err, true);
                    }
                }
            }
            if ui.button("Cancel").clicked() {
                self.input.server.open = false;
            }
        });
    }
}

fn auth_label(host: &gopanel_core::Host) -> &'static str {
    match host.authentication.as_str() {
        "key" => "Public key",
        "agent" => "SSH agent",
        _ => "Password",
    }
}

fn os_label(host: &gopanel_core::Host) -> String {
    if host.operating_system.is_empty() {
        "Not detected".to_string()
    } else if host.operating_system_version.is_empty()
        || host
            .operating_system
            .contains(&host.operating_system_version)
    {
        host.operating_system.clone()
    } else {
        format!(
            "{} {}",
            host.operating_system, host.operating_system_version
        )
    }
}
