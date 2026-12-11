use eframe::egui;
use gopanel_core::service;
use gopanel_core::service::scripts::{ScriptsClient, Submission};
use gopanel_core::ssh::SshSession;

use crate::app::App;
use crate::inputs::BackupTarget;
use crate::theme;

impl App {
    pub fn ui_docker(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };

        ui.horizontal_wrapped(|ui| {
            if ui.button("Refresh containers").clicked() {
                let target = host.clone();
                self.spawn_docker(ctx, async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::docker::list_containers(&mut session).await;
                    session.disconnect().await;
                    result
                });
            }
            if ui.button("List images").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "docker.images", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::docker::list_images(&mut session).await;
                    session.disconnect().await;
                    Ok(result?.join("\n"))
                });
            }
        });

        if let Some(err) = &self.bus.docker_err {
            ui.colored_label(ui.visuals().error_fg_color, err);
        }

        let containers = self.bus.docker.clone();
        ui.add_space(8.0);
        if self.bus.loading.contains("docker.list") {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    egui::RichText::new("Loading containers…")
                        .size(crate::theme::fs(ui, 11.0))
                        .weak(),
                );
            });
        } else if containers.is_empty() {
            theme::empty_state(
                ui,
                theme::Icon::Box,
                "No containers loaded",
                "Click Refresh containers to query Docker on this server.",
                None,
            );
        } else {
            theme::card(ui, |ui| {
                theme::section_label(ui, "Containers");
                egui::Grid::new("docker_grid")
                    .striped(true)
                    .num_columns(4)
                    .spacing([16.0, 8.0])
                    .show(ui, |ui| {
                        let muted = theme::palette_for(ui).muted;
                        for header in ["NAME", "IMAGE", "STATUS", "ACTIONS"] {
                            ui.label(
                                egui::RichText::new(header)
                                    .size(crate::theme::fs(ui, 10.0))
                                    .strong()
                                    .color(muted),
                            );
                        }
                        ui.end_row();
                        for container in containers {
                            ui.label(egui::RichText::new(&container.name).strong());
                            ui.label(
                                egui::RichText::new(&container.image)
                                    .monospace()
                                    .size(crate::theme::fs(ui, 11.0)),
                            );
                            ui.label(
                                egui::RichText::new(&container.status)
                                    .size(crate::theme::fs(ui, 11.0))
                                    .weak(),
                            );
                            ui.horizontal(|ui| {
                                let name = container.name.clone();
                                if ui.small_button("Start").clicked() {
                                    let target = host.clone();
                                    let name = name.clone();
                                    self.spawn_text(ctx, "docker.action", async move {
                                        let mut session = SshSession::connect(&target).await?;
                                        let result =
                                            service::docker::start(&mut session, &name).await;
                                        session.disconnect().await;
                                        result?;
                                        Ok(format!("Started {name}"))
                                    });
                                }
                                if ui.small_button("Stop").clicked() {
                                    let target = host.clone();
                                    let name = name.clone();
                                    self.spawn_text(ctx, "docker.action", async move {
                                        let mut session = SshSession::connect(&target).await?;
                                        let result =
                                            service::docker::stop(&mut session, &name).await;
                                        session.disconnect().await;
                                        result?;
                                        Ok(format!("Stopped {name}"))
                                    });
                                }
                                if ui.small_button("Restart").clicked() {
                                    let target = host.clone();
                                    let name = name.clone();
                                    self.spawn_text(ctx, "docker.action", async move {
                                        let mut session = SshSession::connect(&target).await?;
                                        let result =
                                            service::docker::restart(&mut session, &name).await;
                                        session.disconnect().await;
                                        result?;
                                        Ok(format!("Restarted {name}"))
                                    });
                                }
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("Remove")
                                                .size(crate::theme::fs(ui, 11.0))
                                                .color(theme::palette_for(ui).danger),
                                        )
                                        .fill(theme::palette_for(ui).danger.gamma_multiply(0.10)),
                                    )
                                    .clicked()
                                {
                                    let target = host.clone();
                                    let name = name.clone();
                                    self.ask_confirm(
                                        "Remove container",
                                        format!(
                                            "Remove container '{name}'? This cannot be undone."
                                        ),
                                        move |app, ctx| {
                                            app.spawn_text(ctx, "docker.action", async move {
                                                let mut session =
                                                    SshSession::connect(&target).await?;
                                                let result =
                                                    service::docker::remove(&mut session, &name)
                                                        .await;
                                                session.disconnect().await;
                                                result?;
                                                Ok(format!("Removed {name}"))
                                            });
                                        },
                                    );
                                }
                            });
                            ui.end_row();
                        }
                    });
            });
        }

        self.tag_output(ui, "docker.images");
        self.tag_output(ui, "docker.action");
    }

    pub fn ui_backups(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };

        ui.horizontal(|ui| {
            ui.label("Destination");
            ui.selectable_value(&mut self.input.backup.target, BackupTarget::Local, "Local");
            ui.selectable_value(&mut self.input.backup.target, BackupTarget::Ftp, "FTP");
            ui.selectable_value(&mut self.input.backup.target, BackupTarget::S3, "S3");
        });

        egui::Grid::new("backup_grid")
            .num_columns(2)
            .spacing([10.0, 6.0])
            .show(ui, |ui| {
                ui.label("Name");
                ui.text_edit_singleline(&mut self.input.backup.name);
                ui.end_row();
                ui.label("Paths (comma separated)");
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.backup.paths).desired_width(420.0),
                );
                ui.end_row();
                ui.label("Cron schedule");
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.backup.schedule)
                        .hint_text("0 3 * * *"),
                );
                ui.end_row();

                match self.input.backup.target {
                    BackupTarget::Local => {
                        ui.label("Local directory");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.input.backup.local_path)
                                .desired_width(360.0),
                        );
                        ui.end_row();
                    }
                    BackupTarget::Ftp => {
                        ui.label("FTP host");
                        ui.text_edit_singleline(&mut self.input.backup.ftp_host);
                        ui.end_row();
                        ui.label("FTP port");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.input.backup.ftp_port)
                                .desired_width(90.0),
                        );
                        ui.end_row();
                        ui.label("FTP user");
                        ui.text_edit_singleline(&mut self.input.backup.ftp_user);
                        ui.end_row();
                        ui.label("FTP password");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.input.backup.ftp_password)
                                .password(true),
                        );
                        ui.end_row();
                        ui.label("FTP directory");
                        ui.text_edit_singleline(&mut self.input.backup.ftp_dir);
                        ui.end_row();
                    }
                    BackupTarget::S3 => {
                        ui.label("Bucket");
                        ui.text_edit_singleline(&mut self.input.backup.s3_bucket);
                        ui.end_row();
                        ui.label("Region");
                        ui.text_edit_singleline(&mut self.input.backup.region);
                        ui.end_row();
                        ui.label("Access key");
                        ui.text_edit_singleline(&mut self.input.backup.access_key);
                        ui.end_row();
                        ui.label("Secret key");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.input.backup.secret_key)
                                .password(true),
                        );
                        ui.end_row();
                    }
                }
            });

        ui.horizontal(|ui| {
            if theme::primary_button(ui, "Run backup now").clicked() {
                match self.input.backup.destination() {
                    Ok(dest) => {
                        let target = host.clone();
                        let name = self.input.backup.name.clone();
                        let paths = self.input.backup.path_list();
                        let described = dest.describe();
                        self.spawn_text(ctx, "backup.run", async move {
                            let mut session = SshSession::connect(&target).await?;
                            let result =
                                service::backup::run(&mut session, &name, &paths, &dest).await;
                            session.disconnect().await;
                            Ok(format!("Stored {} at {}", described, result?))
                        });
                    }
                    Err(err) => self.set_notice(err, true),
                }
            }
            if ui.button("Install schedule").clicked() {
                match self.input.backup.destination() {
                    Ok(dest) => {
                        let target = host.clone();
                        let name = self.input.backup.name.clone();
                        let paths = self.input.backup.path_list();
                        let schedule = self.input.backup.schedule.clone();
                        let described = dest.describe();
                        self.spawn_text(ctx, "backup.schedule", async move {
                            let mut session = SshSession::connect(&target).await?;
                            let result = service::backup::schedule(
                                &mut session,
                                &name,
                                &schedule,
                                &paths,
                                &dest,
                            )
                            .await;
                            session.disconnect().await;
                            Ok(format!(
                                "Installed {} ({}) -> {}",
                                result?, schedule, described
                            ))
                        });
                    }
                    Err(err) => self.set_notice(err, true),
                }
            }
        });

        ui.add_space(10.0);
        ui.collapsing("Local backup maintenance", |ui| {
            ui.horizontal(|ui| {
                ui.label("Directory");
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.backup.local_path)
                        .desired_width(360.0),
                );
                ui.label("Keep newest");
                ui.add(egui::TextEdit::singleline(&mut self.input.backup.keep).desired_width(60.0));
            });
            ui.horizontal(|ui| {
                if ui.button("List archives").clicked() {
                    let target = host.clone();
                    let dir = self.input.backup.local_path.clone();
                    self.spawn_text(ctx, "backup.list", async move {
                        let mut session = SshSession::connect(&target).await?;
                        let result = service::backup::list_local(&mut session, &dir).await;
                        session.disconnect().await;
                        let files = result?;
                        if files.is_empty() {
                            Ok(format!("No local backups in {dir}."))
                        } else {
                            Ok(files.join("\n"))
                        }
                    });
                }
                if ui.button("Prune old").clicked() {
                    let target = host.clone();
                    let dir = self.input.backup.local_path.clone();
                    let keep = self
                        .input
                        .backup
                        .keep
                        .trim()
                        .parse::<usize>()
                        .unwrap_or(7)
                        .max(1);
                    self.ask_confirm(
                        "Prune local backups",
                        format!("Delete all but the newest {keep} backup(s) in {dir}?"),
                        move |app, ctx| {
                            app.spawn_text(ctx, "backup.prune", async move {
                                let mut session = SshSession::connect(&target).await?;
                                let result =
                                    service::backup::prune_local(&mut session, &dir, keep).await;
                                session.disconnect().await;
                                let removed = result?;
                                Ok(format!("Removed {removed} old backup(s) from {dir}."))
                            });
                        },
                    );
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Archive");
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.backup.restore_archive)
                        .hint_text("/var/backups/site-20260101-030000.tar.gz")
                        .desired_width(360.0),
                );
                ui.label("Restore to");
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.backup.restore_target)
                        .desired_width(120.0),
                );
            });
            if ui.button("Restore archive").clicked() {
                let target = host.clone();
                let archive = self.input.backup.restore_archive.clone();
                let restore_to = self.input.backup.restore_target.clone();
                self.ask_confirm(
                    "Restore backup",
                    format!(
                        "Extract {archive} into {restore_to}? Existing files will be overwritten."
                    ),
                    move |app, ctx| {
                        app.spawn_text(ctx, "backup.restore", async move {
                            let mut session = SshSession::connect(&target).await?;
                            let result =
                                service::backup::restore_local(&mut session, &archive, &restore_to)
                                    .await;
                            session.disconnect().await;
                            result?;
                            Ok(format!("Restored {archive} into {restore_to}"))
                        });
                    },
                );
            }
            self.tag_output(ui, "backup.restore");
            self.tag_output(ui, "backup.list");
            self.tag_output(ui, "backup.prune");
        });

        self.tag_output(ui, "backup.run");
        self.tag_output(ui, "backup.schedule");
    }

    pub fn ui_scripts(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let base = self.input.scripts.base.trim().to_string();
        let client = if base.is_empty() {
            ScriptsClient::new()
        } else {
            ScriptsClient::with_base(base)
        };
        ui.label(
            egui::RichText::new(if client.base().is_empty() {
                "Catalog source: not configured".to_string()
            } else {
                format!("Catalog source: {}", client.base())
            })
            .weak()
            .small(),
        );

        ui.horizontal(|ui| {
            ui.label("Base (URL or local file)");
            ui.add(
                egui::TextEdit::singleline(&mut self.input.scripts.base)
                    .hint_text("https://mirror.example/catalog.json or ./catalog.json")
                    .desired_width(420.0),
            );
            if ui.button("Refresh").clicked() {
                let client = client.clone();
                self.spawn_scripts(ctx, async move { client.list().await });
            }
        });

        if let Some(err) = &self.bus.scripts_err {
            ui.colored_label(ui.visuals().error_fg_color, err);
        }

        let deploy_path = self.input.scripts.deploy_path.clone();
        let deploy_run = self.input.scripts.deploy_run;
        let host = self.current_host().cloned();
        let scripts = self.bus.scripts.clone();
        if !scripts.is_empty() {
            egui::Grid::new("scripts_grid")
                .striped(true)
                .num_columns(4)
                .spacing([16.0, 8.0])
                .show(ui, |ui| {
                    ui.strong("Script");
                    ui.strong("ID");
                    ui.strong("Votes");
                    ui.strong("Actions");
                    ui.end_row();
                    for script in scripts {
                        ui.label(&script.title);
                        ui.label(&script.public_id);
                        ui.label(format!("+{} / -{}", script.thumbs_ups, script.thumbs_downs));
                        ui.horizontal(|ui| {
                            let can_deploy = host.is_some();
                            if ui
                                .add_enabled(can_deploy, egui::Button::new("Deploy").small())
                                .clicked()
                                && let Some(target) = host.clone()
                            {
                                let script = script.clone();
                                let path = deploy_path.clone();
                                let client = client.clone();
                                self.spawn_text(ctx, "scripts.action", async move {
                                    let mut session = SshSession::connect(&target).await?;
                                    let result = service::scripts::deploy(
                                        &mut session,
                                        &script,
                                        &path,
                                        deploy_run,
                                    )
                                    .await;
                                    session.disconnect().await;
                                    result?;
                                    let _ = client.update_downloads(&script.public_id).await;
                                    Ok(format!("Deployed '{}' to {}", script.title, path))
                                });
                            }
                            if ui.small_button("Up").clicked() {
                                let client = client.clone();
                                let id = script.public_id.clone();
                                self.spawn_text(ctx, "scripts.action", async move {
                                    let value = client.thumbs(&id, true).await?;
                                    Ok(value.to_string())
                                });
                            }
                            if ui.small_button("Down").clicked() {
                                let client = client.clone();
                                let id = script.public_id.clone();
                                self.spawn_text(ctx, "scripts.action", async move {
                                    let value = client.thumbs(&id, false).await?;
                                    Ok(value.to_string())
                                });
                            }
                        });
                        ui.end_row();
                    }
                });
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Deploy path");
            ui.add(
                egui::TextEdit::singleline(&mut self.input.scripts.deploy_path)
                    .desired_width(320.0),
            );
            ui.checkbox(&mut self.input.scripts.deploy_run, "Run after copy");
        });
        ui.horizontal(|ui| {
            ui.label("Vote by ID");
            ui.add(
                egui::TextEdit::singleline(&mut self.input.scripts.thumbs_id)
                    .hint_text("public_id")
                    .desired_width(220.0),
            );
            if ui.button("Up").clicked() {
                let client = client.clone();
                let id = self.input.scripts.thumbs_id.trim().to_string();
                self.spawn_text(ctx, "scripts.action", async move {
                    let value = client.thumbs(&id, true).await?;
                    Ok(value.to_string())
                });
            }
            if ui.button("Down").clicked() {
                let client = client.clone();
                let id = self.input.scripts.thumbs_id.trim().to_string();
                self.spawn_text(ctx, "scripts.action", async move {
                    let value = client.thumbs(&id, false).await?;
                    Ok(value.to_string())
                });
            }
        });
        self.tag_output(ui, "scripts.action");

        ui.add_space(10.0);
        ui.collapsing("Submit a script", |ui| {
            egui::Grid::new("submit_grid")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Title");
                    ui.text_edit_singleline(&mut self.input.scripts.title);
                    ui.end_row();
                    ui.label("Sender name");
                    ui.text_edit_singleline(&mut self.input.scripts.sender);
                    ui.end_row();
                    ui.label("Sender email");
                    ui.text_edit_singleline(&mut self.input.scripts.email);
                    ui.end_row();
                    ui.label("OS key");
                    ui.text_edit_singleline(&mut self.input.scripts.os_key);
                    ui.end_row();
                    ui.label("OS version");
                    ui.text_edit_singleline(&mut self.input.scripts.os_ver);
                    ui.end_row();
                    ui.label("Webserver");
                    ui.text_edit_singleline(&mut self.input.scripts.ws_name);
                    ui.end_row();
                    ui.label("Notes");
                    ui.text_edit_singleline(&mut self.input.scripts.notes);
                    ui.end_row();
                });
            ui.label("Content");
            ui.add(
                egui::TextEdit::multiline(&mut self.input.scripts.content)
                    .desired_rows(8)
                    .code_editor()
                    .desired_width(f32::INFINITY),
            );
            if ui.button("Submit for review").clicked() {
                let client = client.clone();
                let title = self.input.scripts.title.clone();
                let content = self.input.scripts.content.clone();
                let notes = self.input.scripts.notes.clone();
                let email = self.input.scripts.email.clone();
                let sender = self.input.scripts.sender.clone();
                let os_key = self.input.scripts.os_key.clone();
                let os_ver = self.input.scripts.os_ver.clone();
                let ws_name = self.input.scripts.ws_name.clone();
                self.spawn_text(ctx, "scripts.action", async move {
                    let sub = Submission {
                        title: &title,
                        content: &content,
                        notes: &notes,
                        sender_email: &email,
                        sender_name: &sender,
                        os_key: &os_key,
                        os_ver: &os_ver,
                        ws_name: &ws_name,
                    };
                    let value = client.submit(&sub).await?;
                    Ok(value.to_string())
                });
            }
        });
    }

    pub fn ui_installers(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };

        ui.collapsing("phpMyAdmin", |ui| {
            ui.horizontal(|ui| {
                ui.label("Webserver");
                ui.text_edit_singleline(&mut self.input.install.webserver);
                if ui.button("Install phpMyAdmin").clicked() {
                    let target = host.clone();
                    let webserver = self.input.install.webserver.clone();
                    self.spawn_text(ctx, "install.phpmyadmin", async move {
                        let mut session = SshSession::connect(&target).await?;
                        let result =
                            service::installers::install_phpmyadmin(&mut session, &webserver).await;
                        session.disconnect().await;
                        result?;
                        Ok("phpMyAdmin installed".to_string())
                    });
                }
            });
            self.tag_output(ui, "install.phpmyadmin");
        });

        ui.collapsing("Roundcube", |ui| {
            egui::Grid::new("roundcube_grid")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Web root");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.install.webroot)
                            .desired_width(360.0),
                    );
                    ui.end_row();
                    ui.label("Version");
                    ui.text_edit_singleline(&mut self.input.install.roundcube_version);
                    ui.end_row();
                });
            if ui.button("Install Roundcube").clicked() {
                let target = host.clone();
                let webroot = self.input.install.webroot.clone();
                let version = self.input.install.roundcube_version.clone();
                self.spawn_text(ctx, "install.roundcube", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result =
                        service::installers::install_roundcube(&mut session, &webroot, &version)
                            .await;
                    session.disconnect().await;
                    result?;
                    Ok(format!("Roundcube installed to {webroot}"))
                });
            }
            self.tag_output(ui, "install.roundcube");
        });

        ui.collapsing("WP-CLI", |ui| {
            if ui.button("Install WP-CLI").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "install.wpcli", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::installers::install_wp_cli(&mut session).await;
                    session.disconnect().await;
                    result?;
                    Ok("WP-CLI installed".to_string())
                });
            }
            self.tag_output(ui, "install.wpcli");
        });

        ui.collapsing("Distribution packages", |ui| {
            ui.horizontal(|ui| {
                ui.label("Packages (comma separated)");
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.install.packages)
                        .hint_text("htop,git")
                        .desired_width(360.0),
                );
                if ui.button("Install packages").clicked() {
                    let target = host.clone();
                    let packages: Vec<String> = self
                        .input
                        .install
                        .packages
                        .split(',')
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_string)
                        .collect();
                    self.spawn_text(ctx, "install.packages", async move {
                        let mut session = SshSession::connect(&target).await?;
                        let result =
                            service::installers::install_packages(&mut session, &packages).await;
                        session.disconnect().await;
                        result?;
                        Ok(format!("Installed {}", packages.join(", ")))
                    });
                }
            });
            self.tag_output(ui, "install.packages");
        });
    }

    pub fn ui_hosts(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };

        ui.horizontal(|ui| {
            if ui.button("List entries").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "hosts.list", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::hosts::list(&mut session).await;
                    session.disconnect().await;
                    Ok(result?.join("\n"))
                });
            }
            ui.label(egui::RichText::new("/etc/hosts").weak().small());
        });

        ui.horizontal(|ui| {
            ui.label("IP");
            ui.add(egui::TextEdit::singleline(&mut self.input.hosts.ip).desired_width(160.0));
            ui.label("Hostname");
            ui.text_edit_singleline(&mut self.input.hosts.hostname);
            if ui.button("Add").clicked() {
                let target = host.clone();
                let ip = self.input.hosts.ip.trim().to_string();
                let hostname = self.input.hosts.hostname.trim().to_string();
                self.spawn_text(ctx, "hosts.action", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::hosts::add(&mut session, &ip, &hostname).await;
                    session.disconnect().await;
                    result?;
                    Ok(format!("Added {hostname} -> {ip}"))
                });
            }
            if ui.button("Remove").clicked() {
                let target = host.clone();
                let hostname = self.input.hosts.hostname.trim().to_string();
                self.spawn_text(ctx, "hosts.action", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::hosts::remove(&mut session, &hostname).await;
                    session.disconnect().await;
                    result?;
                    Ok(format!("Removed {hostname}"))
                });
            }
        });

        self.tag_output(ui, "hosts.list");
        self.tag_output(ui, "hosts.action");
    }

    pub fn ui_dns(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };

        ui.horizontal(|ui| {
            if ui.button("List nameservers").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "dns.list", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::forwarders::list(&mut session).await;
                    session.disconnect().await;
                    Ok(result?.join("\n"))
                });
            }
            ui.label(egui::RichText::new("/etc/resolv.conf").weak().small());
        });

        ui.horizontal(|ui| {
            ui.label("Nameserver");
            ui.add(
                egui::TextEdit::singleline(&mut self.input.dns.name)
                    .hint_text("1.1.1.1")
                    .desired_width(200.0),
            );
            if ui.button("Add").clicked() {
                let target = host.clone();
                let ip = self.input.dns.name.trim().to_string();
                self.spawn_text(ctx, "dns.action", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::forwarders::add(&mut session, &ip).await;
                    session.disconnect().await;
                    result?;
                    Ok(format!("Added nameserver {ip}"))
                });
            }
            if ui.button("Remove").clicked() {
                let target = host.clone();
                let ip = self.input.dns.name.trim().to_string();
                self.spawn_text(ctx, "dns.action", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::forwarders::remove(&mut session, &ip).await;
                    session.disconnect().await;
                    result?;
                    Ok(format!("Removed nameserver {ip}"))
                });
            }
        });

        self.tag_output(ui, "dns.list");
        self.tag_output(ui, "dns.action");
    }

    pub fn ui_varnish(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };

        ui.horizontal_wrapped(|ui| {
            if ui.button("Status").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "varnish.status", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::varnish::status(&mut session).await;
                    session.disconnect().await;
                    result
                });
            }
            if ui.button("Version").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "varnish.version", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::varnish::version(&mut session).await;
                    session.disconnect().await;
                    result
                });
            }
            if ui.button("Backends").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "varnish.backends", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::varnish::backends(&mut session).await;
                    session.disconnect().await;
                    result
                });
            }
            if ui.button("Purge all").clicked() {
                let target = host.clone();
                self.ask_confirm(
                    "Purge Varnish cache",
                    "Purge the entire Varnish cache?".to_string(),
                    move |app, ctx| {
                        app.spawn_text(ctx, "varnish.action", async move {
                            let mut session = SshSession::connect(&target).await?;
                            let result = service::varnish::purge_all(&mut session).await;
                            session.disconnect().await;
                            result?;
                            Ok("Cache purged".to_string())
                        });
                    },
                );
            }
            if ui.button("Restart").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "varnish.action", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::varnish::restart(&mut session).await;
                    session.disconnect().await;
                    result?;
                    Ok("Varnish restarted".to_string())
                });
            }
        });

        self.tag_output(ui, "varnish.status");
        self.tag_output(ui, "varnish.version");
        self.tag_output(ui, "varnish.backends");
        self.tag_output(ui, "varnish.action");
    }
}
