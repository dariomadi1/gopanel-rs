use eframe::egui;
use gopanel_core::service;
use gopanel_core::service::webserver::WebServerKind;
use gopanel_core::ssh::SshSession;

use crate::app::App;
use crate::theme;

impl App {
    pub fn ui_fail2ban(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };

        ui.horizontal(|ui| {
            if ui.button("List jails").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "f2b.jails", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::fail2ban::list_jails(&mut session).await;
                    session.disconnect().await;
                    Ok(result?.join("\n"))
                });
            }
            if ui.button("Jail status").clicked() {
                let target = host.clone();
                let jail = self.input.f2b.jail.trim().to_string();
                self.spawn_text(ctx, "f2b.status", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::fail2ban::jail_status(&mut session, &jail).await;
                    session.disconnect().await;
                    result
                });
            }
        });

        ui.add_space(8.0);
        theme::card(ui, |ui| {
            theme::section_label(ui, "Ban / Unban IP");
            egui::Grid::new("f2b_grid")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Jail");
                    ui.add(egui::TextEdit::singleline(&mut self.input.f2b.jail).hint_text("sshd"));
                    ui.end_row();
                    ui.label("IP");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.f2b.ip)
                            .hint_text("203.0.113.10"),
                    );
                    ui.end_row();
                });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if theme::danger_button(ui, "Ban").clicked() {
                    let target = host.clone();
                    let jail = self.input.f2b.jail.trim().to_string();
                    let ip = self.input.f2b.ip.trim().to_string();
                    self.spawn_text(ctx, "f2b.action", async move {
                        let mut session = SshSession::connect(&target).await?;
                        let result = service::fail2ban::ban(&mut session, &jail, &ip).await;
                        session.disconnect().await;
                        result?;
                        Ok(format!("Banned {ip} in {jail}"))
                    });
                }
                if ui.button("Unban").clicked() {
                    let target = host.clone();
                    let jail = self.input.f2b.jail.trim().to_string();
                    let ip = self.input.f2b.ip.trim().to_string();
                    self.spawn_text(ctx, "f2b.action", async move {
                        let mut session = SshSession::connect(&target).await?;
                        let result = service::fail2ban::unban(&mut session, &jail, &ip).await;
                        session.disconnect().await;
                        result?;
                        Ok(format!("Unbanned {ip} in {jail}"))
                    });
                }
            });
        });

        self.tag_output(ui, "f2b.jails");
        self.tag_output(ui, "f2b.status");
        self.tag_output(ui, "f2b.action");
    }

    pub fn ui_ssl(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };
        let active_webserver = self.bus.webservers.active().cloned();
        let has_webserver = active_webserver.is_some();
        self.input.ssl.webserver = active_webserver
            .as_ref()
            .map(|server| match server.kind {
                WebServerKind::Apache => "apache".to_string(),
                WebServerKind::Nginx => "nginx".to_string(),
            })
            .unwrap_or_default();

        if !has_webserver {
            ui.add_space(4.0);
            theme::subtle_card(ui, |ui| {
                ui.horizontal(|ui| {
                    if self.bus.loading.contains("webservers") {
                        ui.spinner();
                    }
                    ui.label(
                        egui::RichText::new(if self.bus.loading.contains("webservers") {
                            "Detecting the active web server…"
                        } else {
                            "No active Apache or nginx server detected. Install or activate one before issuing or renewing certificates."
                        })
                        .size(crate::theme::fs(ui, 11.0))
                        .color(if self.bus.loading.contains("webservers") {
                            ui.visuals().weak_text_color()
                        } else {
                            ui.visuals().warn_fg_color
                        }),
                    );
                });
            });
            ui.add_space(6.0);
        }

        ui.horizontal_wrapped(|ui| {
            if ui.button("List certificates").clicked() {
                let target = host.clone();
                self.spawn_certs(ctx, async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::ssl::list_certificates(&mut session).await;
                    session.disconnect().await;
                    result
                });
            }
            if ui
                .add_enabled(has_webserver, egui::Button::new("Renew all"))
                .clicked()
            {
                let target = host.clone();
                let webserver = self.input.ssl.webserver.clone();
                self.spawn_text(ctx, "ssl.renew", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::ssl::renew(&mut session, &webserver).await;
                    session.disconnect().await;
                    result?;
                    Ok("Renewal finished".to_string())
                });
            }
        });

        if self.bus.loading.contains("ssl.list") {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    egui::RichText::new("Loading certificates…")
                        .size(crate::theme::fs(ui, 11.0))
                        .weak(),
                );
            });
        }
        if let Some(err) = &self.bus.certs_err {
            ui.colored_label(ui.visuals().error_fg_color, err);
        }
        let certs = self.bus.certs.clone();
        if !certs.is_empty() {
            let p = theme::palette_for(ui);
            ui.add_space(8.0);
            theme::card(ui, |ui| {
                theme::section_label(ui, "Certificates");
                egui::Grid::new("certs_grid")
                    .striped(true)
                    .num_columns(5)
                    .spacing([18.0, 8.0])
                    .show(ui, |ui| {
                        for header in ["NAME", "DOMAINS", "EXPIRY", "DAYS LEFT", "ACTIONS"] {
                            ui.label(
                                egui::RichText::new(header)
                                    .size(crate::theme::fs(ui, 10.0))
                                    .strong()
                                    .color(p.muted),
                            );
                        }
                        ui.end_row();
                        for cert in &certs {
                            ui.label(egui::RichText::new(&cert.name).strong());
                            ui.label(cert.domains.join(", "));
                            ui.label(egui::RichText::new(&cert.expiry).size(crate::theme::fs(ui, 11.0)).weak());
                            match cert.days_left {
                                Some(days) => {
                                    let color = if days <= 7 {
                                        p.danger
                                    } else if days <= 30 {
                                        p.warning
                                    } else {
                                        p.success
                                    };
                                    theme::status_pill(ui, &format!("{days}d"), color);
                                }
                                None => {
                                    ui.label(egui::RichText::new("—").weak());
                                }
                            }
                            if theme::danger_button(ui, "Revoke").clicked() {
                                let target = host.clone();
                                let name = cert.name.clone();
                                self.ask_confirm(
                                    "Revoke certificate",
                                    format!(
                                        "Revoke and delete the certificate lineage '{name}'? This cannot be undone."
                                    ),
                                    move |app, ctx| {
                                        app.spawn_text(ctx, "ssl.revoke", async move {
                                            let mut session = SshSession::connect(&target).await?;
                                            let result =
                                                service::ssl::revoke(&mut session, &name).await;
                                            session.disconnect().await;
                                            result?;
                                            Ok(format!("Revoked {name}"))
                                        });
                                    },
                                );
                            }
                            ui.end_row();
                        }
                    });
            });
        }

        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section_label(ui, "Issue certificate");
            egui::Grid::new("ssl_grid")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Domains");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.ssl.domains)
                            .hint_text("example.com,www.example.com")
                            .desired_width(420.0),
                    );
                    ui.end_row();
                    ui.label("Email");
                    ui.add(egui::TextEdit::singleline(&mut self.input.ssl.email));
                    ui.end_row();
                    ui.label("Webserver");
                    if let Some(server) = &active_webserver {
                        ui.horizontal(|ui| {
                            theme::status_pill(
                                ui,
                                server.kind.label(),
                                ui.visuals().widgets.active.bg_stroke.color,
                            );
                            ui.label(
                                egui::RichText::new(&server.version)
                                    .size(crate::theme::fs(ui, 10.0))
                                    .weak(),
                            );
                        });
                    } else {
                        ui.label(
                            egui::RichText::new("No active web server")
                                .size(crate::theme::fs(ui, 10.5))
                                .color(ui.visuals().warn_fg_color),
                        );
                    }
                    ui.end_row();
                });
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(
                    "The webserver is detected automatically from the active Apache/nginx service. Removing one and installing the other updates this field and the Issue/Renew actions.",
                )
                .size(crate::theme::fs(ui, 10.0))
                .weak(),
            );
            ui.add_space(6.0);
            if theme::primary_button_enabled(ui, has_webserver, "Issue certificate").clicked() {
                let target = host.clone();
                let domains: Vec<String> = self
                    .input
                    .ssl
                    .domains
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
                let email = self.input.ssl.email.clone();
                let webserver = self.input.ssl.webserver.clone();
                self.spawn_text(ctx, "ssl.issue", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result =
                        service::ssl::issue(&mut session, &domains, &email, &webserver).await;
                    session.disconnect().await;
                    result?;
                    Ok(format!("Issued certificate for {}", domains.join(", ")))
                });
            }
        });

        self.tag_output(ui, "ssl.issue");
        self.tag_output(ui, "ssl.renew");
        self.tag_output(ui, "ssl.revoke");
    }
}
