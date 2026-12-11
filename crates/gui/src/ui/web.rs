use eframe::egui;
use gopanel_core::service;
use gopanel_core::ssh::SshSession;

use crate::app::App;
use crate::theme;

impl App {
    pub fn ui_apache(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };

        ui.horizontal_wrapped(|ui| {
            if ui.button("List vhosts").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "apache.list", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::apache::list_vhosts(&mut session).await;
                    session.disconnect().await;
                    Ok(result?.join("\n"))
                });
            }
            if ui.button("Show").clicked() {
                let target = host.clone();
                let name = self.input.apache.name.trim().to_string();
                self.spawn_loaded(ctx, "apache", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::apache::read_vhost(&mut session, &name).await;
                    session.disconnect().await;
                    result
                });
            }
            if theme::primary_button(ui, "Save config").clicked() {
                let target = host.clone();
                let name = self.input.apache.name.trim().to_string();
                let content = self.input.apache.content.clone();
                self.ask_confirm(
                    "Overwrite configuration",
                    format!(
                        "Write {name}? The previous file is backed up and the config test runs before the change is accepted."
                    ),
                    move |app, ctx| {
                        app.spawn_text(ctx, "apache.write", async move {
                            let mut session = SshSession::connect(&target).await?;
                            let result = service::apache::write_vhost(&mut session, &name, &content)
                                .await;
                            session.disconnect().await;
                            result?;
                            Ok(format!("Saved {name}"))
                        });
                    },
                );
            }
            if ui.button("Enable").clicked() {
                let target = host.clone();
                let name = self.input.apache.name.trim().to_string();
                self.spawn_text(ctx, "apache.toggle", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::apache::enable_vhost(&mut session, &name).await;
                    session.disconnect().await;
                    result?;
                    Ok(format!("Enabled {name}"))
                });
            }
            if ui.button("Disable").clicked() {
                let target = host.clone();
                let name = self.input.apache.name.trim().to_string();
                self.spawn_text(ctx, "apache.toggle", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::apache::disable_vhost(&mut session, &name).await;
                    session.disconnect().await;
                    result?;
                    Ok(format!("Disabled {name}"))
                });
            }
            if ui.button("Restart Apache").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "apache.restart", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::apache::restart(&mut session).await;
                    session.disconnect().await;
                    result?;
                    Ok("Apache restarted".to_string())
                });
            }
        });

        ui.add_space(8.0);
        theme::card(ui, |ui| {
            theme::section_label(ui, "Virtual host editor");
            egui::Grid::new("apache_fields")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Vhost name");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.apache.name)
                            .hint_text("example.com")
                            .desired_width(320.0),
                    );
                    ui.end_row();
                });
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("Configuration")
                    .size(crate::theme::fs(ui, 11.0))
                    .weak(),
            );
            ui.add(
                egui::TextEdit::multiline(&mut self.input.apache.content)
                    .desired_rows(12)
                    .code_editor()
                    .desired_width(f32::INFINITY),
            );
        });

        ui.add_space(6.0);
        self.tag_output(ui, "apache.list");
        self.tag_output(ui, "apache.write");
        self.tag_output(ui, "apache.toggle");
        self.tag_output(ui, "apache.restart");
        self.tag_output(ui, "apache.read");
    }

    pub fn ui_nginx(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };

        ui.horizontal_wrapped(|ui| {
            if ui.button("List sites").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "nginx.list", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::nginx::list_vhosts(&mut session).await;
                    session.disconnect().await;
                    Ok(result?.join("\n"))
                });
            }
            if ui.button("Show").clicked() {
                let target = host.clone();
                let name = self.input.nginx.name.trim().to_string();
                self.spawn_loaded(ctx, "nginx", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::nginx::read_vhost(&mut session, &name).await;
                    session.disconnect().await;
                    result
                });
            }
            if theme::primary_button(ui, "Save config").clicked() {
                let target = host.clone();
                let name = self.input.nginx.name.trim().to_string();
                let content = self.input.nginx.content.clone();
                self.ask_confirm(
                    "Overwrite configuration",
                    format!(
                        "Write {name}? The previous file is backed up and the config test runs before the change is accepted."
                    ),
                    move |app, ctx| {
                        app.spawn_text(ctx, "nginx.write", async move {
                            let mut session = SshSession::connect(&target).await?;
                            let result = service::nginx::write_vhost(&mut session, &name, &content)
                                .await;
                            session.disconnect().await;
                            result?;
                            Ok(format!("Saved {name}"))
                        });
                    },
                );
            }
            if ui.button("Enable").clicked() {
                let target = host.clone();
                let name = self.input.nginx.name.trim().to_string();
                self.spawn_text(ctx, "nginx.toggle", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::nginx::enable_vhost(&mut session, &name).await;
                    session.disconnect().await;
                    result?;
                    Ok(format!("Enabled {name}"))
                });
            }
            if ui.button("Disable").clicked() {
                let target = host.clone();
                let name = self.input.nginx.name.trim().to_string();
                self.spawn_text(ctx, "nginx.toggle", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::nginx::disable_vhost(&mut session, &name).await;
                    session.disconnect().await;
                    result?;
                    Ok(format!("Disabled {name}"))
                });
            }
            if ui.button("Test config").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "nginx.test", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::nginx::test_config(&mut session).await;
                    session.disconnect().await;
                    result
                });
            }
            if ui.button("Restart Nginx").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "nginx.restart", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::nginx::restart(&mut session).await;
                    session.disconnect().await;
                    result?;
                    Ok("Nginx restarted".to_string())
                });
            }
        });

        ui.add_space(8.0);
        theme::card(ui, |ui| {
            theme::section_label(ui, "Server block editor");
            egui::Grid::new("nginx_fields")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Site name");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.nginx.name)
                            .hint_text("example.com")
                            .desired_width(320.0),
                    );
                    ui.end_row();
                });
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("Configuration")
                    .size(crate::theme::fs(ui, 11.0))
                    .weak(),
            );
            ui.add(
                egui::TextEdit::multiline(&mut self.input.nginx.content)
                    .desired_rows(12)
                    .code_editor()
                    .desired_width(f32::INFINITY),
            );
        });

        ui.add_space(6.0);
        self.tag_output(ui, "nginx.list");
        self.tag_output(ui, "nginx.write");
        self.tag_output(ui, "nginx.toggle");
        self.tag_output(ui, "nginx.test");
        self.tag_output(ui, "nginx.restart");
        self.tag_output(ui, "nginx.read");
    }
}
