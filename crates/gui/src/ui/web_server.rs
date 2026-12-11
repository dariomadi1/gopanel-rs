use eframe::egui;
use gopanel_core::service;
use gopanel_core::service::installers::{self, ServiceId};
use gopanel_core::service::webserver::{WebServer, WebServerKind, WebServers};
use gopanel_core::ssh::SshSession;

use crate::app::{App, ConfigTab, Screen};
use crate::theme::{self, Icon};

impl App {
    pub fn ui_web_server(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };
        let web = self.bus.webservers.clone();

        if web.installed_count() == 0 {
            if self.bus.loading.contains("webservers") {
                loading(ui, "Detecting the web server");
                return;
            }
            if let Some(err) = self.bus.webservers_err.clone() {
                error_card(ui, &err, &host, self, ctx);
                return;
            }
            setup(ui, &host, self);
            return;
        }

        if web.both_running() {
            conflict(ui, &web, &host, self);
        }

        let active = self
            .web_server_choice
            .and_then(|kind| match kind {
                WebServerKind::Apache => web.apache.clone(),
                WebServerKind::Nginx => web.nginx.clone(),
            })
            .or_else(|| web.active().cloned());

        if let Some(server) = active {
            banner(ui, &server, &host, self, ctx);
            ui.add_space(10.0);
            theme::section_label(ui, "Virtual hosts");
            ui.add_space(4.0);
            match server.kind {
                WebServerKind::Apache => self.ui_apache(ui, ctx),
                WebServerKind::Nginx => self.ui_nginx(ui, ctx),
            }
        } else {
            setup(ui, &host, self);
        }
        self.tag_output(ui, "webserver.install");
        self.tag_output(ui, "webserver.switch");
        self.tag_output(ui, "webserver.lifecycle");
    }
}

fn banner(
    ui: &mut egui::Ui,
    server: &WebServer,
    host: &gopanel_core::Host,
    app: &mut App,
    ctx: &egui::Context,
) {
    let p = theme::palette_for(ui);
    theme::card(ui, |ui| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(38.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 10, p.accent_dim);
            theme::paint_icon(
                ui.painter(),
                egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(22.0)),
                if server.kind == WebServerKind::Apache {
                    Icon::Globe
                } else {
                    Icon::Bolt
                },
                p.accent,
            );
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new(format!("{}  ·  {}", server.kind.label(), server.version))
                        .size(crate::theme::fs(ui, 13.0))
                        .strong(),
                );
                ui.label(
                    egui::RichText::new("Only one web server can bind ports 80 and 443.")
                        .size(crate::theme::fs(ui, 10.5))
                        .weak(),
                );
            });
            if server.running {
                theme::status_pill(ui, "Running", p.success);
            } else {
                theme::status_pill(ui, "Stopped", p.warning);
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::icon_button(ui, Icon::Refresh, "Detect again").clicked() {
                    app.webserver_for = None;
                }
                if theme::primary_button(ui, "Settings").clicked() {
                    app.config_tab = match server.kind {
                        WebServerKind::Apache => ConfigTab::Apache,
                        WebServerKind::Nginx => ConfigTab::Nginx,
                    };
                    app.config_loaded = None;
                    app.screen = Screen::Configuration;
                }
                if ui.button("Restart").clicked() {
                    restart(app, ctx, host, server.kind);
                }
                if server.running {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Stop").color(p.danger).strong(),
                            )
                            .fill(p.danger.gamma_multiply(0.10))
                            .stroke(egui::Stroke::new(1.0, p.danger.gamma_multiply(0.4))),
                        )
                        .clicked()
                    {
                        let kind = server.kind;
                        let target = host.clone();
                        app.ask_confirm(
                            "Stop web server",
                            format!(
                                "Stop {}? Websites served by it will be unavailable until you start it again.",
                                kind.label()
                            ),
                            move |app, ctx| {
                                lifecycle(app, ctx, target, kind, false);
                            },
                        );
                    }
                } else if ui.button("Start").clicked() {
                    lifecycle(app, ctx, host.clone(), server.kind, true);
                }

                let other = match server.kind {
                    WebServerKind::Apache => WebServerKind::Nginx,
                    WebServerKind::Nginx => WebServerKind::Apache,
                };
                if ui
                    .button(format!("Switch to {}", other.label()))
                    .clicked()
                {
                    let active = server.kind;
                    let target = host.clone();
                    app.ask_confirm(
                        "Replace web server",
                        format!(
                            "Remove {} packages so {} can be installed? Configuration files are kept, but sites served by {} will go offline.",
                            active.label(),
                            other.label(),
                            active.label()
                        ),
                        move |app, ctx| {
                            app.spawn_text(ctx, "webserver.switch", async move {
                                let mut session = SshSession::connect(&target).await?;
                                let result = installers::remove_web_server(&mut session, active).await;
                                session.disconnect().await;
                                result
                            });
                        },
                    );
                }
            });
        });
    });
}

fn setup(ui: &mut egui::Ui, host: &gopanel_core::Host, app: &mut App) {
    theme::card(ui, |ui| {
        ui.label(
            egui::RichText::new("Choose a web server")
                .size(crate::theme::fs(ui, 18.0))
                .strong(),
        );
        ui.label(
            egui::RichText::new(
                "Apache and nginx cannot both serve ports 80 and 443. Install one; you can switch later from this page.",
            )
            .size(crate::theme::fs(ui, 11.5))
            .weak(),
        );
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            option_card(
                ui,
                "Apache",
                "Battle-tested .htaccess support and broad application compatibility.",
                ServiceId::Apache,
                Icon::Globe,
                host,
                app,
            );
            option_card(
                ui,
                "nginx",
                "High-performance event-driven server and reverse proxy.",
                ServiceId::Nginx,
                Icon::Bolt,
                host,
                app,
            );
        });
    });
    app.tag_output(ui, "webserver.install");
}

fn option_card(
    ui: &mut egui::Ui,
    name: &str,
    description: &str,
    service: ServiceId,
    icon: Icon,
    host: &gopanel_core::Host,
    app: &mut App,
) {
    let p = theme::palette_for(ui);
    theme::subtle_card(ui, |ui| {
        ui.set_width(360.0);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(34.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 9, p.accent_dim);
            theme::paint_icon(
                ui.painter(),
                egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(20.0)),
                icon,
                p.accent,
            );
            ui.label(
                egui::RichText::new(name)
                    .size(crate::theme::fs(ui, 16.0))
                    .strong(),
            );
        });
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(description)
                .size(crate::theme::fs(ui, 11.5))
                .weak(),
        );
        ui.add_space(10.0);
        if theme::primary_button(ui, format!("Install {name}")).clicked() {
            let target = host.clone();
            app.ask_confirm(
                format!("Install {name}"),
                format!(
                    "Install {name} from the distribution repositories? Existing sites will be served by {name}."
                ),
                move |app, ctx| {
                    app.spawn_text(ctx, "webserver.install", async move {
                        let mut session = SshSession::connect(&target).await?;
                        let outcomes =
                            installers::install_services(&mut session, &[service]).await;
                        session.disconnect().await;
                        let summary = outcomes
                            .iter()
                            .map(|outcome| format!("{}: {}", outcome.id.label(), outcome.message))
                            .collect::<Vec<_>>()
                            .join("\n");
                        if outcomes.iter().any(|outcome| !outcome.ok) {
                            Err(gopanel_core::Error::Other(summary))
                        } else {
                            Ok(summary)
                        }
                    });
                },
            );
        }
    });
}

fn conflict(ui: &mut egui::Ui, web: &WebServers, host: &gopanel_core::Host, app: &mut App) {
    let p = theme::palette_for(ui);
    theme::card(ui, |ui| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(22.0), egui::Sense::hover());
            theme::paint_icon(
                ui.painter(),
                egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(18.0)),
                Icon::Warning,
                p.warning,
            );
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new("Both Apache and nginx are running")
                        .size(crate::theme::fs(ui, 13.0))
                        .strong(),
                );
                ui.label(
                    egui::RichText::new(
                        "Both web servers are active and may be competing for ports 80 and 443. Choose which one to manage, or stop/remove one below.",
                    )
                    .size(crate::theme::fs(ui, 10.5))
                    .weak(),
                );
            });
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if web.apache.is_some() && ui.button("Open Apache").clicked() {
                app.web_server_choice = Some(WebServerKind::Apache);
            }
            if web.nginx.is_some() && ui.button("Open nginx").clicked() {
                app.web_server_choice = Some(WebServerKind::Nginx);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if web.nginx.is_some()
                    && ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Remove nginx").color(p.danger).strong(),
                            )
                            .fill(p.danger.gamma_multiply(0.10)),
                        )
                        .clicked()
                {
                    remove(app, host, WebServerKind::Nginx);
                }
                if web.apache.is_some()
                    && ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Remove Apache")
                                    .color(p.danger)
                                    .strong(),
                            )
                            .fill(p.danger.gamma_multiply(0.10)),
                        )
                        .clicked()
                {
                    remove(app, host, WebServerKind::Apache);
                }
            });
        });
    });
    ui.add_space(10.0);
}

fn remove(app: &mut App, host: &gopanel_core::Host, kind: WebServerKind) {
    let target = host.clone();
    app.ask_confirm(
        format!("Remove {}", kind.label()),
        format!(
            "Remove {} packages? Configuration files and sites are kept, but the server will stop serving them.",
            kind.label()
        ),
        move |app, ctx| {
            app.spawn_text(ctx, "webserver.switch", async move {
                let mut session = SshSession::connect(&target).await?;
                let result = installers::remove_web_server(&mut session, kind).await;
                session.disconnect().await;
                result
            });
        },
    );
}

fn restart(app: &mut App, ctx: &egui::Context, host: &gopanel_core::Host, kind: WebServerKind) {
    let target = host.clone();
    app.spawn_text(ctx, "webserver.lifecycle", async move {
        let mut session = SshSession::connect(&target).await?;
        let units: &[&str] = match kind {
            WebServerKind::Apache => &["apache2", "httpd"],
            WebServerKind::Nginx => &["nginx"],
        };
        let result = service::restart_first(&mut session, units).await;
        session.disconnect().await;
        result.map(|unit| format!("Restarted {unit}"))
    });
}

fn lifecycle(
    app: &mut App,
    ctx: &egui::Context,
    host: gopanel_core::Host,
    kind: WebServerKind,
    start: bool,
) {
    app.spawn_text(ctx, "webserver.lifecycle", async move {
        let mut session = SshSession::connect(&host).await?;
        let units: &[&str] = match kind {
            WebServerKind::Apache => &["apache2", "httpd"],
            WebServerKind::Nginx => &["nginx"],
        };
        let result = if start {
            service::start_first(&mut session, units).await
        } else {
            service::stop_first(&mut session, units).await
        };
        session.disconnect().await;
        result.map(|unit| format!("{} {unit}", if start { "Started" } else { "Stopped" }))
    });
}

fn error_card(
    ui: &mut egui::Ui,
    err: &str,
    host: &gopanel_core::Host,
    app: &mut App,
    ctx: &egui::Context,
) {
    theme::card(ui, |ui| {
        ui.label(egui::RichText::new("Could not inspect the web server").strong());
        ui.label(
            egui::RichText::new(err)
                .size(crate::theme::fs(ui, 11.0))
                .weak(),
        );
        ui.add_space(8.0);
        if theme::primary_button(ui, "Retry").clicked() {
            app.webserver_for = None;
        }
    });
    let _ = (host, ctx);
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
