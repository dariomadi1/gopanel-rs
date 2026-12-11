use eframe::egui;
use gopanel_core::model::Site;
use gopanel_core::service::is_email;
use gopanel_core::service::site::{self, SiteKind, SitePlan, SslMode};

use crate::app::{App, Screen};
use crate::theme;

impl App {
    pub fn ui_site_wizard(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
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
                theme::card(ui, |ui| {
                    ui.label(egui::RichText::new("Could not inspect the web server").strong());
                    ui.label(
                        egui::RichText::new(err)
                            .size(crate::theme::fs(ui, 11.0))
                            .weak(),
                    );
                });
                return;
            }
            theme::card(ui, |ui| {
                theme::section_label(ui, "Web server required");
                ui.label(
                    egui::RichText::new(
                        "Install Apache or nginx before creating a website. The wizard uses the active web server to create the virtual host.",
                    )
                    .size(crate::theme::fs(ui, 11.5))
                    .weak(),
                );
                ui.add_space(8.0);
                if theme::primary_button(ui, "Open Web Server").clicked() {
                    self.screen = Screen::WebServer;
                }
            });
            return;
        }
        let Some(server) = web.active().cloned() else {
            return;
        };

        let mut step = self.input.site_wizard.step.min(4);
        let steps = ["Domain", "Directory", "Type", "SSL", "Review"];
        theme::card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (index, label) in steps.iter().enumerate() {
                    let selected = index == step;
                    if theme::tab(ui, selected, &format!("{}. {label}", index + 1)).clicked()
                        && index < step
                    {
                        step = index;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    theme::status_pill(
                        ui,
                        &format!("{} · {}", server.kind.label(), server.version),
                        ui.visuals().widgets.active.bg_stroke.color,
                    );
                });
            });
        });
        ui.add_space(10.0);

        match step {
            0 => {
                theme::card(ui, |ui| {
                    theme::section_label(ui, "Step 1 · Domain");
                    ui.label(
                        egui::RichText::new(
                            "Enter the domain that will point at this server. The wizard creates an HTTP virtual host for it. Point the domain's DNS A/AAAA record at this server first.",
                        )
                        .size(crate::theme::fs(ui, 11.5))
                        .weak(),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label("Domain");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.input.site_wizard.domain)
                                .hint_text("example.com")
                                .desired_width(360.0),
                        );
                    });
                    let domain = self.input.site_wizard.domain.trim();
                    if !domain.is_empty() {
                        match site::validate_domain(domain) {
                            Ok(domain) => ui.label(
                                egui::RichText::new(format!("Will create http://{domain}"))
                                    .size(crate::theme::fs(ui, 10.5))
                                    .weak(),
                            ),
                            Err(err) => {
                                ui.colored_label(ui.visuals().error_fg_color, err.to_string())
                            }
                        };
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let valid = site::validate_domain(&self.input.site_wizard.domain).is_ok();
                    let next = theme::primary_button_enabled(ui, valid, "Next: Directory");
                    if next.clicked() {
                        let domain = site::validate_domain(&self.input.site_wizard.domain)
                            .expect("validated domain");
                        self.input.site_wizard.domain = domain.clone();
                        let prev_auto = if self.input.site_wizard.auto_dir_domain.is_empty() {
                            String::new()
                        } else {
                            format!("/var/www/{}", self.input.site_wizard.auto_dir_domain)
                        };
                        let cur_dir = self.input.site_wizard.directory.trim();
                        if cur_dir.is_empty() || cur_dir == prev_auto {
                            self.input.site_wizard.directory = format!("/var/www/{domain}");
                            self.input.site_wizard.auto_dir_domain = domain;
                        }
                        step = 1;
                    }
                });
            }
            1 => {
                theme::card(ui, |ui| {
                    theme::section_label(ui, "Step 2 · Directory");
                    ui.label(
                        egui::RichText::new(
                            "Choose the document root. It is created if missing; an existing index file is never overwritten.",
                        )
                        .size(crate::theme::fs(ui, 11.5))
                        .weak(),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label("Directory");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.input.site_wizard.directory)
                                .hint_text("/var/www/example.com")
                                .desired_width(420.0),
                        );
                    });
                    match site::validate_directory(&self.input.site_wizard.directory) {
                        Ok(_) => {
                            ui.label(
                                egui::RichText::new(
                                    "Allowed roots: /var/www, /srv, /home, /opt. Existing files are kept.",
                                )
                                .size(crate::theme::fs(ui, 10.5))
                                .weak(),
                            );
                        }
                        Err(err) => {
                            ui.colored_label(ui.visuals().error_fg_color, err.to_string());
                        }
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Back").clicked() {
                        step = 0;
                    }
                    let valid = site::validate_directory(&self.input.site_wizard.directory).is_ok();
                    if theme::primary_button_enabled(ui, valid, "Next: Site type").clicked() {
                        step = 2;
                    }
                });
            }
            2 => {
                theme::card(ui, |ui| {
                    theme::section_label(ui, "Step 3 · Site type");
                    ui.label(
                        egui::RichText::new(
                            "The wizard scaffolds the matching environment and configures the vhost.",
                        )
                        .size(crate::theme::fs(ui, 11.5))
                        .weak(),
                    );
                    ui.add_space(8.0);
                    kind_choice(
                        ui,
                        &mut self.input.site_wizard.kind,
                        SiteKind::Static,
                        "Static HTML",
                        "Serves index.html and static assets directly from the document root.",
                    );
                    kind_choice(
                        ui,
                        &mut self.input.site_wizard.kind,
                        SiteKind::Php,
                        "PHP",
                        "Serves index.php through PHP-FPM (nginx) or mod_php (Apache).",
                    );
                    kind_choice(
                        ui,
                        &mut self.input.site_wizard.kind,
                        SiteKind::Node,
                        "Node.js / npm",
                        "Creates a small Node app, runs npm install, and adds a systemd service plus reverse proxy.",
                    );

                    match self.input.site_wizard.kind {
                        SiteKind::Php => {
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                ui.label("PHP version");
                                ui.add(
                                    egui::TextEdit::singleline(
                                        &mut self.input.site_wizard.php_version,
                                    )
                                    .hint_text("auto — newest installed")
                                    .desired_width(180.0),
                                );
                            });
                            ui.label(
                                egui::RichText::new(
                                    "PHP must already be installed. nginx also needs PHP-FPM; Apache needs mod_php.",
                                )
                                .size(crate::theme::fs(ui, 10.5))
                                .weak(),
                            );
                        }
                        SiteKind::Node => {
                            ui.add_space(8.0);
                            ui.horizontal(|ui| {
                                ui.label("Node port");
                                ui.add(
                                    egui::TextEdit::singleline(
                                        &mut self.input.site_wizard.node_port,
                                    )
                                    .desired_width(100.0),
                                );
                            });
                            ui.label(
                                egui::RichText::new(
                                    "Node listens on 127.0.0.1 only; the web server proxies public traffic to it.",
                                )
                                .size(crate::theme::fs(ui, 10.5))
                                .weak(),
                            );
                        }
                        SiteKind::Static => {}
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Back").clicked() {
                        step = 1;
                    }
                    let port_ok = self.input.site_wizard.kind != SiteKind::Node
                        || self
                            .input
                            .site_wizard
                            .node_port
                            .trim()
                            .parse::<u16>()
                            .is_ok_and(|port| port > 0);
                    if theme::primary_button_enabled(ui, port_ok, "Next: SSL").clicked() {
                        step = 3;
                    }
                });
            }
            3 => {
                theme::card(ui, |ui| {
                    theme::section_label(ui, "Step 4 · SSL");
                    ui.label(
                        egui::RichText::new(
                            "Choose how HTTPS should be secured. The site is created over HTTP first, then the certificate and HTTPS vhost are added.",
                        )
                        .size(crate::theme::fs(ui, 11.5))
                        .weak(),
                    );
                    ui.add_space(8.0);
                    ssl_choice(
                        ui,
                        &mut self.input.site_wizard.ssl,
                        SslMode::SelfSigned,
                        "Self-signed certificate",
                        "Generated immediately on the server. Browsers will show a warning until the certificate is trusted. No public DNS requirement.",
                    );
                    ssl_choice(
                        ui,
                        &mut self.input.site_wizard.ssl,
                        SslMode::LetsEncrypt,
                        "Let's Encrypt",
                        "Free, browser-trusted certificate via certbot, with automatic renewal. Requires a public domain, ports 80/443, and an email address.",
                    );
                    if self.input.site_wizard.ssl == SslMode::LetsEncrypt {
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label("Email");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.input.site_wizard.email)
                                    .hint_text("admin@example.com")
                                    .desired_width(320.0),
                            );
                        });
                        if !self.input.site_wizard.email.trim().is_empty()
                            && !is_email(self.input.site_wizard.email.trim())
                        {
                            ui.colored_label(
                                ui.visuals().error_fg_color,
                                "Enter a valid email address for Let's Encrypt expiry notices.",
                            );
                        }
                        ui.label(
                            egui::RichText::new(
                                "Let's Encrypt certificates are valid for 90 days; certbot's timer renews them automatically.",
                            )
                            .size(crate::theme::fs(ui, 10.5))
                            .weak(),
                        );
                    }
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Back").clicked() {
                        step = 2;
                    }
                    let ssl_ok = self.input.site_wizard.ssl == SslMode::SelfSigned
                        || is_email(self.input.site_wizard.email.trim());
                    if theme::primary_button_enabled(ui, ssl_ok, "Next: Review").clicked() {
                        step = 4;
                    }
                });
            }
            _ => {
                let port = self
                    .input
                    .site_wizard
                    .node_port
                    .trim()
                    .parse::<u16>()
                    .unwrap_or(3000);
                theme::card(ui, |ui| {
                    theme::section_label(ui, "Step 5 · Review");
                    egui::Grid::new("site_review_grid")
                        .num_columns(2)
                        .spacing([28.0, 8.0])
                        .show(ui, |ui| {
                            review_row(ui, "Domain", &self.input.site_wizard.domain);
                            review_row(ui, "Directory", &self.input.site_wizard.directory);
                            review_row(ui, "Type", self.input.site_wizard.kind.label());
                            review_row(ui, "SSL", self.input.site_wizard.ssl.label());
                            if self.input.site_wizard.ssl == SslMode::LetsEncrypt {
                                review_row(ui, "ACME email", &self.input.site_wizard.email);
                            }
                            review_row(
                                ui,
                                "Web server",
                                &format!("{} {}", server.kind.label(), server.version),
                            );
                            if self.input.site_wizard.kind == SiteKind::Php {
                                review_row(
                                    ui,
                                    "PHP version",
                                    if self.input.site_wizard.php_version.trim().is_empty() {
                                        "auto (newest installed)"
                                    } else {
                                        &self.input.site_wizard.php_version
                                    },
                                );
                            }
                            if self.input.site_wizard.kind == SiteKind::Node {
                                review_row(ui, "Node port", &port.to_string());
                            }
                        });
                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new(
                            "This creates HTTP and HTTPS virtual hosts. Self-signed certificates trigger a browser warning; Let's Encrypt requires public DNS and ports 80/443. Existing index files are preserved.",
                        )
                        .size(crate::theme::fs(ui, 10.5))
                        .weak(),
                    );
                });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Back").clicked() {
                        step = 3;
                    }
                    let ssl_ready = self.input.site_wizard.ssl == SslMode::SelfSigned
                        || is_email(self.input.site_wizard.email.trim());
                    let ready = site::validate_domain(&self.input.site_wizard.domain).is_ok()
                        && site::validate_directory(&self.input.site_wizard.directory).is_ok()
                        && ssl_ready
                        && !self.bus.loading.contains("site.create");
                    if theme::primary_button_enabled(ui, ready, "Create Website").clicked() {
                        let plan = SitePlan {
                            domain: self.input.site_wizard.domain.clone(),
                            directory: self.input.site_wizard.directory.clone(),
                            kind: self.input.site_wizard.kind,
                            php_version: self.input.site_wizard.php_version.clone(),
                            node_port: port,
                            ssl: self.input.site_wizard.ssl,
                            email: self.input.site_wizard.email.clone(),
                        };
                        let now = chrono::Utc::now().timestamp();
                        let key = Site::key(&host.key, &plan.domain);
                        let created = self
                            .store
                            .get_site(&key)
                            .ok()
                            .flatten()
                            .map(|site| site.created_at)
                            .unwrap_or(now);
                        let site = Site {
                            key,
                            host_key: host.key.clone(),
                            domain: plan.domain.clone(),
                            directory: plan.directory.clone(),
                            kind: plan.kind.id().to_string(),
                            web_server: match server.kind {
                                gopanel_core::service::webserver::WebServerKind::Apache => {
                                    "apache".to_string()
                                }
                                gopanel_core::service::webserver::WebServerKind::Nginx => {
                                    "nginx".to_string()
                                }
                            },
                            ssl_mode: plan.ssl.id().to_string(),
                            email: plan.email.clone(),
                            php_version: plan.php_version.clone(),
                            node_port: plan.node_port,
                            created_at: created,
                            updated_at: now,
                        };
                        self.spawn_site_create(ctx, host.clone(), site, plan);
                    }
                    if self.bus.loading.contains("site.create") {
                        ui.spinner();
                    }
                });
            }
        }
        self.input.site_wizard.step = step;

        ui.add_space(10.0);
        self.tag_output(ui, "site.create");
    }
}

fn kind_choice(
    ui: &mut egui::Ui,
    value: &mut SiteKind,
    kind: SiteKind,
    title: &str,
    description: &str,
) {
    let selected = *value == kind;
    let p = theme::palette_for(ui);
    let resp = egui::Frame::new()
        .fill(if selected {
            p.accent_dim.gamma_multiply(0.45)
        } else {
            p.panel2
        })
        .stroke(egui::Stroke::new(
            1.0,
            if selected { p.accent } else { p.border },
        ))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.radio_value(value, kind, "");
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(title)
                            .size(crate::theme::fs(ui, 12.5))
                            .strong(),
                    );
                    ui.label(
                        egui::RichText::new(description)
                            .size(crate::theme::fs(ui, 10.5))
                            .weak(),
                    );
                });
            });
        })
        .response
        .interact(egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        *value = kind;
    }
    ui.add_space(4.0);
}

fn ssl_choice(
    ui: &mut egui::Ui,
    value: &mut SslMode,
    mode: SslMode,
    title: &str,
    description: &str,
) {
    let selected = *value == mode;
    let p = theme::palette_for(ui);
    let resp = egui::Frame::new()
        .fill(if selected {
            p.accent_dim.gamma_multiply(0.45)
        } else {
            p.panel2
        })
        .stroke(egui::Stroke::new(
            1.0,
            if selected { p.accent } else { p.border },
        ))
        .corner_radius(egui::CornerRadius::same(8))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.radio_value(value, mode, "");
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(title)
                            .size(crate::theme::fs(ui, 12.5))
                            .strong(),
                    );
                    ui.label(
                        egui::RichText::new(description)
                            .size(crate::theme::fs(ui, 10.5))
                            .weak(),
                    );
                });
            });
        })
        .response
        .interact(egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        *value = mode;
    }
    ui.add_space(4.0);
}

fn review_row(ui: &mut egui::Ui, label: &str, value: &str) {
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
