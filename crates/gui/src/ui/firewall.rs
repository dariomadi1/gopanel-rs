use std::time::{Duration, Instant};

use eframe::egui;
use gopanel_core::service;
use gopanel_core::service::firewall::{Backend, Connection, FirewallSnapshot};
use gopanel_core::ssh::SshSession;

use crate::app::App;
use crate::theme::{self, Icon};

#[derive(Clone, Copy)]
enum FwAction {
    Allow,
    Deny,
    RemoveAllow,
    RemoveDeny,
    BlockLive,
    Unblock,
}

impl App {
    pub fn ui_firewall(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };

        let now = Instant::now();
        let due = self.firewall_for.as_deref() != Some(host.key.as_str())
            || self
                .firewall_last_refresh
                .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(2));
        if due && !self.bus.loading.contains("fw.snapshot") {
            self.firewall_for = Some(host.key.clone());
            self.spawn_firewall_snapshot(ctx, host.clone());
        }
        ctx.request_repaint_after(Duration::from_secs(1));

        let reload_host = host.clone();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !self.bus.loading.contains("fw.snapshot"),
                    egui::Button::new("Refresh now"),
                )
                .clicked()
            {
                self.firewall_for = None;
            }
            if ui.button("Reload firewall").clicked() {
                self.spawn_text(ctx, "fw.action", async move {
                    let mut session = SshSession::connect(&reload_host).await?;
                    let result = service::firewall::reload(&mut session).await;
                    session.disconnect().await;
                    result?;
                    Ok("Firewall reloaded".to_string())
                });
            }
            ui.label(
                egui::RichText::new(format!(
                    "Live sockets and interface traffic refresh every 2 seconds · {}",
                    host.name
                ))
                .size(crate::theme::fs(ui, 10.5))
                .weak(),
            );
        });

        if let Some(err) = &self.bus.firewall_err {
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(ui.visuals().error_fg_color.gamma_multiply(0.10))
                .stroke(egui::Stroke::new(
                    1.0,
                    ui.visuals().error_fg_color.gamma_multiply(0.4),
                ))
                .corner_radius(8)
                .inner_margin(10)
                .show(ui, |ui| {
                    ui.label(egui::RichText::new(err).size(crate::theme::fs(ui, 11.0)));
                    if ui.button("Retry").clicked() {
                        self.firewall_for = None;
                    }
                });
        }

        let Some(snapshot) = self.bus.firewall_snapshot.clone() else {
            if self.bus.loading.contains("fw.snapshot") {
                loading(ui, "Sampling connections and traffic");
            }
            return;
        };

        let (rx_rate, tx_rate) = self.firewall_history.last().copied().unwrap_or((0.0, 0.0));
        let established = snapshot
            .connections
            .iter()
            .filter(|connection| connection.state == "ESTAB")
            .count();
        let backend_label = snapshot
            .backend
            .map(Backend::label)
            .unwrap_or("Not detected");

        ui.add_space(10.0);
        let conn_count = snapshot.connections.len().to_string();
        let est_detail = format!("{established} established");
        let rules_val = format!("{}/{}", snapshot.allowed.len(), snapshot.denied.len());
        let traffic_val = format_rate(rx_rate + tx_rate);
        let traffic_detail = format!("RX {} · TX {}", format_rate(rx_rate), format_rate(tx_rate));
        let backend_detail = if snapshot.backend.is_some() {
            "Active"
        } else {
            "Unavailable"
        };
        if ui.available_width() >= 760.0 {
            ui.columns(4, |columns| {
                stat(
                    &mut columns[0],
                    Icon::Shield,
                    "Firewall backend",
                    backend_label,
                    backend_detail,
                    snapshot.backend.is_some(),
                );
                stat(
                    &mut columns[1],
                    Icon::List,
                    "Live connections",
                    &conn_count,
                    &est_detail,
                    true,
                );
                stat(
                    &mut columns[2],
                    Icon::Lock,
                    "Rules",
                    &rules_val,
                    "allowed / denied",
                    true,
                );
                stat(
                    &mut columns[3],
                    Icon::Bolt,
                    "Traffic now",
                    &traffic_val,
                    &traffic_detail,
                    true,
                );
            });
        } else {
            ui.columns(2, |columns| {
                stat(
                    &mut columns[0],
                    Icon::Shield,
                    "Firewall backend",
                    backend_label,
                    backend_detail,
                    snapshot.backend.is_some(),
                );
                stat(
                    &mut columns[1],
                    Icon::List,
                    "Live connections",
                    &conn_count,
                    &est_detail,
                    true,
                );
            });
            ui.add_space(8.0);
            ui.columns(2, |columns| {
                stat(
                    &mut columns[0],
                    Icon::Lock,
                    "Rules",
                    &rules_val,
                    "allowed / denied",
                    true,
                );
                stat(
                    &mut columns[1],
                    Icon::Bolt,
                    "Traffic now",
                    &traffic_val,
                    &traffic_detail,
                    true,
                );
            });
        }

        ui.add_space(10.0);
        traffic_chart(ui, &self.firewall_history, rx_rate, tx_rate);

        let mut action: Option<(FwAction, String)> = None;
        let filter = self.input.firewall.filter.clone();
        let show_loopback = self.input.firewall.show_loopback;
        let mut selected = self.input.firewall.selected.clone();
        if let Some(key) = &selected
            && !snapshot
                .connections
                .iter()
                .any(|connection| connection_key(connection) == *key)
        {
            selected = None;
        }
        let rows = filtered_connections(&snapshot, &filter, show_loopback);

        ui.add_space(10.0);
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                theme::section_label(ui, "Live connections");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(format!("{} shown", rows.len()))
                            .size(crate::theme::fs(ui, 10.0))
                            .weak(),
                    );
                });
            });
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.firewall.filter)
                        .hint_text("filter IP, port, process, state…")
                        .desired_width(280.0),
                );
                ui.checkbox(
                    &mut self.input.firewall.show_loopback,
                    egui::RichText::new("Show loopback").size(crate::theme::fs(ui, 10.5)),
                );
                ui.label(
                    egui::RichText::new(
                        "Select a row to inspect the full socket and block/unblock its peer.",
                    )
                    .size(crate::theme::fs(ui, 10.0))
                    .weak(),
                );
            });
            ui.add_space(6.0);
            if rows.is_empty() {
                ui.label(
                    egui::RichText::new("No matching live connections.")
                        .size(crate::theme::fs(ui, 11.0))
                        .weak(),
                );
            } else {
                egui::ScrollArea::both().max_height(470.0).show(ui, |ui| {
                    egui::Grid::new("live_connections_grid")
                        .striped(true)
                        .num_columns(6)
                        .spacing([14.0, 7.0])
                        .show(ui, |ui| {
                            for header in ["", "STATE", "PEER", "LOCAL", "PROCESS", "QUEUE / RULE"]
                            {
                                ui.label(
                                    egui::RichText::new(header)
                                        .size(crate::theme::fs(ui, 9.5))
                                        .strong()
                                        .color(ui.visuals().weak_text_color()),
                                );
                            }
                            ui.end_row();
                            for connection in &rows {
                                let key = connection_key(connection);
                                ui.radio_value(&mut selected, Some(key.clone()), "");
                                state_pill(ui, &connection.state);
                                let peer =
                                    format!("{}:{}", connection.peer_addr, connection.peer_port);
                                if ui
                                    .selectable_label(
                                        selected.as_deref() == Some(key.as_str()),
                                        egui::RichText::new(&peer)
                                            .monospace()
                                            .size(crate::theme::fs(ui, 10.0)),
                                    )
                                    .clicked()
                                {
                                    selected = Some(key);
                                }
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{}:{}",
                                        connection.local_addr, connection.local_port
                                    ))
                                    .monospace()
                                    .size(crate::theme::fs(ui, 10.0))
                                    .weak(),
                                );
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{}{}",
                                        if connection.process.is_empty() {
                                            "—".to_string()
                                        } else {
                                            connection.process.clone()
                                        },
                                        if connection.pid.is_empty() {
                                            String::new()
                                        } else {
                                            format!("/{}", connection.pid)
                                        }
                                    ))
                                    .size(crate::theme::fs(ui, 10.0)),
                                );
                                ui.vertical(|ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Q {}/{}",
                                            format_bytes(connection.recv_q),
                                            format_bytes(connection.send_q)
                                        ))
                                        .monospace()
                                        .size(crate::theme::fs(ui, 9.5))
                                        .weak(),
                                    );
                                    if is_denied(&snapshot, &connection.peer_addr) {
                                        theme::status_pill(
                                            ui,
                                            "Denied",
                                            ui.visuals().error_fg_color,
                                        );
                                    }
                                });
                                ui.end_row();
                            }
                        });
                });
            }
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(
                    "Blocking adds a deny rule and terminates current sockets for that IP. It can disconnect your own SSH session if you block your client IP.",
                )
                .size(crate::theme::fs(ui, 10.0))
                .weak(),
            );
        });
        self.input.firewall.selected = selected.clone();

        let selected_connection = selected.as_deref().and_then(|key| {
            snapshot
                .connections
                .iter()
                .find(|connection| connection_key(connection) == key)
                .cloned()
        });
        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section_label(ui, "Selected connection");
            match &selected_connection {
                None => {
                    ui.label(
                        egui::RichText::new(
                            "Select a connection above to see its protocol, addresses, process, queue, and firewall state.",
                        )
                        .size(crate::theme::fs(ui, 11.0))
                        .weak(),
                    );
                }
                Some(connection) => {
                    egui::Grid::new("selected_connection_grid")
                        .num_columns(2)
                        .spacing([24.0, 7.0])
                        .show(ui, |ui| {
                            detail(ui, "Protocol", &connection.proto);
                            detail(ui, "State", &connection.state);
                            detail(
                                ui,
                                "Local",
                                &format!("{}:{}", connection.local_addr, connection.local_port),
                            );
                            detail(
                                ui,
                                "Peer",
                                &format!("{}:{}", connection.peer_addr, connection.peer_port),
                            );
                            detail(
                                ui,
                                "Process",
                                if connection.process.is_empty() {
                                    "—"
                                } else {
                                    &connection.process
                                },
                            );
                            detail(
                                ui,
                                "PID",
                                if connection.pid.is_empty() {
                                    "—"
                                } else {
                                    &connection.pid
                                },
                            );
                            detail(
                                ui,
                                "Recv-Q / Send-Q",
                                &format!(
                                    "{} / {}",
                                    format_bytes(connection.recv_q),
                                    format_bytes(connection.send_q)
                                ),
                            );
                            let denied = is_denied(&snapshot, &connection.peer_addr);
                            detail(
                                ui,
                                "Firewall",
                                if denied {
                                    "Denied by a current rule"
                                } else {
                                    "No deny rule"
                                },
                            );
                        });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let peer = connection.peer_addr.clone();
                        let valid = service::is_ip(&peer)
                            && !is_loopback(&peer)
                            && peer != "0.0.0.0"
                            && peer != "::";
                        if is_denied(&snapshot, &peer) {
                            if ui
                                .add_enabled(
                                    valid,
                                    egui::Button::new("Unblock selected peer")
                                        .fill(ui.visuals().selection.bg_fill)
                                        .corner_radius(8),
                                )
                                .clicked()
                            {
                                action = Some((FwAction::Unblock, peer));
                            }
                        } else if theme::danger_button(ui, "Block selected peer").clicked() && valid
                        {
                            action = Some((FwAction::BlockLive, peer));
                        }
                        if ui.button("Clear selection").clicked() {
                            self.input.firewall.selected = None;
                        }
                        if !valid {
                            ui.label(
                                egui::RichText::new(
                                    "Loopback and wildcard addresses cannot be blocked here.",
                                )
                                .size(crate::theme::fs(ui, 10.0))
                                .weak(),
                            );
                        }
                    });
                }
            }
        });

        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section_label(ui, "Rules");
            ui.horizontal(|ui| {
                ui.label("IP / CIDR");
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.firewall.ip)
                        .hint_text("203.0.113.10")
                        .desired_width(210.0),
                );
                if ui.button("Allow").clicked() {
                    action = Some((FwAction::Allow, self.input.firewall.ip.clone()));
                }
                if ui.button("Deny").clicked() {
                    action = Some((FwAction::Deny, self.input.firewall.ip.clone()));
                }
                if ui.button("Remove allow").clicked() {
                    action = Some((FwAction::RemoveAllow, self.input.firewall.ip.clone()));
                }
                if ui.button("Remove deny").clicked() {
                    action = Some((FwAction::RemoveDeny, self.input.firewall.ip.clone()));
                }
            });
            ui.add_space(8.0);
            if ui.available_width() >= 560.0 {
                ui.columns(2, |columns| {
                    rule_list(
                        &mut columns[0],
                        "Allowed",
                        &snapshot.allowed,
                        &mut action,
                        FwAction::RemoveAllow,
                    );
                    rule_list(
                        &mut columns[1],
                        "Denied",
                        &snapshot.denied,
                        &mut action,
                        FwAction::Unblock,
                    );
                });
            } else {
                rule_list(
                    ui,
                    "Allowed",
                    &snapshot.allowed,
                    &mut action,
                    FwAction::RemoveAllow,
                );
                ui.add_space(8.0);
                rule_list(
                    ui,
                    "Denied",
                    &snapshot.denied,
                    &mut action,
                    FwAction::Unblock,
                );
            }
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(
                    "Remove allow/deny by address, or use Unblock on a denied rule. Deny actions can disconnect active clients.",
                )
                .size(crate::theme::fs(ui, 10.0))
                .weak(),
            );
        });

        if let Some((action, ip)) = action {
            let ip = ip.trim().to_string();
            let value = ip.clone();
            let target = host.clone();
            match action {
                FwAction::Allow => {
                    self.spawn_text(ctx, "fw.action", async move {
                        let mut session = SshSession::connect(&target).await?;
                        let result = service::firewall::allow(&mut session, &value).await;
                        session.disconnect().await;
                        result?;
                        Ok(format!("Allowed {value}"))
                    });
                }
                FwAction::Deny => self.ask_confirm(
                    "Deny address",
                    format!("Block {value} at the firewall? This can disconnect active clients."),
                    move |app, ctx| {
                        app.spawn_text(ctx, "fw.action", async move {
                            let mut session = SshSession::connect(&target).await?;
                            let result = service::firewall::deny(&mut session, &value).await;
                            session.disconnect().await;
                            result?;
                            Ok(format!("Denied {value}"))
                        });
                    },
                ),
                FwAction::RemoveAllow => self.ask_confirm(
                    "Remove allow rule",
                    format!("Remove the allow entry for {value}?"),
                    move |app, ctx| {
                        app.spawn_text(ctx, "fw.action", async move {
                            let mut session = SshSession::connect(&target).await?;
                            let result = service::firewall::remove_allow(&mut session, &value).await;
                            session.disconnect().await;
                            result?;
                            Ok(format!("Removed allow for {value}"))
                        });
                    },
                ),
                FwAction::RemoveDeny => self.ask_confirm(
                    "Remove deny rule",
                    format!("Unblock {value}? This may expose the host to that address."),
                    move |app, ctx| {
                        app.spawn_text(ctx, "fw.action", async move {
                            let mut session = SshSession::connect(&target).await?;
                            let result = service::firewall::remove_deny(&mut session, &value).await;
                            session.disconnect().await;
                            result?;
                            Ok(format!("Removed deny for {value}"))
                        });
                    },
                ),
                FwAction::BlockLive => self.ask_confirm(
                    "Block live connection",
                    format!(
                        "Block {value}, add a firewall deny rule, and terminate its active sockets? If this is your own client IP, your SSH session will drop."
                    ),
                    move |app, ctx| {
                        app.spawn_text(ctx, "fw.action", async move {
                            let mut session = SshSession::connect(&target).await?;
                            let result = service::firewall::block_live(&mut session, &value).await;
                            session.disconnect().await;
                            result
                        });
                    },
                ),
                FwAction::Unblock => self.ask_confirm(
                    "Unblock address",
                    format!("Remove the deny rule for {value} and allow new connections?"),
                    move |app, ctx| {
                        app.spawn_text(ctx, "fw.action", async move {
                            let mut session = SshSession::connect(&target).await?;
                            let result = service::firewall::remove_deny(&mut session, &value).await;
                            session.disconnect().await;
                            result?;
                            Ok(format!("Unblocked {value}"))
                        });
                    },
                ),
            }
        }

        self.tag_output(ui, "fw.action");
    }
}

fn connection_key(connection: &Connection) -> String {
    format!(
        "{}|{}:{}|{}:{}",
        connection.proto,
        connection.local_addr,
        connection.local_port,
        connection.peer_addr,
        connection.peer_port
    )
}

fn is_denied(snapshot: &FirewallSnapshot, ip: &str) -> bool {
    snapshot
        .denied
        .iter()
        .any(|rule| rule_ip(rule).as_deref() == Some(ip) || rule.contains(ip))
}

fn detail(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.label(
        egui::RichText::new(label)
            .size(crate::theme::fs(ui, 10.0))
            .weak(),
    );
    ui.label(
        egui::RichText::new(value)
            .size(crate::theme::fs(ui, 11.0))
            .strong(),
    );
    ui.end_row();
}

fn format_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1}M", bytes as f64 / 1024.0 / 1024.0)
    } else if bytes >= 1024 {
        format!("{:.1}K", bytes as f64 / 1024.0)
    } else {
        format!("{bytes}B")
    }
}

fn stat(ui: &mut egui::Ui, icon: Icon, label: &str, value: &str, detail: &str, ok: bool) {
    let p = theme::palette_for(ui);
    theme::card(ui, |ui| {
        ui.set_width(190.0);
        ui.horizontal(|ui| {
            theme::paint_icon(
                ui.painter(),
                egui::Rect::from_min_size(ui.cursor().min, egui::Vec2::splat(16.0)),
                icon,
                if ok { p.accent } else { p.warning },
            );
            ui.add_space(20.0);
            ui.label(
                egui::RichText::new(label)
                    .size(crate::theme::fs(ui, 9.5))
                    .color(p.muted),
            );
        });
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(value)
                .size(crate::theme::fs(ui, 20.0))
                .strong(),
        );
        ui.label(
            egui::RichText::new(detail)
                .size(crate::theme::fs(ui, 10.0))
                .weak(),
        );
    });
}

fn traffic_chart(ui: &mut egui::Ui, history: &[(f64, f64)], rx: f64, tx: f64) {
    let p = theme::palette_for(ui);
    theme::card(ui, |ui| {
        ui.horizontal(|ui| {
            theme::section_label(ui, "Traffic");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(format!("RX {}   TX {}", format_rate(rx), format_rate(tx)))
                        .size(crate::theme::fs(ui, 10.5))
                        .weak(),
                );
            });
        });
        let (rect, _) = ui.allocate_exact_size(
            egui::Vec2::new(ui.available_width(), 150.0),
            egui::Sense::hover(),
        );
        let painter = ui.painter();
        painter.rect_filled(rect, 8, p.panel2);
        let inner = rect.shrink2(egui::vec2(12.0, 12.0));
        for i in 0..=4 {
            let y = inner.top() + inner.height() * i as f32 / 4.0;
            painter.line_segment(
                [egui::pos2(inner.left(), y), egui::pos2(inner.right(), y)],
                egui::Stroke::new(1.0, p.border.gamma_multiply(0.5)),
            );
        }
        if history.len() < 2 {
            painter.text(
                inner.center(),
                egui::Align2::CENTER_CENTER,
                "Collecting traffic samples…",
                egui::FontId::proportional(crate::theme::fs(ui, 11.0)),
                p.muted,
            );
            return;
        }
        let max = history
            .iter()
            .flat_map(|(rx, tx)| [*rx, *tx])
            .fold(1.0_f64, f64::max);
        let points = |values: Vec<f64>| {
            values
                .iter()
                .enumerate()
                .map(|(index, value)| {
                    let x = inner.left()
                        + inner.width() * index as f32 / (history.len() - 1).max(1) as f32;
                    let y = inner.bottom() - inner.height() * (*value / max).clamp(0.0, 1.0) as f32;
                    egui::pos2(x, y)
                })
                .collect::<Vec<_>>()
        };
        let rx_points = points(history.iter().map(|(rx, _)| *rx).collect());
        let tx_points = points(history.iter().map(|(_, tx)| *tx).collect());
        let fill = |points: &[egui::Pos2], color: egui::Color32| {
            let mut polygon = points.to_vec();
            polygon.push(egui::pos2(inner.right(), inner.bottom()));
            polygon.push(egui::pos2(inner.left(), inner.bottom()));
            painter.add(egui::Shape::convex_polygon(
                polygon,
                color.gamma_multiply(0.16),
                egui::Stroke::NONE,
            ));
        };
        fill(&rx_points, p.accent);
        fill(&tx_points, p.warning);
        painter.add(egui::Shape::line(
            rx_points,
            egui::Stroke::new(1.8, p.accent),
        ));
        painter.add(egui::Shape::line(
            tx_points,
            egui::Stroke::new(1.8, p.warning),
        ));
        painter.text(
            inner.left_top(),
            egui::Align2::LEFT_TOP,
            format_rate(max),
            egui::FontId::proportional(crate::theme::fs(ui, 9.0)),
            p.muted,
        );
    });
}

fn filtered_connections(
    snapshot: &FirewallSnapshot,
    filter: &str,
    show_loopback: bool,
) -> Vec<Connection> {
    let filter = filter.trim().to_ascii_lowercase();
    snapshot
        .connections
        .iter()
        .filter(|connection| {
            if !show_loopback && is_loopback(&connection.peer_addr) {
                return false;
            }
            filter.is_empty()
                || connection.peer_addr.to_ascii_lowercase().contains(&filter)
                || connection.local_addr.to_ascii_lowercase().contains(&filter)
                || connection.peer_port.contains(&filter)
                || connection.process.to_ascii_lowercase().contains(&filter)
                || connection.state.to_ascii_lowercase().contains(&filter)
        })
        .cloned()
        .collect()
}

fn is_loopback(address: &str) -> bool {
    address == "::1" || address.starts_with("127.")
}

fn state_pill(ui: &mut egui::Ui, state: &str) {
    let p = theme::palette_for(ui);
    let color = match state {
        "ESTAB" => p.success,
        "LISTEN" | "UNCONN" => p.accent,
        "SYN-SENT" | "SYN-RECV" | "CLOSE-WAIT" => p.warning,
        "TIME-WAIT" | "FIN-WAIT-1" | "FIN-WAIT-2" | "LAST-ACK" => p.muted,
        _ => p.muted,
    };
    theme::status_pill(ui, state, color);
}

fn rule_list(
    ui: &mut egui::Ui,
    title: &str,
    rules: &[String],
    action: &mut Option<(FwAction, String)>,
    remove_action: FwAction,
) {
    ui.label(
        egui::RichText::new(format!("{title} ({})", rules.len()))
            .size(crate::theme::fs(ui, 10.5))
            .strong(),
    );
    if rules.is_empty() {
        ui.label(
            egui::RichText::new("None")
                .size(crate::theme::fs(ui, 10.0))
                .weak(),
        );
        return;
    }
    egui::ScrollArea::vertical()
        .id_salt(title)
        .max_height(170.0)
        .show(ui, |ui| {
            for rule in rules {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(rule)
                            .monospace()
                            .size(crate::theme::fs(ui, 9.5))
                            .weak(),
                    );
                    if let Some(ip) = rule_ip(rule) {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if matches!(remove_action, FwAction::Unblock)
                                && ui.small_button("Unblock").clicked()
                            {
                                *action = Some((FwAction::Unblock, ip.clone()));
                            } else if matches!(remove_action, FwAction::RemoveAllow)
                                && ui.small_button("Remove").clicked()
                            {
                                *action = Some((FwAction::RemoveAllow, ip.clone()));
                            }
                        });
                    }
                });
            }
        });
}

fn rule_ip(rule: &str) -> Option<String> {
    if service::is_ip_or_cidr(rule) {
        return Some(rule.to_string());
    }
    if let Some((_, rest)) = rule.split_once("source address=\"")
        && let Some((ip, _)) = rest.split_once('"')
        && service::is_ip_or_cidr(ip)
    {
        return Some(ip.to_string());
    }
    if let Some((_, rest)) = rule.split_once(" from ")
        && let Some(ip) = rest.split_whitespace().next()
        && service::is_ip_or_cidr(ip)
    {
        return Some(ip.to_string());
    }
    rule.split_whitespace()
        .find(|token| service::is_ip_or_cidr(token))
        .map(str::to_string)
}

fn format_rate(bytes_per_second: f64) -> String {
    if bytes_per_second >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} GB/s", bytes_per_second / 1024.0 / 1024.0 / 1024.0)
    } else if bytes_per_second >= 1024.0 * 1024.0 {
        format!("{:.1} MB/s", bytes_per_second / 1024.0 / 1024.0)
    } else if bytes_per_second >= 1024.0 {
        format!("{:.1} KB/s", bytes_per_second / 1024.0)
    } else {
        format!("{:.0} B/s", bytes_per_second)
    }
}

fn loading(ui: &mut egui::Ui, what: &str) {
    theme::card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(
                egui::RichText::new(format!("{what}…"))
                    .size(crate::theme::fs(ui, 11.0))
                    .weak(),
            );
        });
    });
}
