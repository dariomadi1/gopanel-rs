use std::collections::HashSet;

use eframe::egui;
use gopanel_core::model::ServiceCredential;
use gopanel_core::service;
use gopanel_core::ssh::SshSession;

use crate::app::App;
use crate::theme;

impl App {
    pub fn ui_mysql(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };
        self.input.mysql.ensure_defaults();
        let available = available_databases(self.bus.text.get("mysql.dbs"));

        ui.horizontal_wrapped(|ui| {
            if ui.button("List databases").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "mysql.dbs", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::mysql::list_databases(&mut session).await;
                    session.disconnect().await;
                    Ok(result?.join("\n"))
                });
            }
            if ui.button("List users").clicked() {
                let target = host.clone();
                self.spawn_mysql_users(ctx, async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::mysql::list_users(&mut session).await;
                    session.disconnect().await;
                    result
                });
            }
        });

        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section_label(ui, "Database");
            egui::Grid::new("mysql_db_grid")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Database name");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.mysql.db).desired_width(320.0),
                    );
                    ui.end_row();
                    ui.label("Character set");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.mysql.charset)
                            .desired_width(160.0),
                    );
                    ui.end_row();
                });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if theme::primary_button(ui, "Create database").clicked() {
                    let target = host.clone();
                    let name = self.input.mysql.db.trim().to_string();
                    let charset = self.input.mysql.charset.clone();
                    self.spawn_text(ctx, "mysql.action", async move {
                        let mut session = SshSession::connect(&target).await?;
                        let result =
                            service::mysql::create_database(&mut session, &name, &charset).await;
                        session.disconnect().await;
                        result?;
                        Ok(format!("Created database {name}"))
                    });
                }
                if ui.button("Drop database").clicked() {
                    let target = host.clone();
                    let name = self.input.mysql.db.trim().to_string();
                    self.ask_confirm(
                        "Drop MySQL database",
                        format!("Drop database '{name}'? This cannot be undone."),
                        move |app, ctx| {
                            app.spawn_text(ctx, "mysql.action", async move {
                                let mut session = SshSession::connect(&target).await?;
                                let result =
                                    service::mysql::drop_database(&mut session, &name).await;
                                session.disconnect().await;
                                result?;
                                Ok(format!("Dropped database {name}"))
                            });
                        },
                    );
                }
            });
        });

        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section_label(ui, "Users & privileges");
            egui::Grid::new("mysql_user_grid")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label("User");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.mysql.user).desired_width(260.0),
                    );
                    ui.end_row();
                    ui.label("Host");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.mysql.host).desired_width(200.0),
                    );
                    ui.end_row();
                    ui.label("Password");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.mysql.password)
                            .password(true)
                            .desired_width(260.0),
                    );
                    ui.end_row();
                });
            ui.add_space(8.0);
            database_picker(
                ui,
                "mysql",
                &available,
                &mut self.input.mysql.grant_dbs,
                &mut self.input.mysql.grant_db,
            );
            ui.horizontal(|ui| {
                ui.label("Privileges");
                privilege_combo(ui, &mut self.input.mysql.privilege);
                if theme::primary_button(ui, "Create user with grants").clicked() {
                    let target = host.clone();
                    let user = self.input.mysql.user.trim().to_string();
                    let user_host = self.input.mysql.host.clone();
                    let password = self.input.mysql.password.clone();
                    let privilege = self.input.mysql.privilege.clone();
                    let databases =
                        selected_databases(&self.input.mysql.grant_dbs, &self.input.mysql.grant_db);
                    if databases.is_empty() {
                        self.set_notice("Select at least one database to grant.", true);
                    } else if password.is_empty() {
                        self.set_notice("Enter a password for the MySQL user.", true);
                    } else {
                        let credential = ServiceCredential::new(
                            &host.key,
                            "mysql",
                            "MySQL login",
                            &user,
                            &password,
                            &user_host,
                        );
                        self.spawn_text_with_credential(
                            ctx,
                            "mysql.action",
                            credential,
                            async move {
                                let mut session = SshSession::connect(&target).await?;
                                let result = service::mysql::create_user_with_grants(
                                    &mut session,
                                    &user,
                                    &user_host,
                                    &password,
                                    &databases,
                                    &privilege,
                                )
                                .await;
                                session.disconnect().await;
                                result?;
                                Ok(format!(
                                    "Created {user}@{user_host} with {} access to {} database(s)",
                                    privilege,
                                    databases.len()
                                ))
                            },
                        );
                    }
                }
            });
        });

        self.service_credentials_card(
            ui,
            ctx,
            &host,
            &["mysql", "phpmyadmin"],
            "Saved MySQL/MariaDB logins",
        );

        self.tag_output(ui, "mysql.dbs");
        self.tag_output(ui, "mysql.action");
        if let Some(err) = &self.bus.mysql_users_err {
            ui.colored_label(ui.visuals().error_fg_color, err);
        }
        if !self.bus.mysql_users.is_empty() {
            theme::card(ui, |ui| {
                theme::section_label(ui, "Existing users");
                egui::Grid::new("mysql_users_grid")
                    .striped(true)
                    .num_columns(2)
                    .spacing([24.0, 7.0])
                    .show(ui, |ui| {
                        for header in ["USER", "HOST"] {
                            ui.label(
                                egui::RichText::new(header)
                                    .size(crate::theme::fs(ui, 9.5))
                                    .strong()
                                    .color(ui.visuals().weak_text_color()),
                            );
                        }
                        ui.end_row();
                        for (user, user_host) in &self.bus.mysql_users {
                            ui.label(egui::RichText::new(user).size(crate::theme::fs(ui, 11.5)));
                            ui.label(
                                egui::RichText::new(user_host)
                                    .monospace()
                                    .size(crate::theme::fs(ui, 10.5))
                                    .weak(),
                            );
                            ui.end_row();
                        }
                    });
            });
        }
    }

    pub fn ui_postgres(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };
        self.input.pg.ensure_defaults();
        let available = available_databases(self.bus.text.get("pg.dbs"));

        ui.horizontal_wrapped(|ui| {
            if ui.button("List databases").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "pg.dbs", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::postgresql::list_databases(&mut session).await;
                    session.disconnect().await;
                    Ok(result?.join("\n"))
                });
            }
            if ui.button("List roles").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "pg.roles", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::postgresql::list_roles(&mut session).await;
                    session.disconnect().await;
                    Ok(result?.join("\n"))
                });
            }
        });

        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section_label(ui, "Database");
            egui::Grid::new("pg_grid")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Database name");
                    ui.add(egui::TextEdit::singleline(&mut self.input.pg.db).desired_width(320.0));
                    ui.end_row();
                    ui.label("Owner (optional)");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.pg.owner).desired_width(220.0),
                    );
                    ui.end_row();
                });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if theme::primary_button(ui, "Create database").clicked() {
                    let target = host.clone();
                    let db = self.input.pg.db.trim().to_string();
                    let owner = self.input.pg.owner.trim().to_string();
                    self.spawn_text(ctx, "pg.action", async move {
                        let mut session = SshSession::connect(&target).await?;
                        let owner = if owner.is_empty() {
                            None
                        } else {
                            Some(owner.as_str())
                        };
                        let result =
                            service::postgresql::create_database(&mut session, &db, owner).await;
                        session.disconnect().await;
                        result?;
                        Ok(format!("Created database {db}"))
                    });
                }
                if ui.button("Drop database").clicked() {
                    let target = host.clone();
                    let db = self.input.pg.db.trim().to_string();
                    self.ask_confirm(
                        "Drop PostgreSQL database",
                        format!("Drop database '{db}'? This cannot be undone."),
                        move |app, ctx| {
                            app.spawn_text(ctx, "pg.action", async move {
                                let mut session = SshSession::connect(&target).await?;
                                let result =
                                    service::postgresql::drop_database(&mut session, &db).await;
                                session.disconnect().await;
                                result?;
                                Ok(format!("Dropped database {db}"))
                            });
                        },
                    );
                }
            });
        });

        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section_label(ui, "Roles & privileges");
            egui::Grid::new("pg_role_grid")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label("Role");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.pg.role).desired_width(260.0),
                    );
                    ui.end_row();
                    ui.label("Password");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.pg.password)
                            .password(true)
                            .desired_width(260.0),
                    );
                    ui.end_row();
                });
            ui.add_space(8.0);
            database_picker(
                ui,
                "pg",
                &available,
                &mut self.input.pg.grant_dbs,
                &mut self.input.pg.grant_db,
            );
            ui.horizontal(|ui| {
                ui.label("Privileges");
                privilege_combo(ui, &mut self.input.pg.privilege);
                if theme::primary_button(ui, "Create role with grants").clicked() {
                    let target = host.clone();
                    let role = self.input.pg.role.trim().to_string();
                    let password = self.input.pg.password.clone();
                    let privilege = self.input.pg.privilege.clone();
                    let databases =
                        selected_databases(&self.input.pg.grant_dbs, &self.input.pg.grant_db);
                    if databases.is_empty() {
                        self.set_notice("Select at least one database to grant.", true);
                    } else if password.is_empty() {
                        self.set_notice("Enter a password for the PostgreSQL role.", true);
                    } else {
                        let credential = ServiceCredential::new(
                            &host.key,
                            "postgresql",
                            "PostgreSQL role",
                            &role,
                            &password,
                            "localhost",
                        );
                        self.spawn_text_with_credential(ctx, "pg.action", credential, async move {
                            let mut session = SshSession::connect(&target).await?;
                            let result = service::postgresql::create_role_with_grants(
                                &mut session,
                                &role,
                                &password,
                                &databases,
                                &privilege,
                            )
                            .await;
                            session.disconnect().await;
                            result?;
                            Ok(format!(
                                "Created role {role} with {} access to {} database(s)",
                                privilege,
                                databases.len()
                            ))
                        });
                    }
                }
            });
        });

        self.service_credentials_card(ui, ctx, &host, &["postgresql"], "Saved PostgreSQL logins");

        self.tag_output(ui, "pg.dbs");
        self.tag_output(ui, "pg.roles");
        self.tag_output(ui, "pg.action");
    }

    pub fn ui_mongo(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };
        self.input.mongo.ensure_defaults();
        let available = available_databases(self.bus.text.get("mongo.dbs"));

        ui.horizontal_wrapped(|ui| {
            if ui.button("List databases").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "mongo.dbs", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::mongodb::list_databases(&mut session).await;
                    session.disconnect().await;
                    Ok(result?.join("\n"))
                });
            }
            if ui.button("List users").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "mongo.users", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::mongodb::list_users(&mut session).await;
                    session.disconnect().await;
                    Ok(result?.join("\n"))
                });
            }
        });

        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section_label(ui, "Database");
            ui.horizontal(|ui| {
                ui.label("Database name");
                ui.add(egui::TextEdit::singleline(&mut self.input.mongo.db).desired_width(280.0));
                if theme::primary_button(ui, "Create database").clicked() {
                    let target = host.clone();
                    let name = self.input.mongo.db.trim().to_string();
                    self.spawn_text(ctx, "mongo.action", async move {
                        let mut session = SshSession::connect(&target).await?;
                        let result = service::mongodb::create_database(&mut session, &name).await;
                        session.disconnect().await;
                        result?;
                        Ok(format!("Created database {name}"))
                    });
                }
                if ui.button("Drop database").clicked() {
                    let target = host.clone();
                    let name = self.input.mongo.db.trim().to_string();
                    self.ask_confirm(
                        "Drop MongoDB database",
                        format!("Drop database '{name}'? This cannot be undone."),
                        move |app, ctx| {
                            app.spawn_text(ctx, "mongo.action", async move {
                                let mut session = SshSession::connect(&target).await?;
                                let result =
                                    service::mongodb::drop_database(&mut session, &name).await;
                                session.disconnect().await;
                                result?;
                                Ok(format!("Dropped {name}"))
                            });
                        },
                    );
                }
            });
        });

        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section_label(ui, "Users & roles");
            egui::Grid::new("mongo_user_grid")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label("User");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.mongo.user).desired_width(260.0),
                    );
                    ui.end_row();
                    ui.label("Password");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.mongo.password)
                            .password(true)
                            .desired_width(260.0),
                    );
                    ui.end_row();
                });
            ui.add_space(8.0);
            database_picker(
                ui,
                "mongo",
                &available,
                &mut self.input.mongo.grant_dbs,
                &mut self.input.mongo.grant_db,
            );
            ui.horizontal(|ui| {
                ui.label("Role");
                privilege_combo(ui, &mut self.input.mongo.privilege);
                if theme::primary_button(ui, "Create user with roles").clicked() {
                    let target = host.clone();
                    let user = self.input.mongo.user.trim().to_string();
                    let password = self.input.mongo.password.clone();
                    let privilege = self.input.mongo.privilege.clone();
                    let databases =
                        selected_databases(&self.input.mongo.grant_dbs, &self.input.mongo.grant_db);
                    if databases.is_empty() {
                        self.set_notice("Select at least one database for the user.", true);
                    } else if password.is_empty() {
                        self.set_notice("Enter a password for the MongoDB user.", true);
                    } else {
                        let credential = ServiceCredential::new(
                            &host.key,
                            "mongodb",
                            "MongoDB login",
                            &user,
                            &password,
                            "localhost",
                        );
                        self.spawn_text_with_credential(
                            ctx,
                            "mongo.action",
                            credential,
                            async move {
                                let mut session = SshSession::connect(&target).await?;
                                let result = service::mongodb::create_user(
                                    &mut session,
                                    &user,
                                    &password,
                                    &databases,
                                    &privilege,
                                )
                                .await;
                                session.disconnect().await;
                                result?;
                                Ok(format!(
                                    "Created {user} with {} access to {} database(s)",
                                    privilege,
                                    databases.len()
                                ))
                            },
                        );
                    }
                }
            });
        });

        self.service_credentials_card(ui, ctx, &host, &["mongodb"], "Saved MongoDB logins");

        self.tag_output(ui, "mongo.dbs");
        self.tag_output(ui, "mongo.users");
        self.tag_output(ui, "mongo.action");
    }

    pub fn ui_php(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };
        self.input.php.ensure_defaults();

        ui.horizontal_wrapped(|ui| {
            if ui.button("List versions").clicked() {
                let target = host.clone();
                self.spawn_text(ctx, "php.versions", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::php::list_versions(&mut session).await;
                    session.disconnect().await;
                    Ok(result?.join("\n"))
                });
            }
            if ui.button("List FPM pools").clicked() {
                let target = host.clone();
                let version = self.input.php.version.trim().to_string();
                self.spawn_text(ctx, "php.pools", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::php::list_fpm_pools(&mut session, &version).await;
                    session.disconnect().await;
                    Ok(result?.join("\n"))
                });
            }
            if ui.button("Restart PHP-FPM").clicked() {
                let target = host.clone();
                let version = self.input.php.version.trim().to_string();
                self.spawn_text(ctx, "php.restart", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::php::restart(&mut session, &version).await;
                    session.disconnect().await;
                    result?;
                    Ok(format!("Restarted PHP {version}"))
                });
            }
        });

        ui.add_space(6.0);
        egui::Grid::new("php_grid")
            .num_columns(2)
            .spacing([10.0, 6.0])
            .show(ui, |ui| {
                ui.label("Version");
                ui.text_edit_singleline(&mut self.input.php.version);
                ui.end_row();
                ui.label("SAPI");
                ui.text_edit_singleline(&mut self.input.php.sapi);
                ui.end_row();
                ui.label("Setting");
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.php.key).hint_text("memory_limit"),
                );
                ui.end_row();
                ui.label("Value");
                ui.add(egui::TextEdit::singleline(&mut self.input.php.value).hint_text("256M"));
                ui.end_row();
            });
        ui.horizontal(|ui| {
            if ui.button("Get setting").clicked() {
                let target = host.clone();
                let version = self.input.php.version.trim().to_string();
                let sapi = self.input.php.sapi.clone();
                let key = self.input.php.key.trim().to_string();
                self.spawn_text(ctx, "php.ini", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result = service::php::get_ini(&mut session, &version, &sapi, &key).await;
                    session.disconnect().await;
                    Ok(format!("{key} = {}", result?))
                });
            }
            if ui.button("Set setting").clicked() {
                let target = host.clone();
                let version = self.input.php.version.trim().to_string();
                let sapi = self.input.php.sapi.clone();
                let key = self.input.php.key.trim().to_string();
                let value = self.input.php.value.clone();
                self.spawn_text(ctx, "php.ini", async move {
                    let mut session = SshSession::connect(&target).await?;
                    let result =
                        service::php::set_ini(&mut session, &version, &sapi, &key, &value).await;
                    session.disconnect().await;
                    result?;
                    Ok(format!("Set {key} = {value}"))
                });
            }
        });

        self.tag_output(ui, "php.versions");
        self.tag_output(ui, "php.pools");
        self.tag_output(ui, "php.ini");
        self.tag_output(ui, "php.restart");
    }
}

impl App {
    fn service_credentials_card(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        host: &gopanel_core::Host,
        services: &[&str],
        title: &str,
    ) {
        let mut credentials = Vec::new();
        for service in services {
            if let Ok(mut rows) = self.store.list_credentials(&host.key, service) {
                credentials.append(&mut rows);
            }
        }
        credentials.sort_by(|a, b| a.username.cmp(&b.username));
        if credentials.is_empty() {
            return;
        }
        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section_label(ui, title);
            egui::Grid::new(format!("credentials_{}", services.join("_")))
                .striped(true)
                .num_columns(4)
                .spacing([20.0, 8.0])
                .show(ui, |ui| {
                    for header in ["LOGIN", "USERNAME", "PASSWORD", "ACTIONS"] {
                        ui.label(
                            egui::RichText::new(header)
                                .size(crate::theme::fs(ui, 9.5))
                                .strong()
                                .color(ui.visuals().weak_text_color()),
                        );
                    }
                    ui.end_row();
                    for credential in &credentials {
                        let key = format!(
                            "{}:{}:{}",
                            credential.service, credential.username, credential.db_host
                        );
                        let revealed = self.revealed_credentials.contains(&key);
                        ui.vertical(|ui| {
                            ui.label(
                                egui::RichText::new(&credential.label)
                                    .size(crate::theme::fs(ui, 11.0))
                                    .strong(),
                            );
                            ui.label(
                                egui::RichText::new(format!("@{}", credential.db_host))
                                    .monospace()
                                    .size(crate::theme::fs(ui, 10.0))
                                    .weak(),
                            );
                        });
                        ui.label(
                            egui::RichText::new(&credential.username)
                                .monospace()
                                .size(crate::theme::fs(ui, 11.0)),
                        );
                        ui.label(
                            egui::RichText::new(if revealed {
                                credential.password.clone()
                            } else {
                                "••••••••".into()
                            })
                            .monospace()
                            .size(crate::theme::fs(ui, 10.5)),
                        );
                        ui.horizontal(|ui| {
                            if ui
                                .small_button(if revealed { "Hide" } else { "Show" })
                                .clicked()
                            {
                                if revealed {
                                    self.revealed_credentials.remove(&key);
                                } else {
                                    self.revealed_credentials.insert(key.clone());
                                }
                            }
                            if ui.small_button("Copy").clicked() {
                                ctx.copy_text(credential.password.clone());
                            }
                        });
                        ui.end_row();
                    }
                });
            ui.label(
                egui::RichText::new(
                    "Passwords are stored in the local RemotePanel database. They are shown only after you use Show.",
                )
                .size(crate::theme::fs(ui, 10.0))
                .weak(),
            );
        });
    }
}

fn available_databases(text: Option<&String>) -> Vec<String> {
    let mut values: Vec<String> = text
        .map(|text| {
            text.lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    values.sort();
    values.dedup();
    values
}

fn database_picker(
    ui: &mut egui::Ui,
    _kind: &str,
    available: &[String],
    selected: &mut HashSet<String>,
    manual: &mut String,
) {
    ui.label(
        egui::RichText::new("Grant on databases")
            .size(crate::theme::fs(ui, 11.5))
            .strong(),
    );
    if available.is_empty() {
        ui.label(
            egui::RichText::new(
                "Load databases to select them here, or enter comma-separated names below.",
            )
            .size(crate::theme::fs(ui, 10.5))
            .weak(),
        );
    } else {
        theme::subtle_card(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(120.0)
                .show(ui, |ui| {
                    for db in available {
                        let mut checked = selected.contains(db);
                        if ui
                            .checkbox(
                                &mut checked,
                                egui::RichText::new(db).size(crate::theme::fs(ui, 11.5)),
                            )
                            .changed()
                        {
                            if checked {
                                selected.insert(db.clone());
                            } else {
                                selected.remove(db);
                            }
                        }
                    }
                });
        });
    }
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("Additional")
                .size(crate::theme::fs(ui, 10.5))
                .weak(),
        );
        ui.add(
            egui::TextEdit::singleline(manual)
                .hint_text("comma-separated database names")
                .desired_width(360.0),
        );
    });
}

fn selected_databases(selected: &HashSet<String>, manual: &str) -> Vec<String> {
    let mut dbs: Vec<String> = selected.iter().cloned().collect();
    for db in manual.split(',') {
        let db = db.trim();
        if !db.is_empty() && !dbs.iter().any(|existing| existing == db) {
            dbs.push(db.to_string());
        }
    }
    dbs.sort();
    dbs
}

fn privilege_combo(ui: &mut egui::Ui, value: &mut String) {
    let label = match value.as_str() {
        "read" => "Read only",
        "readwrite" => "Read / write",
        "all" => "All privileges",
        _ => value.as_str(),
    };
    egui::ComboBox::from_id_salt("database_privileges")
        .selected_text(label)
        .width(180.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(value, "read".into(), "Read only");
            ui.selectable_value(value, "readwrite".into(), "Read / write");
            ui.selectable_value(value, "all".into(), "All privileges");
        });
}
