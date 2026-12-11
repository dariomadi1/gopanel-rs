use eframe::egui;
use gopanel_core::service;
use gopanel_core::ssh::SshSession;

use crate::app::App;
use crate::theme;

impl App {
    pub fn ui_postfix(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };

        ui.horizontal_wrapped(|ui| {
            if ui.button("List domains").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "mail.domains", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::postfix::list_domains(&mut session).await;
                    session.disconnect().await;
                    Ok(result?.join("\n"))
                });
            }
            if ui.button("List mailboxes").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "mail.mailboxes", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::postfix::list_mailboxes(&mut session).await;
                    session.disconnect().await;
                    Ok(result?.join("\n"))
                });
            }
            if ui.button("List aliases").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "mail.aliases", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::postfix::list_aliases(&mut session).await;
                    session.disconnect().await;
                    Ok(result?.join("\n"))
                });
            }
            if ui.button("Reload Postfix").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "mail.reload", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::postfix::reload(&mut session).await;
                    session.disconnect().await;
                    result?;
                    Ok("Postfix reloaded".to_string())
                });
            }
        });

        ui.add_space(8.0);
        theme::card(ui, |ui| {
            theme::section_label(ui, "Domains, mailboxes & aliases");
            egui::Grid::new("mail_grid")
                .num_columns(2)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    ui.label("Domain");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.mail.domain)
                            .hint_text("example.com"),
                    );
                    ui.end_row();
                    ui.label("Mailbox");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.mail.email)
                            .hint_text("user@example.com"),
                    );
                    ui.end_row();
                    ui.label("Mailbox password");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.mail.password).password(true),
                    );
                    ui.end_row();
                    ui.label("Alias from");
                    ui.add(egui::TextEdit::singleline(&mut self.input.mail.alias_from));
                    ui.end_row();
                    ui.label("Alias to");
                    ui.add(egui::TextEdit::singleline(&mut self.input.mail.alias_to));
                    ui.end_row();
                });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if theme::primary_button(ui, "Add domain").clicked() {
                    let target = host.clone();
                    let domain = self.input.mail.domain.trim().to_string();
                    self.spawn_text(ctx, "mail.action", async move {
                        let mut session = SshSession::connect(&target).await?;
                        let result = service::postfix::add_domain(&mut session, &domain).await;
                        session.disconnect().await;
                        result?;
                        Ok(format!("Added domain {domain}"))
                    });
                }
                if theme::primary_button(ui, "Add mailbox").clicked() {
                    let target = host.clone();
                    let email = self.input.mail.email.trim().to_string();
                    let password = self.input.mail.password.clone();
                    self.spawn_text(ctx, "mail.action", async move {
                        let mut session = SshSession::connect(&target).await?;
                        let result =
                            service::postfix::add_mailbox(&mut session, &email, &password).await;
                        session.disconnect().await;
                        result?;
                        Ok(format!("Added mailbox {email}"))
                    });
                }
                if ui.button("Add alias").clicked() {
                    let target = host.clone();
                    let from = self.input.mail.alias_from.trim().to_string();
                    let to = self.input.mail.alias_to.trim().to_string();
                    self.spawn_text(ctx, "mail.action", async move {
                        let mut session = SshSession::connect(&target).await?;
                        let result = service::postfix::add_alias(&mut session, &from, &to).await;
                        session.disconnect().await;
                        result?;
                        Ok(format!("Aliased {from} -> {to}"))
                    });
                }
            });
        });

        self.tag_output(ui, "mail.domains");
        self.tag_output(ui, "mail.mailboxes");
        self.tag_output(ui, "mail.aliases");
        self.tag_output(ui, "mail.action");
        self.tag_output(ui, "mail.reload");
    }

    pub fn ui_cron(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };
        self.input.cron.ensure_defaults();

        ui.horizontal(|ui| {
            ui.label("User");
            ui.add(egui::TextEdit::singleline(&mut self.input.cron.user).desired_width(120.0));
            if ui.button("List users").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "cron.users", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::crontab::list_users(&mut session).await;
                    session.disconnect().await;
                    Ok(result?.join("\n"))
                });
            }
            if ui.button("List entries").clicked() {
                let target = host.clone();
                let user = self.input.cron.user.clone();
                self.spawn_text(ctx, "cron.list", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::crontab::list(&mut session, &user).await;
                    session.disconnect().await;
                    Ok(result?.join("\n"))
                });
            }
        });

        ui.add_space(6.0);
        egui::Grid::new("cron_grid")
            .num_columns(2)
            .spacing([10.0, 6.0])
            .show(ui, |ui| {
                ui.label("Schedule");
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.cron.schedule)
                        .hint_text("0 3 * * *"),
                );
                ui.end_row();
                ui.label("Command");
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.cron.command)
                        .hint_text("/usr/local/bin/backup.sh")
                        .desired_width(420.0),
                );
                ui.end_row();
                ui.label("Remove matching");
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.cron.needle)
                        .hint_text("substring of the job to remove")
                        .desired_width(320.0),
                );
                ui.end_row();
            });
        ui.horizontal_wrapped(|ui| {
            if ui.button("Add entry").clicked() {
                let target = host.clone();
                let user = self.input.cron.user.clone();
                let schedule = self.input.cron.schedule.clone();
                let command = self.input.cron.command.clone();
                self.spawn_text(ctx, "cron.action", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result =
                        service::crontab::add(&mut session, &user, &schedule, &command).await;
                    session.disconnect().await;
                    result?;
                    Ok("Cron entry added".to_string())
                });
            }
            if ui.button("Remove matching").clicked() {
                let target = host.clone();
                let user = self.input.cron.user.clone();
                let needle = self.input.cron.needle.clone();
                self.ask_confirm(
                    "Remove cron jobs",
                    format!("Remove every cron job for '{user}' containing '{needle}'?"),
                    move |app, ctx| {
                        app.spawn_text(ctx, "cron.action", async move {
                            let mut session = SshSession::connect(&target).await?;
                            let result =
                                service::crontab::remove_matching(&mut session, &user, &needle)
                                    .await;
                            session.disconnect().await;
                            Ok(format!("Removed {} entries", result?))
                        });
                    },
                );
            }
        });

        self.tag_output(ui, "cron.users");
        self.tag_output(ui, "cron.list");
        self.tag_output(ui, "cron.action");
    }

    pub fn ui_ftp(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };
        self.input.ftp.ensure_defaults();

        ui.horizontal(|ui| {
            if ui.button("List accounts").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "ftp.list", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::pureftpd::list_accounts(&mut session).await;
                    session.disconnect().await;
                    Ok(result?.join("\n"))
                });
            }
            ui.label(
                egui::RichText::new("Pure-FTPd virtual accounts")
                    .weak()
                    .small(),
            );
        });

        ui.add_space(6.0);
        egui::Grid::new("ftp_grid")
            .num_columns(2)
            .spacing([10.0, 6.0])
            .show(ui, |ui| {
                ui.label("User");
                ui.text_edit_singleline(&mut self.input.ftp.user);
                ui.end_row();
                ui.label("UID");
                ui.add(egui::TextEdit::singleline(&mut self.input.ftp.uid).desired_width(90.0));
                ui.end_row();
                ui.label("GID");
                ui.add(egui::TextEdit::singleline(&mut self.input.ftp.gid).desired_width(90.0));
                ui.end_row();
                ui.label("Home");
                ui.add(egui::TextEdit::singleline(&mut self.input.ftp.home).desired_width(320.0));
                ui.end_row();
                ui.label("Password");
                ui.add(egui::TextEdit::singleline(&mut self.input.ftp.password).password(true));
                ui.end_row();
            });
        ui.horizontal_wrapped(|ui| {
            if theme::primary_button(ui, "Add account").clicked() {
                let target = host.clone();
                let user = self.input.ftp.user.clone();
                let home = self.input.ftp.home.clone();
                let password = self.input.ftp.password.clone();
                let uid = self.input.ftp.uid.trim().parse::<u32>();
                let gid = self.input.ftp.gid.trim().parse::<u32>();
                match (uid, gid) {
                    (Ok(uid), Ok(gid)) => {
                        self.spawn_text(ctx, "ftp.action", async move {
                            let mut session = SshSession::connect(&target).await?;
                            let result = service::pureftpd::add_account(
                                &mut session,
                                &user,
                                uid,
                                gid,
                                &home,
                                &password,
                            )
                            .await;
                            session.disconnect().await;
                            result?;
                            Ok(format!("Added FTP account {user}"))
                        });
                    }
                    _ => self.set_notice("UID and GID must be numeric.", true),
                }
            }
            if ui.button("Set password").clicked() {
                let target = host.clone();
                let user = self.input.ftp.user.clone();
                let password = self.input.ftp.password.clone();
                self.spawn_text(ctx, "ftp.action", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result =
                        service::pureftpd::set_password(&mut session, &user, &password).await;
                    session.disconnect().await;
                    result?;
                    Ok(format!("Password updated for {user}"))
                });
            }
            if ui.button("Delete account").clicked() {
                let target = host.clone();
                let user = self.input.ftp.user.clone();
                self.ask_confirm(
                    "Delete FTP account",
                    format!("Delete FTP account '{user}'? This cannot be undone."),
                    move |app, ctx| {
                        app.spawn_text(ctx, "ftp.action", async move {
                            let mut session = SshSession::connect(&target).await?;
                            let result =
                                service::pureftpd::delete_account(&mut session, &user).await;
                            session.disconnect().await;
                            result?;
                            Ok(format!("Deleted FTP account {user}"))
                        });
                    },
                );
            }
        });

        self.tag_output(ui, "ftp.list");
        self.tag_output(ui, "ftp.action");
    }
}
