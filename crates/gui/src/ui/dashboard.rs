use std::time::{Duration, Instant};

use eframe::egui;
use gopanel_core::service::installers::ServiceStatus;
use gopanel_core::service::webserver::WebServerKind;
use gopanel_core::service::{self, ServiceKind};
use gopanel_core::ssh::SshSession;

use crate::app::{App, ConfigTab, Screen};
use crate::inputs::{DashboardLayout, DashboardWidget, DashboardZone};
use crate::theme;

enum WidgetCmd {
    MoveUp(DashboardWidget),
    MoveDown(DashboardWidget),
    SetZone(DashboardWidget, DashboardZone),
    Remove(DashboardWidget),
}

impl App {
    pub fn ui_dashboard(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };

        // Refresh system gauges every five seconds while the dashboard is visible.
        let now = Instant::now();
        let due = self.system_for.as_deref() != Some(host.key.as_str())
            || self
                .system_last_refresh
                .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(5));
        if due && !self.bus.loading.contains("system.info") {
            self.system_for = Some(host.key.clone());
            let target = host.clone();
            let poller = self.poller.clone();
            self.spawn_system_info(ctx, host.key.clone(), async move {
                let mut guard = poller.acquire(&target).await?;
                let info = service::system::info(guard.session()?).await;
                if info.is_ok() {
                    return info;
                }
                guard.invalidate().await;
                let mut guard = poller.acquire(&target).await?;
                let info = service::system::info(guard.session()?).await;
                if info.is_err() {
                    guard.invalidate().await;
                }
                info
            });
        }
        ctx.request_repaint_after(Duration::from_secs(1));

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

        // Anchored top toolbar
        theme::toolbar(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !self.bus.loading.contains("system.info"),
                        egui::Button::new("Refresh"),
                    )
                    .clicked()
                {
                    self.system_for = Some(host.key.clone());
                    self.services_for = None;
                    self.webserver_for = None;
                    let target = host.clone();
                    self.spawn_system_info(ctx, host.key.clone(), async move {
                        let mut session = SshSession::connect(&target).await?;
                        let info = service::system::info(&mut session).await;
                        session.disconnect().await;
                        info
                    });
                }
                if theme::tab(
                    ui,
                    self.input.dashboard.editing,
                    if self.input.dashboard.editing {
                        "Done customizing"
                    } else {
                        "Customize layout"
                    },
                )
                .clicked()
                {
                    self.input.dashboard.editing = !self.input.dashboard.editing;
                }
                if theme::danger_button(ui, "Reboot").clicked() {
                    let target = host.clone();
                    let name = host.name.clone();
                    self.ask_confirm(
                        "Reboot server",
                        format!(
                            "Reboot {name} now? All sessions and services will stop. The server may take a minute to come back."
                        ),
                        move |app, ctx| {
                            app.spawn_text(ctx, "system.power", async move {
                                let mut session = SshSession::connect(&target).await?;
                                let result = service::system::reboot(&mut session).await;
                                session.disconnect().await;
                                result
                            });
                        },
                    );
                }
                if theme::danger_button(ui, "Shutdown").clicked() {
                    let target = host.clone();
                    let name = host.name.clone();
                    self.ask_confirm(
                        "Shut down server",
                        format!(
                            "Power off {name} now? It will stay offline until you start it manually."
                        ),
                        move |app, ctx| {
                            app.spawn_text(ctx, "system.power", async move {
                                let mut session = SshSession::connect(&target).await?;
                                let result = service::system::shutdown(&mut session).await;
                                session.disconnect().await;
                                result
                            });
                        },
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.bus.loading.contains("system.info") {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(
                                egui::RichText::new("Refreshing…")
                                    .size(crate::theme::fs(ui, 10.5))
                                    .weak(),
                            );
                        });
                    } else if let Some(last) = self.system_last_refresh {
                        ui.label(
                            egui::RichText::new(format!(
                                "Updated {}s ago",
                                Instant::now().duration_since(last).as_secs()
                            ))
                            .size(crate::theme::fs(ui, 10.5))
                            .weak(),
                        );
                    }
                });
            });
        });

        self.tag_output(ui, "system.updates");
        self.tag_output(ui, "system.upgrade");
        self.tag_output(ui, "system.power");
        self.tag_output(ui, "system.exec");

        if let Some(err) = &self.bus.system_err {
            ui.add_space(6.0);
            theme::banner(ui, theme::BannerKind::Danger, "Telemetry unavailable", err);
        }

        // Customization bar: add/remove components from any tab & reset layout
        if self.input.dashboard.editing {
            ui.add_space(8.0);
            let mut changed = false;
            theme::card(ui, |ui| {
                ui.horizontal(|ui| {
                    theme::section_label(ui, "Customize dashboard");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Reset default").clicked() {
                            self.input.dashboard = DashboardLayout::default();
                            self.input.dashboard.editing = true;
                            changed = true;
                        }
                    });
                });
                ui.label(
                    egui::RichText::new(
                        "Add components from other tabs below, or use the ↑ / ↓ / Left / Right / Full / × buttons on any card to place or remove it.",
                    )
                    .size(crate::theme::fs(ui, 11.0))
                    .weak(),
                );
                ui.add_space(6.0);
                let missing: Vec<DashboardWidget> = DashboardWidget::ALL
                    .into_iter()
                    .filter(|w| !self.input.dashboard.contains(*w))
                    .collect();
                if missing.is_empty() {
                    ui.label(
                        egui::RichText::new(
                            "All available components are currently on the dashboard.",
                        )
                        .size(crate::theme::fs(ui, 11.0))
                        .weak(),
                    );
                } else {
                    ui.horizontal_wrapped(|ui| {
                        for widget in missing {
                            let label = format!("+ {} ({})", widget.title(), widget.source_tab());
                            if ui.button(label).clicked() {
                                self.input.dashboard.add(widget, widget.default_zone());
                                changed = true;
                            }
                        }
                    });
                }
            });
            if changed {
                self.save_dashboard_layout();
            }
        }

        let items = self.input.dashboard.items.clone();
        if items.is_empty() {
            ui.add_space(12.0);
            if theme::empty_state(
                ui,
                theme::Icon::Dashboard,
                "Dashboard is empty",
                "Open Customize layout to add widgets from System, Web, Security, Docker, or Logs.",
                Some("Customize layout"),
            ) {
                self.input.dashboard.editing = true;
            }
            return;
        }

        let full_widgets: Vec<DashboardWidget> = items
            .iter()
            .filter(|i| i.zone == DashboardZone::Full)
            .map(|i| i.widget)
            .collect();
        let left_widgets: Vec<DashboardWidget> = items
            .iter()
            .filter(|i| i.zone == DashboardZone::Left)
            .map(|i| i.widget)
            .collect();
        let right_widgets: Vec<DashboardWidget> = items
            .iter()
            .filter(|i| i.zone == DashboardZone::Right)
            .map(|i| i.widget)
            .collect();

        let mut cmds: Vec<WidgetCmd> = Vec::new();

        // Full-width zone
        for (idx, widget) in full_widgets.iter().enumerate() {
            ui.add_space(10.0);
            self.render_dashboard_card(
                ui,
                ctx,
                &host,
                *widget,
                DashboardZone::Full,
                idx > 0,
                idx + 1 < full_widgets.len(),
                &mut cmds,
            );
        }

        // Balanced 2-column zone (only allocate 2 columns if both have widgets and the
        // viewport is wide enough to keep cards symmetrical; otherwise stack full-width).
        let can_split = ui.available_width() >= 640.0;
        if !left_widgets.is_empty() && !right_widgets.is_empty() && can_split {
            ui.add_space(10.0);
            ui.columns(2, |columns| {
                for (idx, widget) in left_widgets.iter().enumerate() {
                    if idx > 0 {
                        columns[0].add_space(10.0);
                    }
                    self.render_dashboard_card(
                        &mut columns[0],
                        ctx,
                        &host,
                        *widget,
                        DashboardZone::Left,
                        idx > 0,
                        idx + 1 < left_widgets.len(),
                        &mut cmds,
                    );
                }
                for (idx, widget) in right_widgets.iter().enumerate() {
                    if idx > 0 {
                        columns[1].add_space(10.0);
                    }
                    self.render_dashboard_card(
                        &mut columns[1],
                        ctx,
                        &host,
                        *widget,
                        DashboardZone::Right,
                        idx > 0,
                        idx + 1 < right_widgets.len(),
                        &mut cmds,
                    );
                }
            });
        } else {
            for (zone, list) in [
                (DashboardZone::Left, &left_widgets),
                (DashboardZone::Right, &right_widgets),
            ] {
                for (idx, widget) in list.iter().enumerate() {
                    ui.add_space(10.0);
                    self.render_dashboard_card(
                        ui,
                        ctx,
                        &host,
                        *widget,
                        zone,
                        idx > 0,
                        idx + 1 < list.len(),
                        &mut cmds,
                    );
                }
            }
        }

        if !cmds.is_empty() {
            for cmd in cmds {
                match cmd {
                    WidgetCmd::MoveUp(w) => self.input.dashboard.move_in_zone(w, true),
                    WidgetCmd::MoveDown(w) => self.input.dashboard.move_in_zone(w, false),
                    WidgetCmd::SetZone(w, z) => self.input.dashboard.set_zone(w, z),
                    WidgetCmd::Remove(w) => self.input.dashboard.remove(w),
                }
            }
            self.save_dashboard_layout();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_dashboard_card(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        host: &gopanel_core::Host,
        widget: DashboardWidget,
        zone: DashboardZone,
        can_up: bool,
        can_down: bool,
        cmds: &mut Vec<WidgetCmd>,
    ) {
        let editing = self.input.dashboard.editing;
        let p = theme::palette_for(ui);
        theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                theme::badge_icon(ui, icon_for_widget(widget), p.accent);
                theme::section_label(ui, widget.title());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if editing {
                        if ui
                            .small_button(egui::RichText::new("×").color(p.danger).strong())
                            .on_hover_text("Remove from dashboard")
                            .clicked()
                        {
                            cmds.push(WidgetCmd::Remove(widget));
                        }
                        for (target_zone, lbl) in [
                            (DashboardZone::Full, "Full"),
                            (DashboardZone::Right, "Right"),
                            (DashboardZone::Left, "Left"),
                        ] {
                            let active = zone == target_zone;
                            if ui
                                .selectable_label(
                                    active,
                                    egui::RichText::new(lbl).size(crate::theme::fs(ui, 10.0)),
                                )
                                .on_hover_text(format!("Place in {lbl}"))
                                .clicked()
                                && !active
                            {
                                cmds.push(WidgetCmd::SetZone(widget, target_zone));
                            }
                        }
                        if ui
                            .add_enabled(can_down, egui::Button::new("↓").small())
                            .on_hover_text("Move down")
                            .clicked()
                        {
                            cmds.push(WidgetCmd::MoveDown(widget));
                        }
                        if ui
                            .add_enabled(can_up, egui::Button::new("↑").small())
                            .on_hover_text("Move up")
                            .clicked()
                        {
                            cmds.push(WidgetCmd::MoveUp(widget));
                        }
                    } else if let Some(target_screen) = screen_for_widget(widget)
                        && ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(format!("{} →", widget.source_tab()))
                                        .size(crate::theme::fs(ui, 10.5))
                                        .color(p.accent),
                                )
                                .frame(false),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                    {
                        if widget == DashboardWidget::Updates {
                            self.config_tab = ConfigTab::System;
                            self.config_loaded = None;
                        }
                        self.screen = target_screen;
                    }
                });
            });
            ui.separator();
            ui.add_space(6.0);

            match widget {
                DashboardWidget::Gauges => self.widget_gauges(ui),
                DashboardWidget::SystemInfo => self.widget_system_info(ui),
                DashboardWidget::Services => self.widget_services(ui),
                DashboardWidget::QuickActions => self.widget_quick_actions(ui, ctx, host),
                DashboardWidget::WebServer => self.widget_web_server(ui, ctx, host),
                DashboardWidget::ManagedSites => self.widget_managed_sites(ui, host),
                DashboardWidget::Firewall => self.widget_firewall(ui, ctx, host),
                DashboardWidget::SslCerts => self.widget_ssl(ui, ctx, host),
                DashboardWidget::Docker => self.widget_docker(ui, ctx, host),
                DashboardWidget::Updates => self.widget_updates(ui, ctx, host),
                DashboardWidget::RecentLogs => self.widget_recent_logs(ui, host),
            }
        });
    }

    fn widget_gauges(&self, ui: &mut egui::Ui) {
        let info = self.bus.system_info.clone().unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            theme::gauge(
                ui,
                "CPU",
                info.cpu_percent,
                if info.cores.is_empty() {
                    "Not loaded".to_string()
                } else {
                    format!("{} cores", info.cores)
                }
                .as_str(),
            );
            theme::gauge(
                ui,
                "Memory",
                info.memory_percent,
                if info.memory.is_empty() {
                    "Not loaded"
                } else {
                    &info.memory
                },
            );
            theme::gauge(
                ui,
                "Disk",
                info.disk_percent,
                if info.disk.is_empty() {
                    "Not loaded"
                } else {
                    &info.disk
                },
            );
            ui.add_space(8.0);
            ui.vertical(|ui| {
                egui::Grid::new("dash_gauge_summary")
                    .num_columns(2)
                    .spacing([18.0, 8.0])
                    .show(ui, |ui| {
                        info_row(ui, "Hostname", value_or(&info.hostname));
                        info_row(ui, "Server IP", value_or(&info.ip));
                        info_row(ui, "Load average", value_or(&info.load));
                        info_row(ui, "Uptime", value_or(&info.uptime));
                        info_row(ui, "Disk free", value_or(&info.disk_free));
                    });
            });
        });
    }

    fn widget_system_info(&self, ui: &mut egui::Ui) {
        let info = self.bus.system_info.clone().unwrap_or_default();
        let web_label = self
            .bus
            .webservers
            .active()
            .map(|server| format!("{} {}", server.kind.label(), server.version))
            .unwrap_or_else(|| "Not detected".to_string());
        egui::Grid::new("system_info_grid")
            .num_columns(2)
            .spacing([22.0, 7.0])
            .show(ui, |ui| {
                info_row(ui, "Operating system", value_or(&info.os));
                info_row(ui, "Kernel", value_or(&info.kernel));
                info_row(ui, "Web server", &web_label);
                info_row(ui, "Hostname", value_or(&info.hostname));
                info_row(ui, "Server IP", value_or(&info.ip));
                info_row(ui, "Uptime", value_or(&info.uptime));
                info_row(ui, "Load average", value_or(&info.load));
                info_row(ui, "Memory", value_or(&info.memory));
                info_row(ui, "Disk free", value_or(&info.disk_free));
            });
    }

    fn widget_services(&mut self, ui: &mut egui::Ui) {
        let statuses = self.bus.services.clone();
        if let Some(err) = &self.bus.services_err {
            ui.colored_label(ui.visuals().error_fg_color, err);
        }
        if statuses.is_empty() {
            ui.label(
                egui::RichText::new(
                    "Refresh status on the Services screen to detect installed software.",
                )
                .size(crate::theme::fs(ui, 11.0))
                .weak(),
            );
        } else {
            let installed = statuses.iter().filter(|status| status.installed).count();
            ui.label(
                egui::RichText::new(format!("{installed} / {} installed", statuses.len()))
                    .size(crate::theme::fs(ui, 10.5))
                    .weak(),
            );
            ui.add_space(4.0);
            for status in &statuses {
                service_row(ui, status);
            }
        }
    }

    fn widget_quick_actions(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        host: &gopanel_core::Host,
    ) {
        ui.label(
            egui::RichText::new("Run a command")
                .strong()
                .size(crate::theme::fs(ui, 12.0)),
        );
        ui.label(
            egui::RichText::new("Runs as the SSH user; prefix with sudo if needed.")
                .size(crate::theme::fs(ui, 10.5))
                .weak(),
        );
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 68.0).max(160.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.input.command)
                    .hint_text("e.g. df -h")
                    .desired_width(w)
                    .code_editor(),
            );
            if theme::primary_button(ui, "Run").clicked() {
                let target = host.clone();
                let command = self.input.command.clone();
                self.spawn_text(ctx, "system.exec", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let out = session.exec(&command).await;
                    session.disconnect().await;
                    let out = out?;
                    Ok(format!(
                        "$ {command}\n{}\n{}",
                        out.stdout.trim_end(),
                        out.stderr.trim_end()
                    ))
                });
            }
        });
        ui.add_space(8.0);
        ui.collapsing("Restart a service", |ui| {
            ui.horizontal_wrapped(|ui| {
                for kind in ServiceKind::ALL
                    .into_iter()
                    .filter(|kind| !kind.restart_units().is_empty())
                {
                    if ui.button(kind.display()).clicked() {
                        let target = host.clone();
                        let label = kind.display().to_string();
                        self.spawn_text(ctx, "system.restart", async move {
                            let mut session = SshSession::connect(&target).await?;
                            let result =
                                service::restart_first(&mut session, kind.restart_units()).await;
                            session.disconnect().await;
                            result?;
                            Ok(format!("Restarted {label}"))
                        });
                    }
                }
            });
            self.tag_output(ui, "system.restart");
        });
    }

    fn widget_web_server(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        host: &gopanel_core::Host,
    ) {
        let p = theme::palette_for(ui);
        let web = self.bus.webservers.clone();
        if let Some(server) = web.active().cloned() {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("{} {}", server.kind.label(), server.version))
                        .size(crate::theme::fs(ui, 13.0))
                        .strong(),
                );
                if server.running {
                    theme::status_pill(ui, "Running", p.success);
                } else {
                    theme::status_pill(ui, "Stopped", p.warning);
                }
            });
            ui.add_space(6.0);
            let units: &'static [&'static str] = match server.kind {
                WebServerKind::Apache => &["apache2", "httpd"],
                WebServerKind::Nginx => &["nginx"],
            };
            ui.horizontal_wrapped(|ui| {
                if ui.button("Restart").clicked() {
                    let target = host.clone();
                    self.spawn_text(ctx, "webserver.lifecycle", async move {
                        let mut session = SshSession::connect(&target).await?;
                        let res = service::restart_first(&mut session, units).await;
                        session.disconnect().await;
                        res.map(|u| format!("Restarted {u}"))
                    });
                }
                if server.running {
                    if theme::danger_button(ui, "Stop").clicked() {
                        let target = host.clone();
                        self.ask_confirm(
                            "Stop web server",
                            format!(
                                "Stop {}? Active sites will go offline.",
                                server.kind.label()
                            ),
                            move |app, ctx| {
                                app.spawn_text(ctx, "webserver.lifecycle", async move {
                                    let mut session = SshSession::connect(&target).await?;
                                    let res = service::stop_first(&mut session, units).await;
                                    session.disconnect().await;
                                    res.map(|u| format!("Stopped {u}"))
                                });
                            },
                        );
                    }
                } else if theme::primary_button(ui, "Start").clicked() {
                    let target = host.clone();
                    self.spawn_text(ctx, "webserver.lifecycle", async move {
                        let mut session = SshSession::connect(&target).await?;
                        let res = service::start_first(&mut session, units).await;
                        session.disconnect().await;
                        res.map(|u| format!("Started {u}"))
                    });
                }
            });
            self.tag_output(ui, "webserver.lifecycle");
        } else if self.bus.loading.contains("webservers") {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    egui::RichText::new("Detecting web server…")
                        .size(crate::theme::fs(ui, 11.0))
                        .weak(),
                );
            });
        } else {
            ui.label(
                egui::RichText::new("No Apache or nginx installation detected.")
                    .size(crate::theme::fs(ui, 11.0))
                    .weak(),
            );
        }
    }

    fn widget_managed_sites(&mut self, ui: &mut egui::Ui, host: &gopanel_core::Host) {
        let p = theme::palette_for(ui);
        let sites = self
            .store
            .list_sites_for_host(&host.key)
            .unwrap_or_default();
        if sites.is_empty() {
            ui.label(
                egui::RichText::new("No sites created on this server yet.")
                    .size(crate::theme::fs(ui, 11.0))
                    .weak(),
            );
            ui.add_space(6.0);
            if theme::primary_button(ui, "New site").clicked() {
                self.screen = Screen::SiteWizard;
            }
            return;
        }
        for site in sites.iter().take(6) {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(&site.domain)
                        .size(crate::theme::fs(ui, 12.0))
                        .strong(),
                );
                theme::status_pill(
                    ui,
                    if site.ssl_mode == "letsencrypt" {
                        "Let's Encrypt"
                    } else {
                        "Self-signed"
                    },
                    if site.ssl_mode == "letsencrypt" {
                        p.success
                    } else {
                        p.muted
                    },
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Manage").clicked() {
                        self.input.manage.selected = Some(site.key.clone());
                        self.site_files_for = None;
                        self.screen = Screen::ManageSites;
                    }
                });
            });
        }
    }

    fn widget_firewall(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        host: &gopanel_core::Host,
    ) {
        let p = theme::palette_for(ui);
        if let Some(snap) = &self.bus.firewall_snapshot {
            let (rx, tx) = self.firewall_history.last().copied().unwrap_or((0.0, 0.0));
            egui::Grid::new("dash_fw_grid")
                .num_columns(2)
                .spacing([20.0, 6.0])
                .show(ui, |ui| {
                    info_row(
                        ui,
                        "Backend",
                        snap.backend.map(|b| b.label()).unwrap_or("Not detected"),
                    );
                    info_row(ui, "Live sockets", &snap.connections.len().to_string());
                    info_row(
                        ui,
                        "Rules (allow / deny)",
                        &format!("{} / {}", snap.allowed.len(), snap.denied.len()),
                    );
                    info_row(
                        ui,
                        "Traffic",
                        &format!("RX {:.1} KB/s · TX {:.1} KB/s", rx / 1024.0, tx / 1024.0),
                    );
                });
        } else if self.bus.loading.contains("fw.snapshot") {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    egui::RichText::new("Sampling firewall…")
                        .size(crate::theme::fs(ui, 11.0))
                        .weak(),
                );
            });
        } else {
            ui.label(
                egui::RichText::new("Click Sample now or open Firewall for live monitoring.")
                    .size(crate::theme::fs(ui, 11.0))
                    .color(p.muted),
            );
        }
        ui.add_space(6.0);
        if ui
            .add_enabled(
                !self.bus.loading.contains("fw.snapshot"),
                egui::Button::new("Sample now"),
            )
            .clicked()
        {
            self.spawn_firewall_snapshot(ctx, host.clone());
        }
    }

    fn widget_ssl(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, host: &gopanel_core::Host) {
        let p = theme::palette_for(ui);
        if self.bus.loading.contains("ssl.list") {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    egui::RichText::new("Loading certificates…")
                        .size(crate::theme::fs(ui, 11.0))
                        .weak(),
                );
            });
            return;
        }
        if self.bus.certs.is_empty() {
            ui.label(
                egui::RichText::new("No certificates loaded yet.")
                    .size(crate::theme::fs(ui, 11.0))
                    .weak(),
            );
        } else {
            for cert in self.bus.certs.iter().take(6) {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(&cert.name)
                            .size(crate::theme::fs(ui, 11.5))
                            .strong(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(days) = cert.days_left {
                            let color = if days <= 7 {
                                p.danger
                            } else if days <= 30 {
                                p.warning
                            } else {
                                p.success
                            };
                            theme::status_pill(ui, &format!("{days}d left"), color);
                        }
                    });
                });
            }
        }
        ui.add_space(6.0);
        if ui.button("Refresh certificates").clicked() {
            let target = host.clone();
            self.spawn_certs(ctx, async move {
                let mut session = SshSession::connect(&target).await?;
                let res = service::ssl::list_certificates(&mut session).await;
                session.disconnect().await;
                res
            });
        }
    }

    fn widget_docker(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, host: &gopanel_core::Host) {
        if self.bus.loading.contains("docker.list") {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    egui::RichText::new("Loading containers…")
                        .size(crate::theme::fs(ui, 11.0))
                        .weak(),
                );
            });
            return;
        }
        let containers = self.bus.docker.clone();
        if containers.is_empty() {
            ui.label(
                egui::RichText::new("No containers loaded yet.")
                    .size(crate::theme::fs(ui, 11.0))
                    .weak(),
            );
        } else {
            for container in containers.iter().take(6) {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(&container.name)
                            .size(crate::theme::fs(ui, 11.5))
                            .strong(),
                    );
                    ui.label(
                        egui::RichText::new(&container.status)
                            .size(crate::theme::fs(ui, 10.5))
                            .weak(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Restart").clicked() {
                            let target = host.clone();
                            let name = container.name.clone();
                            self.spawn_text(ctx, "docker.action", async move {
                                let mut session = SshSession::connect(&target).await?;
                                let res = service::docker::restart(&mut session, &name).await;
                                session.disconnect().await;
                                res?;
                                Ok(format!("Restarted {name}"))
                            });
                        }
                    });
                });
            }
        }
        ui.add_space(6.0);
        if ui.button("Refresh containers").clicked() {
            let target = host.clone();
            self.spawn_docker(ctx, async move {
                let mut session = SshSession::connect(&target).await?;
                let res = service::docker::list_containers(&mut session).await;
                session.disconnect().await;
                res
            });
        }
        self.tag_output(ui, "docker.action");
    }

    fn widget_updates(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        host: &gopanel_core::Host,
    ) {
        let count = self.bus.updates.len();
        if let Some(msg) = &self.bus.updates_message {
            ui.label(egui::RichText::new(msg).size(crate::theme::fs(ui, 11.5)));
        } else if count > 0 {
            ui.label(
                egui::RichText::new(format!("{count} package update(s) available."))
                    .size(crate::theme::fs(ui, 11.5))
                    .strong(),
            );
        } else {
            ui.label(
                egui::RichText::new("Check for pending distribution package updates.")
                    .size(crate::theme::fs(ui, 11.0))
                    .weak(),
            );
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !self.bus.loading.contains("config.system.updates"),
                    egui::Button::new("Check updates"),
                )
                .clicked()
            {
                self.spawn_system_updates(ctx, host.clone());
            }
            if theme::primary_button(ui, "Apply updates").clicked() {
                let target = host.clone();
                self.ask_confirm(
                    "Apply system updates",
                    "Run a full package upgrade on this server? This can take a long time and may restart services.",
                    move |app, ctx| {
                        app.spawn_text(ctx, "system.upgrade", async move {
                            let mut session = SshSession::connect(&target).await?;
                            let out = service::system::upgrade(&mut session).await;
                            session.disconnect().await;
                            out
                        });
                    },
                );
            }
        });
    }

    fn widget_recent_logs(&self, ui: &mut egui::Ui, host: &gopanel_core::Host) {
        let entries = self.store.recent_logs(&host.key, 6).unwrap_or_default();
        if entries.is_empty() {
            ui.label(
                egui::RichText::new("No audit log entries recorded for this server yet.")
                    .size(crate::theme::fs(ui, 11.0))
                    .weak(),
            );
            return;
        }
        for entry in &entries {
            let when = chrono::DateTime::from_timestamp(entry.date, 0)
                .map(|dt| dt.format("%H:%M:%S").to_string())
                .unwrap_or_else(|| "—".to_string());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(when)
                        .monospace()
                        .size(crate::theme::fs(ui, 10.0))
                        .weak(),
                );
                let cmd: String = entry.command.chars().take(64).collect();
                ui.label(
                    egui::RichText::new(cmd)
                        .monospace()
                        .size(crate::theme::fs(ui, 10.5)),
                );
            });
        }
    }
}

fn icon_for_widget(widget: DashboardWidget) -> theme::Icon {
    match widget {
        DashboardWidget::Gauges => theme::Icon::Dashboard,
        DashboardWidget::SystemInfo => theme::Icon::Server,
        DashboardWidget::Services => theme::Icon::Services,
        DashboardWidget::QuickActions => theme::Icon::Bolt,
        DashboardWidget::WebServer => theme::Icon::Globe,
        DashboardWidget::ManagedSites => theme::Icon::Layers,
        DashboardWidget::Firewall => theme::Icon::Shield,
        DashboardWidget::SslCerts => theme::Icon::Lock,
        DashboardWidget::Docker => theme::Icon::Box,
        DashboardWidget::Updates => theme::Icon::Download,
        DashboardWidget::RecentLogs => theme::Icon::Logs,
    }
}

fn screen_for_widget(widget: DashboardWidget) -> Option<Screen> {
    match widget {
        DashboardWidget::Gauges | DashboardWidget::SystemInfo | DashboardWidget::QuickActions => {
            None
        }
        DashboardWidget::Services => Some(Screen::Services),
        DashboardWidget::WebServer => Some(Screen::WebServer),
        DashboardWidget::ManagedSites => Some(Screen::ManageSites),
        DashboardWidget::Firewall => Some(Screen::Firewall),
        DashboardWidget::SslCerts => Some(Screen::Ssl),
        DashboardWidget::Docker => Some(Screen::Docker),
        DashboardWidget::Updates => Some(Screen::Configuration),
        DashboardWidget::RecentLogs => Some(Screen::Logs),
    }
}

fn info_row(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.label(
        egui::RichText::new(label)
            .size(crate::theme::fs(ui, 10.5))
            .weak(),
    );
    ui.label(
        egui::RichText::new(value)
            .size(crate::theme::fs(ui, 11.5))
            .strong(),
    );
    ui.end_row();
}

fn value_or(value: &str) -> &str {
    if value.is_empty() { "—" } else { value }
}

fn service_row(ui: &mut egui::Ui, status: &ServiceStatus) {
    let p = theme::palette_for(ui);
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(7.0), egui::Sense::hover());
        ui.painter().circle_filled(
            rect.center(),
            3.0,
            if status.installed { p.success } else { p.muted },
        );
        ui.label(
            egui::RichText::new(status.id.label())
                .size(crate::theme::fs(ui, 11.5))
                .color(if status.installed { p.text } else { p.muted }),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (color, label) = if status.installed {
                (p.success, "Installed")
            } else {
                (p.muted, "Not installed")
            };
            theme::status_pill(ui, label, color);
        });
    });
}
