use eframe::egui;
use gopanel_core::service;
use gopanel_core::service::installers::{InstallOutcome, ServiceId, ServiceStatus};
use gopanel_core::service::webserver::WebServers;
use gopanel_core::ssh::SshSession;

use crate::app::{App, Screen, ServiceOperation, ServiceOperationKind};
use crate::theme;

impl App {
    pub fn ui_services(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };

        if self.services_for.as_deref() != Some(host.key.as_str())
            && !self.bus.loading.contains("services.status")
        {
            self.services_for = Some(host.key.clone());
            let target = host.clone();
            self.spawn_services(ctx, async move {
                let mut session = SshSession::connect(&target).await?;
                let statuses = service::installers::detect_services(&mut session).await;
                session.disconnect().await;
                statuses
            });
        }

        let statuses: Vec<ServiceStatus> = self.bus.services.clone();
        let web = self.bus.webservers.clone();
        let installed = statuses.iter().filter(|status| status.installed).count();
        let service_busy = self.bus.loading.contains("services.install")
            || self.bus.loading.contains("services.uninstall");
        ui.horizontal_wrapped(|ui| {
            if ui.button("Refresh status").clicked() {
                let target = host.clone();
                self.spawn_services(ctx, async move {
                    let mut session = SshSession::connect(&target).await?;
                    let statuses = service::installers::detect_services(&mut session).await;
                    session.disconnect().await;
                    statuses
                });
            }
            if ui.button("Select all").clicked() {
                let mut all: std::collections::HashSet<ServiceId> =
                    ServiceId::ALL.into_iter().collect();
                if web.apache.is_some() {
                    all.remove(&ServiceId::Nginx);
                } else if web.nginx.is_some() {
                    all.remove(&ServiceId::Apache);
                } else {
                    all.remove(&ServiceId::Nginx);
                }
                self.input.services.selected = all;
            }
            if ui.button("Clear").clicked() {
                self.input.services.selected.clear();
            }
            ui.label(
                egui::RichText::new(format!(
                    "{installed} of {} installed  ·  {} selected",
                    statuses.len(),
                    self.input.services.selected.len()
                ))
                .size(crate::theme::fs(ui, 10.5))
                .weak(),
            );
        });

        if let Some(err) = &self.bus.services_err {
            ui.add_space(6.0);
            ui.colored_label(ui.visuals().error_fg_color, err);
        }
        if let Some(operation) = &self.bus.services_operation {
            let running_tag = match operation.kind {
                ServiceOperationKind::Install => "services.install",
                ServiceOperationKind::Uninstall => "services.uninstall",
            };
            let running = self.bus.loading.contains(running_tag);
            if running {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
                let elapsed = operation.started.elapsed();
                let fraction = (0.05 + elapsed.as_secs_f32() / 600.0 * 0.85).clamp(0.05, 0.92);
                let verb = match operation.kind {
                    ServiceOperationKind::Install => "Installing",
                    ServiceOperationKind::Uninstall => "Uninstalling",
                };
                theme::card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            egui::RichText::new(format!(
                                "{verb} {} selected service(s)…",
                                operation.ids.len()
                            ))
                            .size(crate::theme::fs(ui, 12.0))
                            .strong(),
                        );
                    });
                    ui.label(
                        egui::RichText::new(
                            operation
                                .ids
                                .iter()
                                .map(|id| id.software())
                                .collect::<Vec<_>>()
                                .join("  ·  "),
                        )
                        .size(crate::theme::fs(ui, 10.5))
                        .weak(),
                    );
                    ui.add_space(6.0);
                    ui.add(
                        egui::ProgressBar::new(fraction)
                            .animate(true)
                            .desired_height(16.0)
                            .fill(ui.visuals().selection.bg_fill),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "estimated {:.0}% · elapsed {}. Package operations can take several minutes.",
                            fraction * 100.0,
                            format_duration(elapsed)
                        ))
                        .size(crate::theme::fs(ui, 10.5))
                        .weak(),
                    );
                });
            } else if let Some(finished) = operation.finished {
                let success = operation.success.unwrap_or(false);
                let verb = match operation.kind {
                    ServiceOperationKind::Install => "Installed",
                    ServiceOperationKind::Uninstall => "Uninstalled",
                };
                let title = format!(
                    "{} {} service(s) {}",
                    verb,
                    operation.ids.len(),
                    if success {
                        "successfully"
                    } else {
                        "with errors"
                    }
                );
                let detail = format!(
                    "{} · completed in {}",
                    operation
                        .ids
                        .iter()
                        .map(|id| id.software())
                        .collect::<Vec<_>>()
                        .join(", "),
                    format_duration(finished)
                );
                let p = theme::palette_for(ui);
                let color = if success { p.success } else { p.danger };
                egui::Frame::new()
                    .fill(color.gamma_multiply(0.10))
                    .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.4)))
                    .corner_radius(9)
                    .inner_margin(12)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (rect, _) = ui
                                .allocate_exact_size(egui::Vec2::splat(20.0), egui::Sense::hover());
                            theme::paint_icon(
                                ui.painter(),
                                egui::Rect::from_center_size(
                                    rect.center(),
                                    egui::Vec2::splat(18.0),
                                ),
                                if success {
                                    theme::Icon::Check
                                } else {
                                    theme::Icon::Warning
                                },
                                color,
                            );
                            ui.add_space(24.0);
                            ui.vertical(|ui| {
                                ui.label(
                                    egui::RichText::new(&title)
                                        .size(crate::theme::fs(ui, 12.5))
                                        .strong()
                                        .color(color),
                                );
                                ui.label(
                                    egui::RichText::new(&detail)
                                        .size(crate::theme::fs(ui, 10.5))
                                        .weak(),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button("Dismiss").clicked() {
                                        self.bus.services_operation = None;
                                    }
                                    if ui.button("Refresh status").clicked() {
                                        self.services_for = None;
                                    }
                                },
                            );
                        });
                        let log = self.bus.text.get(running_tag).map(String::as_str);
                        let error = self.bus.errors.get(running_tag).map(String::as_str);
                        let details = if success { log } else { error.or(log) };
                        if let Some(details) = details.filter(|text| !text.trim().is_empty()) {
                            egui::CollapsingHeader::new(
                                egui::RichText::new("Operation log")
                                    .size(crate::theme::fs(ui, 11.0)),
                            )
                            .id_salt("service_operation_log")
                            .show(ui, |ui| {
                                egui::ScrollArea::vertical()
                                    .max_height(220.0)
                                    .show(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(details)
                                                .monospace()
                                                .size(crate::theme::fs(ui, 10.0))
                                                .color(ui.visuals().weak_text_color()),
                                        );
                                    });
                            });
                        }
                    });
            }
        }

        if web.installed_count() == 1 {
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(
                    "Apache and nginx are mutually exclusive. Uninstall the active web server here first, then install the other one from this page or the Web Server page.",
                )
                .size(crate::theme::fs(ui, 10.5))
                .weak(),
            );
        }
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(
                "Installer rules: Apache and nginx are mutually exclusive; phpMyAdmin requires an active web server and PHP; Composer and WP-CLI require PHP. Uninstall removes packages but keeps configuration and database data.",
            )
            .size(crate::theme::fs(ui, 10.5))
            .weak(),
        );
        let installed_tabs: Vec<ServiceId> = ServiceId::ALL
            .into_iter()
            .filter(|id| is_installed(&statuses, *id))
            .collect();
        if !installed_tabs.is_empty() {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new("INSTALLED SERVICES")
                        .size(crate::theme::fs(ui, 9.5))
                        .strong()
                        .weak(),
                );
                for id in &installed_tabs {
                    if theme::tab(ui, self.screen == screen_for(*id), id.software()).clicked() {
                        self.screen = screen_for(*id);
                    }
                }
            });
        }
        ui.add_space(10.0);

        let mut selected = self.input.services.selected.clone();
        let mut navigate: Option<Screen> = None;
        let mut install_one: Option<ServiceId> = None;
        let mut uninstall_one: Option<ServiceId> = None;
        let mut last_category = "";

        theme::card(ui, |ui| {
            egui::ScrollArea::horizontal().show(ui, |ui| {
                egui::Grid::new("services_grid")
                    .striped(true)
                    .num_columns(6)
                    .spacing([22.0, 10.0])
                    .show(ui, |ui| {
                        for header in [
                            "SERVICE",
                            "SOFTWARE",
                            "VERSION",
                            "STATUS",
                            "CONFIGURED",
                            "ACTIONS",
                        ] {
                            ui.label(
                                egui::RichText::new(header)
                                    .size(crate::theme::fs(ui, 10.0))
                                    .strong()
                                    .color(ui.visuals().weak_text_color()),
                            );
                        }
                        ui.end_row();

                        for id in ServiceId::ALL {
                            if id.category() != last_category {
                                last_category = id.category();
                                ui.label(
                                    egui::RichText::new(id.category())
                                        .size(crate::theme::fs(ui, 10.0))
                                        .strong()
                                        .color(ui.visuals().weak_text_color()),
                                );
                                for _ in 0..5 {
                                    ui.label("");
                                }
                                ui.end_row();
                            }

                            let mut checked = selected.contains(&id);
                            if ui
                                .checkbox(
                                    &mut checked,
                                    egui::RichText::new(id.label())
                                        .size(crate::theme::fs(ui, 12.5)),
                                )
                                .changed()
                            {
                                if checked {
                                    selected.insert(id);
                                    if id == ServiceId::Apache {
                                        selected.remove(&ServiceId::Nginx);
                                    } else if id == ServiceId::Nginx {
                                        selected.remove(&ServiceId::Apache);
                                    }
                                } else {
                                    selected.remove(&id);
                                }
                            }
                            ui.label(
                                egui::RichText::new(id.software()).size(crate::theme::fs(ui, 11.5)),
                            );
                            let status = statuses.iter().find(|status| status.id == id);
                            let version = status
                                .map(|status| short_version(&status.version))
                                .filter(|version| !version.is_empty())
                                .unwrap_or_else(|| "—".to_string());
                            ui.label(
                                egui::RichText::new(version)
                                    .monospace()
                                    .size(crate::theme::fs(ui, 10.5))
                                    .weak(),
                            );
                            match status {
                                Some(status) if status.installed => {
                                    theme::status_pill(
                                        ui,
                                        "Installed",
                                        ui.visuals().widgets.active.bg_stroke.color,
                                    );
                                }
                                Some(_) => {
                                    theme::status_pill(
                                        ui,
                                        "Not installed",
                                        ui.visuals().weak_text_color(),
                                    );
                                }
                                None => {
                                    ui.label(egui::RichText::new("—").weak());
                                }
                            }
                            ui.label(
                                egui::RichText::new(
                                    if status.is_some_and(|status| status.installed) {
                                        "Ready"
                                    } else {
                                        "—"
                                    },
                                )
                                .size(crate::theme::fs(ui, 10.0))
                                .weak(),
                            );

                            ui.horizontal(|ui| {
                                let is_installed = status.is_some_and(|status| status.installed);
                                if is_installed {
                                    let p = theme::palette_for(ui);
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("Uninstall")
                                                    .size(crate::theme::fs(ui, 10.5))
                                                    .color(p.danger)
                                                    .strong(),
                                            )
                                            .fill(p.danger.gamma_multiply(0.08)),
                                        )
                                        .on_hover_text(
                                            "Remove packages; configuration and data are kept",
                                        )
                                        .clicked()
                                    {
                                        uninstall_one = Some(id);
                                    }
                                } else {
                                    let blocked = install_block(id, &statuses, &web, &selected);
                                    let response = ui.add_enabled(
                                        !service_busy && blocked.is_none(),
                                        egui::Button::new(
                                            egui::RichText::new("Install")
                                                .size(crate::theme::fs(ui, 10.5)),
                                        ),
                                    );
                                    if let Some(text) = blocked {
                                        response.on_hover_text(text);
                                    } else if response.clicked() {
                                        install_one = Some(id);
                                    }
                                }
                                if ui
                                    .small_button("Settings")
                                    .on_hover_text(
                                        "Open this service's dedicated configuration page",
                                    )
                                    .clicked()
                                {
                                    navigate = Some(screen_for(id));
                                }
                            });
                            ui.end_row();
                        }
                    });
            });
        });

        self.input.services.selected = selected;
        if let Some(screen) = navigate {
            self.screen = screen;
        }

        let selected = self.input.services.selected.clone();
        let install_ids: Vec<ServiceId> = ServiceId::ALL
            .into_iter()
            .filter(|id| selected.contains(id) && !is_installed(&statuses, *id))
            .filter(|id| install_block(*id, &statuses, &web, &selected).is_none())
            .collect();
        let uninstall_ids: Vec<ServiceId> = ServiceId::ALL
            .into_iter()
            .filter(|id| selected.contains(id) && is_installed(&statuses, *id))
            .collect();

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let install = ui.add_enabled(
                !service_busy && !install_ids.is_empty(),
                egui::Button::new(
                    egui::RichText::new(format!("Install Selected ({})", install_ids.len()))
                        .color(egui::Color32::WHITE)
                        .strong(),
                )
                .fill(ui.visuals().selection.bg_fill)
                .corner_radius(8),
            );
            if install.clicked() {
                open_install(self, &host, install_ids.clone());
            }
            let p = theme::palette_for(ui);
            let uninstall = ui.add_enabled(
                !service_busy && !uninstall_ids.is_empty(),
                egui::Button::new(
                    egui::RichText::new(format!("Uninstall Selected ({})", uninstall_ids.len()))
                        .color(p.danger)
                        .strong(),
                )
                .fill(p.danger.gamma_multiply(0.10))
                .stroke(egui::Stroke::new(1.0, p.danger.gamma_multiply(0.4)))
                .corner_radius(8),
            );
            if uninstall.clicked() {
                open_uninstall(self, &host, uninstall_ids.clone());
            }
            if selected.is_empty() {
                ui.label(
                    egui::RichText::new("Select services to install or uninstall.")
                        .size(crate::theme::fs(ui, 10.5))
                        .weak(),
                );
            }
        });

        if let Some(id) = install_one {
            open_install(self, &host, vec![id]);
        }
        if let Some(id) = uninstall_one {
            open_uninstall(self, &host, vec![id]);
        }

        self.tag_output(ui, "services.status");
    }
}

fn open_install(app: &mut App, host: &gopanel_core::Host, ids: Vec<ServiceId>) {
    let target = host.clone();
    let count = ids.len();
    let names = ids
        .iter()
        .map(|id| id.label())
        .collect::<Vec<_>>()
        .join(", ");
    app.ask_confirm(
        "Install services",
        format!(
            "Install {count} selected service(s) on this server?\n\n{names}\n\nThis can take several minutes and may restart services."
        ),
        move |app, ctx| {
            app.bus.services_operation = Some(ServiceOperation {
                kind: ServiceOperationKind::Install,
                ids: ids.clone(),
                started: std::time::Instant::now(),
                finished: None,
                success: None,
            });
            app.spawn_text(ctx, "services.install", async move {
                let mut session = SshSession::connect(&target).await?;
                let outcomes = service::installers::install_services(&mut session, &ids).await;
                session.disconnect().await;
                Ok(outcomes_text(&outcomes))
            });
        },
    );
}

fn open_uninstall(app: &mut App, host: &gopanel_core::Host, ids: Vec<ServiceId>) {
    let target = host.clone();
    let count = ids.len();
    let names = ids
        .iter()
        .map(|id| id.label())
        .collect::<Vec<_>>()
        .join(", ");
    app.ask_confirm(
        "Uninstall services",
        format!(
            "Remove packages for {count} selected service(s)?\n\n{names}\n\nConfiguration and database data are kept, but the services will stop."
        ),
        move |app, ctx| {
            app.bus.services_operation = Some(ServiceOperation {
                kind: ServiceOperationKind::Uninstall,
                ids: ids.clone(),
                started: std::time::Instant::now(),
                finished: None,
                success: None,
            });
            app.spawn_text(ctx, "services.uninstall", async move {
                let mut session = SshSession::connect(&target).await?;
                let outcomes = service::installers::uninstall_services(&mut session, &ids).await;
                session.disconnect().await;
                Ok(outcomes_text(&outcomes))
            });
        },
    );
}

fn outcomes_text(outcomes: &[InstallOutcome]) -> String {
    format!(
        "{}\n\nClick Refresh status to update the table.",
        outcomes
            .iter()
            .map(|outcome| format!("{}: {}", outcome.id.label(), outcome.message))
            .collect::<Vec<_>>()
            .join("\n")
    )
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

fn is_installed(statuses: &[ServiceStatus], id: ServiceId) -> bool {
    statuses
        .iter()
        .any(|status| status.id == id && status.installed)
}

fn install_block(
    id: ServiceId,
    statuses: &[ServiceStatus],
    web: &WebServers,
    selected: &std::collections::HashSet<ServiceId>,
) -> Option<&'static str> {
    let has_php = is_installed(statuses, ServiceId::Php) || selected.contains(&ServiceId::Php);
    let has_web = web.installed_count() > 0
        || selected.contains(&ServiceId::Apache)
        || selected.contains(&ServiceId::Nginx);
    if id == ServiceId::Apache && web.nginx.is_some() && web.apache.is_none() {
        Some(
            "nginx is already installed. Uninstall it first; Apache and nginx are mutually exclusive.",
        )
    } else if id == ServiceId::Nginx && web.apache.is_some() && web.nginx.is_none() {
        Some(
            "Apache is already installed. Uninstall it first; Apache and nginx are mutually exclusive.",
        )
    } else if id == ServiceId::PhpMyAdmin && !has_web {
        Some("Install Apache or nginx first, then install phpMyAdmin.")
    } else if id == ServiceId::PhpMyAdmin && !has_php {
        Some("Install PHP first, then install phpMyAdmin.")
    } else if matches!(id, ServiceId::Composer | ServiceId::WpCli) && !has_php {
        Some("Install PHP first; this tool runs on PHP.")
    } else {
        None
    }
}

fn short_version(version: &str) -> String {
    let version = version.lines().next().unwrap_or("").trim();
    if version.chars().count() > 52 {
        format!("{}…", version.chars().take(51).collect::<String>())
    } else {
        version.to_string()
    }
}

fn screen_for(id: ServiceId) -> Screen {
    match id {
        ServiceId::Apache | ServiceId::Nginx => Screen::WebServer,
        ServiceId::Mysql => Screen::Mysql,
        ServiceId::Php => Screen::Php,
        ServiceId::Certbot => Screen::Ssl,
        ServiceId::Fail2ban => Screen::Fail2ban,
        ServiceId::Composer
        | ServiceId::NodeJs
        | ServiceId::WpCli
        | ServiceId::PhpMyAdmin
        | ServiceId::Redis => Screen::Addon(id),
    }
}
