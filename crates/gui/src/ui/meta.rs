use eframe::egui;
use gopanel_core::export;

use crate::app::App;

impl App {
    pub fn ui_logs(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context) {
        self.input.io.ensure_defaults();
        if !self.logs_loaded {
            self.logs_loaded = true;
            let loaded = match self.current_host() {
                Some(host) => self.store.recent_logs(&host.key, 200),
                None => self.store.recent_logs_all(200),
            };
            match loaded {
                Ok(list) => {
                    self.bus.logs = list;
                    self.bus.logs_err = None;
                }
                Err(err) => self.bus.logs_err = Some(err.to_string()),
            }
        }
        let selected_host = self.current_host().cloned();
        crate::theme::toolbar(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button("Load recent (all servers)").clicked() {
                    match self.store.recent_logs_all(200) {
                        Ok(list) => {
                            self.bus.logs = list;
                            self.bus.logs_err = None;
                        }
                        Err(err) => self.bus.logs_err = Some(err.to_string()),
                    }
                }
                if ui
                    .add_enabled(
                        selected_host.is_some(),
                        egui::Button::new("Load for selected server"),
                    )
                    .clicked()
                    && let Some(host) = selected_host.as_ref()
                {
                    match self.store.recent_logs(&host.key, 200) {
                        Ok(list) => {
                            self.bus.logs = list;
                            self.bus.logs_err = None;
                        }
                        Err(err) => self.bus.logs_err = Some(err.to_string()),
                    }
                }
                if ui.button("Clear view").clicked() {
                    self.bus.logs.clear();
                    self.bus.logs_err = None;
                }
                if let Some(host) = selected_host.clone()
                    && crate::theme::danger_button(ui, "Delete server logs").clicked()
                {
                    let key = host.key.clone();
                    let name = host.name.clone();
                    self.ask_confirm(
                        "Delete server logs",
                        format!(
                            "Delete all stored audit logs for '{name}'? This cannot be undone."
                        ),
                        move |app, _ctx| match app.store.delete_logs(Some(&key)) {
                            Ok(removed) => {
                                app.bus.logs.retain(|entry| entry.server_key != key);
                                app.set_notice(
                                    format!("Deleted {removed} log entry(ies) for {name}"),
                                    false,
                                );
                            }
                            Err(err) => app.set_notice(err.to_string(), true),
                        },
                    );
                }
                if crate::theme::danger_button(ui, "Delete all logs").clicked() {
                    self.ask_confirm(
                        "Delete all logs",
                        "Delete all stored audit logs across every server? This cannot be undone.",
                        move |app, _ctx| match app.store.delete_logs(None) {
                            Ok(removed) => {
                                app.bus.logs.clear();
                                app.set_notice(format!("Deleted {removed} log entry(ies)"), false);
                            }
                            Err(err) => app.set_notice(err.to_string(), true),
                        },
                    );
                }
            });
        });

        ui.add_space(8.0);
        crate::theme::card(ui, |ui| {
            crate::theme::section_label(ui, "Export logs");
            ui.horizontal_wrapped(|ui| {
                ui.label("Export path");
                let width = ui.available_width().clamp(180.0, 360.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.io.log_export_path)
                        .hint_text("remotepanel-logs.json")
                        .desired_width(width),
                );
                if crate::theme::primary_button(ui, "Export JSON").clicked() {
                    let path = self.input.io.log_export_path.trim().to_string();
                    if path.is_empty() {
                        self.set_notice("Enter an export file path.", true);
                    } else {
                        let entries = if !self.bus.logs.is_empty() {
                            Ok(self.bus.logs.clone())
                        } else {
                            self.store.recent_logs_all(10_000)
                        };
                        match entries.and_then(|list| {
                            let count = list.len();
                            export::export_logs(&path, &list).map(|()| count)
                        }) {
                            Ok(count) => {
                                self.set_notice(
                                    format!("Exported {count} log entry(ies) to {path}"),
                                    false,
                                );
                            }
                            Err(err) => self.set_notice(err.to_string(), true),
                        }
                    }
                }
            });
        });
        ui.add_space(8.0);

        if let Some(err) = &self.bus.logs_err {
            crate::theme::banner(
                ui,
                crate::theme::BannerKind::Danger,
                "Failed to load logs",
                err,
            );
            ui.add_space(8.0);
        }

        if self.bus.logs.is_empty() {
            crate::theme::empty_state(
                ui,
                crate::theme::Icon::Logs,
                "No audit entries loaded",
                "Load recent activity for all servers or for the selected server.",
                None,
            );
            return;
        }

        let host_names: std::collections::HashMap<&str, &str> = self
            .hosts
            .iter()
            .map(|h| (h.key.as_str(), h.name.as_str()))
            .collect();
        let query = self.input.io.log_filter.trim().to_ascii_lowercase();
        let filtered_logs: Vec<_> = self
            .bus
            .logs
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                if query.is_empty() {
                    return true;
                }
                let server_label = host_names
                    .get(entry.server_key.as_str())
                    .copied()
                    .unwrap_or(entry.server_key.as_str());
                server_label.to_ascii_lowercase().contains(&query)
                    || entry.command.to_ascii_lowercase().contains(&query)
                    || entry.response.to_ascii_lowercase().contains(&query)
            })
            .collect();

        crate::theme::card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                crate::theme::badge_icon(
                    ui,
                    crate::theme::Icon::Logs,
                    crate::theme::palette_for(ui).accent,
                );
                crate::theme::section_label(ui, "Audit entries");
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.io.log_filter)
                        .hint_text("Filter by server, command, or output…")
                        .desired_width(240.0),
                );
                if !self.input.io.log_filter.is_empty() && ui.button("Clear").clicked() {
                    self.input.io.log_filter.clear();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let count_text = if query.is_empty() {
                        format!("{} entries", self.bus.logs.len())
                    } else {
                        format!("{} of {} shown", filtered_logs.len(), self.bus.logs.len())
                    };
                    crate::theme::status_pill(ui, &count_text, crate::theme::palette_for(ui).muted);
                });
            });
            ui.separator();
            ui.add_space(6.0);
            if filtered_logs.is_empty() {
                ui.label(
                    egui::RichText::new("No log entries match your filter.")
                        .size(crate::theme::fs(ui, 12.0))
                        .weak(),
                );
                return;
            }
            egui::Grid::new("logs_grid")
                .striped(true)
                .num_columns(4)
                .spacing([18.0, 8.0])
                .show(ui, |ui| {
                    for header in ["DATE", "SERVER", "COMMAND", "OUTPUT"] {
                        ui.label(
                            egui::RichText::new(header)
                                .size(crate::theme::fs(ui, 10.0))
                                .strong()
                                .color(ui.visuals().weak_text_color()),
                        );
                    }
                    ui.end_row();
                    for (idx, entry) in filtered_logs {
                        let when = chrono_like(entry.date);
                        let server_label = host_names
                            .get(entry.server_key.as_str())
                            .copied()
                            .unwrap_or(entry.server_key.as_str());
                        ui.label(egui::RichText::new(when).size(crate::theme::fs(ui, 11.0)));
                        ui.label(
                            egui::RichText::new(server_label)
                                .size(crate::theme::fs(ui, 11.0))
                                .strong(),
                        );
                        ui.label(
                            egui::RichText::new(&entry.command)
                                .monospace()
                                .size(crate::theme::fs(ui, 10.5))
                                .weak(),
                        );
                        if entry.response.trim().is_empty() {
                            ui.label(
                                egui::RichText::new("—")
                                    .size(crate::theme::fs(ui, 10.5))
                                    .weak(),
                            );
                        } else {
                            egui::CollapsingHeader::new(
                                egui::RichText::new("View").size(crate::theme::fs(ui, 10.5)),
                            )
                            .id_salt(("log_resp", idx, entry.date))
                            .show(ui, |ui| {
                                egui::ScrollArea::vertical()
                                    .max_height(120.0)
                                    .show(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(&entry.response)
                                                .monospace()
                                                .size(crate::theme::fs(ui, 10.0))
                                                .weak(),
                                        );
                                    });
                            });
                        }
                        ui.end_row();
                    }
                });
        });
    }

    pub fn ui_settings(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context) {
        self.input.io.ensure_defaults();

        crate::theme::card(ui, |ui| {
            crate::theme::section_label(ui, "Appearance");
            ui.label(
                egui::RichText::new(
                    "Adjust application-wide text size (Small 14pt, Medium 16pt, Large 18pt) and theme without zooming icons or panels.",
                )
                .weak()
                .small(),
            );
            ui.add_space(8.0);
            egui::Grid::new("appearance_grid")
                .num_columns(2)
                .spacing([14.0, 10.0])
                .show(ui, |ui| {
                    ui.label("Font size");
                    ui.horizontal_wrapped(|ui| {
                        if crate::theme::font_size_selector(ui, &mut self.font_size, false) {
                            self.save_font_size();
                        }
                        ui.label(egui::RichText::new("Shortcuts: ⌘+  ⌘-  ⌘0").small().weak());
                    });
                    ui.end_row();
                    ui.label("Theme");
                    ui.horizontal(|ui| {
                        if crate::theme::tab(ui, self.dark, "Dark").clicked() {
                            self.dark = true;
                        }
                        if crate::theme::tab(ui, !self.dark, "Light").clicked() {
                            self.dark = false;
                        }
                    });
                    ui.end_row();
                });
        });

        ui.add_space(10.0);
        crate::theme::card(ui, |ui| {
            crate::theme::section_label(ui, "Import / Export");
            ui.label(
                egui::RichText::new("Portable .remotepanel bundles (JSON). Exports contain credentials and are saved with 0600 permissions.")
                    .weak()
                    .small(),
            );
            ui.add_space(6.0);
            let input_width = (ui.available_width() - 120.0).clamp(200.0, 420.0);
            egui::Grid::new("io_grid")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Export path");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.io.export_path)
                            .desired_width(input_width),
                    );
                    ui.end_row();
                    ui.label("Import path");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.io.import_path)
                            .desired_width(input_width),
                    );
                    ui.end_row();
                });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if crate::theme::primary_button(ui, "Export all").clicked() {
                    let path = self.input.io.export_path.clone();
                    let result = self
                        .store
                        .list_hosts()
                        .and_then(|hosts| export::save_bundle(&path, &hosts));
                    match result {
                        Ok(()) => self.set_notice(format!("Exported to {path}"), false),
                        Err(err) => self.set_notice(err.to_string(), true),
                    }
                }
                if ui.button("Import").clicked() {
                    let path = self.input.io.import_path.clone();
                    match export::load_bundle(&path) {
                        Ok(hosts) => {
                            let count = hosts.len();
                            match self.store.import_hosts(&hosts) {
                                Ok(()) => {
                                    self.reload_hosts();
                                    self.clear_results();
                                    self.set_notice(format!("Imported {count} server(s)"), false);
                                }
                                Err(err) => self.set_notice(err.to_string(), true),
                            }
                        }
                        Err(err) => self.set_notice(err.to_string(), true),
                    }
                }
            });
        });

        ui.add_space(10.0);
        crate::theme::card(ui, |ui| {
            crate::theme::section_label(ui, "remotepanel.conf for selected server");
            match self.current_host() {
                Some(host) => {
                    let text = export::render_remotepanel_conf_redacted(host);
                    crate::theme::subtle_card(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(240.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new(text).monospace().small());
                            });
                    });
                }
                None => {
                    ui.label(
                        egui::RichText::new(
                            "Select a server to preview its /etc/remotepanel.conf.",
                        )
                        .weak(),
                    );
                }
            }
        });

        ui.add_space(10.0);
        crate::theme::card(ui, |ui| {
            crate::theme::section_label(ui, "Application");
            ui.label(format!("Database: {}", self.db_path));
            ui.label(format!("Servers: {}", self.hosts.len()));
            ui.label(
                egui::RichText::new(
                    "Credentials are stored locally with owner-only permissions. Network access is only SSH and the scripts catalog.",
                )
                .weak()
                .small(),
            );
        });
    }
}

fn chrono_like(epoch: i64) -> String {
    chrono::DateTime::from_timestamp(epoch, 0)
        .map(|dt| dt.format("%Y-%m-%d %H:%M:%S UTC").to_string())
        .unwrap_or_else(|| "—".to_string())
}
