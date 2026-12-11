use eframe::egui;

use crate::app::App;
use crate::theme::{self, Icon};

impl App {
    pub fn connect_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let p = theme::palette_for(ui);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(p.bg)
                    .inner_margin(egui::Margin::symmetric(48, 34)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(42.0), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 12, p.accent);
                    theme::paint_icon(
                        ui.painter(),
                        egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(24.0)),
                        Icon::Server,
                        egui::Color32::WHITE,
                    );
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new("RemotePanel")
                                .size(crate::theme::fs(ui, 23.0))
                                .strong()
                                .color(p.text),
                        );
                        ui.label(
                            egui::RichText::new("Choose a server to connect")
                                .size(crate::theme::fs(ui, 11.5))
                                .color(p.muted),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::primary_button(ui, "+  Add SSH Server").clicked() {
                            self.input.server.start_add();
                        }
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
                    });
                });
                ui.add_space(22.0);
                ui.label(
                    egui::RichText::new("SERVERS")
                        .size(crate::theme::fs(ui, 10.0))
                        .strong()
                        .color(p.muted),
                );
                ui.label(
                    egui::RichText::new(
                        "Connect to a saved server to open the control panel. Logging out returns here.",
                    )
                    .size(crate::theme::fs(ui, 11.5))
                    .color(p.muted),
                );
                ui.add_space(12.0);

                if let Some(err) = &self.bus.connect_err {
                    theme::banner(ui, theme::BannerKind::Danger, "Connection failed", err);
                    ui.add_space(10.0);
                }
                if self.notice_error && !self.notice.is_empty() {
                    theme::banner(ui, theme::BannerKind::Danger, "", &self.notice);
                    ui.add_space(8.0);
                }

                let hosts = self.hosts.clone();
                if hosts.is_empty() {
                    let add = theme::empty_state(
                        ui,
                        Icon::Server,
                        "No servers yet",
                        "Add your first SSH server, then connect to it from this list.",
                        Some("Add SSH Server"),
                    );
                    if add {
                        self.input.server.start_add();
                    }
                    return;
                }

                let online_count = hosts.iter().filter(|h| h.status == "online").count();
                let offline_count = hosts.iter().filter(|h| h.status == "offline").count();
                let total_str = hosts.len().to_string();
                let online_str = online_count.to_string();
                let offline_str = offline_count.to_string();
                if ui.available_width() >= 620.0 {
                    ui.columns(3, |cols| {
                        theme::kpi_card(
                            &mut cols[0],
                            Icon::Server,
                            "Saved servers",
                            &total_str,
                            "SSH fleet",
                            p.accent,
                        );
                        theme::kpi_card(
                            &mut cols[1],
                            Icon::Check,
                            "Online",
                            &online_str,
                            "ready to connect",
                            p.success,
                        );
                        theme::kpi_card(
                            &mut cols[2],
                            Icon::Warning,
                            "Offline",
                            &offline_str,
                            "unreachable",
                            if offline_count > 0 { p.danger } else { p.muted },
                        );
                    });
                    ui.add_space(12.0);
                }

                if hosts.len() > 1 {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.input.server_filter)
                                .hint_text("Filter servers by name, hostname, or OS…")
                                .desired_width(ui.available_width().clamp(200.0, 340.0)),
                        );
                        if !self.input.server_filter.is_empty() && ui.button("Clear").clicked() {
                            self.input.server_filter.clear();
                        }
                    });
                    ui.add_space(8.0);
                }

                let query = self.input.server_filter.trim().to_ascii_lowercase();
                let visible_hosts: Vec<_> = hosts
                    .into_iter()
                    .filter(|h| {
                        query.is_empty()
                            || h.name.to_ascii_lowercase().contains(&query)
                            || h.hostname.to_ascii_lowercase().contains(&query)
                            || h.username.to_ascii_lowercase().contains(&query)
                            || os_label(h).to_ascii_lowercase().contains(&query)
                    })
                    .collect();

                let list_height = (ui.available_height() - 44.0).max(180.0);
                egui::ScrollArea::vertical()
                    .max_height(list_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                theme::card(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if visible_hosts.is_empty() {
                        ui.label(
                            egui::RichText::new("No servers match your filter.")
                                .size(crate::theme::fs(ui, 12.0))
                                .color(p.muted),
                        );
                    }
                    let total_visible = visible_hosts.len();
                    for (index, host) in visible_hosts.iter().enumerate() {
                        let (status_color, status_label) = match host.status.as_str() {
                            "online" => (p.success, "Ready"),
                            "offline" => (p.danger, "Offline"),
                            _ => (p.warning, "Unknown"),
                        };
                        let auth = match host.authentication.as_str() {
                            "key" => "key auth",
                            "agent" => "agent auth",
                            _ => "password auth",
                        };
                        ui.horizontal(|ui| {
                            let (dot, _) =
                                ui.allocate_exact_size(egui::Vec2::splat(10.0), egui::Sense::hover());
                            ui.painter().circle_filled(dot.center(), 3.5, status_color);
                            ui.vertical(|ui| {
                                ui.label(
                                    egui::RichText::new(&host.name)
                                        .size(crate::theme::fs(ui, 14.0))
                                        .strong()
                                        .color(p.text),
                                );
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{}@{}:{}  ·  {}  ·  {}",
                                        host.username,
                                        host.hostname,
                                        host.port,
                                        auth,
                                        os_label(host)
                                    ))
                                    .size(crate::theme::fs(ui, 10.5))
                                    .color(p.muted),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if theme::icon_button(ui, Icon::Warning, "Delete server")
                                        .clicked()
                                    {
                                        let target = host.clone();
                                        self.ask_confirm(
                                            "Delete server",
                                            format!(
                                                "Delete '{}' ({}) and its stored logs/config backups? Sites and remote files are not deleted.",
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
                                    if theme::icon_button(ui, Icon::Gear, "Edit server").clicked() {
                                        self.input.server.start_edit(host);
                                    }
                                    let connecting = self
                                        .connect_for
                                        .as_deref()
                                        .is_some_and(|key| key == host.key);
                                    if connecting {
                                        ui.spinner();
                                        ui.label(
                                            egui::RichText::new("Connecting…")
                                                .size(crate::theme::fs(ui, 10.0))
                                                .color(p.muted),
                                        );
                                    } else if ui
                                        .add_enabled(
                                            !self.bus.loading.contains("server.connect"),
                                            egui::Button::new(
                                                egui::RichText::new("Connect")
                                                    .strong()
                                                    .color(egui::Color32::WHITE),
                                            )
                                            .fill(p.accent)
                                            .corner_radius(7),
                                        )
                                        .clicked()
                                    {
                                        self.spawn_connect(ctx, host.clone());
                                    }
                                    theme::status_pill(ui, status_label, status_color);
                                },
                            );
                        });
                        if index + 1 < total_visible {
                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(8.0);
                        }
                    }
                });

                    });

                ui.add_space(18.0);
                ui.label(
                    egui::RichText::new(format!(
                        "RemotePanel v{}  ·  credentials stay on this machine",
                        env!("CARGO_PKG_VERSION")
                    ))
                    .size(crate::theme::fs(ui, 9.5))
                    .color(p.muted),
                );
            });
    }
}

fn os_label(host: &gopanel_core::Host) -> String {
    if host.operating_system.is_empty() {
        "OS not detected".to_string()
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
