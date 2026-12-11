use std::path::{Path, PathBuf};

use eframe::egui;
use gopanel_core::model::Site;
use gopanel_core::service::site::{self, SiteKind, SslMode};
use gopanel_core::ssh::SshSession;

use crate::app::App;
use crate::inputs::ManageSiteTab;
use crate::theme::{self, Icon};

impl App {
    pub fn ui_manage_sites(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(host) = self.host_for_action(ui) else {
            return;
        };
        let sites = match self.store.list_sites_for_host(&host.key) {
            Ok(sites) => sites,
            Err(err) => {
                ui.colored_label(ui.visuals().error_fg_color, err.to_string());
                return;
            }
        };
        let selected = self.input.manage.selected.clone();
        if let Some(key) = selected {
            if let Some(site) = sites.iter().find(|site| site.key == key).cloned() {
                self.site_detail(ui, ctx, &host, &site);
                return;
            }
            self.input.manage.selected = None;
        }
        self.site_list(ui, &host, &sites);
    }

    fn site_list(&mut self, ui: &mut egui::Ui, host: &gopanel_core::Host, sites: &[Site]) {
        ui.horizontal_wrapped(|ui| {
            if theme::primary_button(ui, "New site").clicked() {
                self.screen = crate::app::Screen::SiteWizard;
            }
            if ui.button("Refresh").clicked() {
                self.site_files_for = None;
            }
            ui.label(
                egui::RichText::new(format!(
                    "{} site(s) created with Site Wizard on {}",
                    sites.len(),
                    host.name
                ))
                .size(crate::theme::fs(ui, 10.5))
                .weak(),
            );
        });
        ui.add_space(10.0);
        if sites.is_empty() {
            let create = theme::empty_state(
                ui,
                Icon::Globe,
                "No managed sites yet",
                "Create a website with the Site Wizard and it will appear here for file, SSL, and lifecycle management.",
                Some("Open Site Wizard"),
            );
            if create {
                self.screen = crate::app::Screen::SiteWizard;
            }
            return;
        }

        theme::card(ui, |ui| {
            egui::Grid::new("managed_sites_grid")
                .striped(true)
                .num_columns(5)
                .spacing([22.0, 10.0])
                .show(ui, |ui| {
                    for header in ["DOMAIN", "TYPE", "SSL", "DIRECTORY", "ACTIONS"] {
                        ui.label(
                            egui::RichText::new(header)
                                .size(crate::theme::fs(ui, 10.0))
                                .strong()
                                .color(ui.visuals().weak_text_color()),
                        );
                    }
                    ui.end_row();
                    for site in sites {
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(&site.domain).strong());
                            ui.label(
                                egui::RichText::new(&site.web_server)
                                    .size(crate::theme::fs(ui, 10.0))
                                    .weak(),
                            );
                        });
                        ui.label(
                            egui::RichText::new(kind_label(&site.kind))
                                .size(crate::theme::fs(ui, 11.5)),
                        );
                        theme::status_pill(
                            ui,
                            ssl_label(&site.ssl_mode),
                            if site.ssl_mode == "letsencrypt" {
                                ui.visuals().widgets.active.bg_stroke.color
                            } else {
                                ui.visuals().weak_text_color()
                            },
                        );
                        ui.label(
                            egui::RichText::new(&site.directory)
                                .monospace()
                                .size(crate::theme::fs(ui, 10.0))
                                .weak(),
                        );
                        ui.horizontal(|ui| {
                            if theme::primary_button(ui, "Manage").clicked() {
                                self.input.manage.selected = Some(site.key.clone());
                                self.input.manage.tab = ManageSiteTab::Files;
                                self.input.manage.subdir.clear();
                                self.input.manage.upload_local.clear();
                                self.input.manage.upload_name.clear();
                                self.input.manage.ssl =
                                    SslMode::from_id(&site.ssl_mode).unwrap_or_default();
                                self.input.manage.email = site.email.clone();
                                self.input.manage.delete_files = false;
                                self.site_files_for = None;
                                self.bus.site_files.clear();
                                self.bus.site_files_err = None;
                            }
                            if theme::danger_button(ui, "Delete").clicked() {
                                self.confirm_delete(host.clone(), site.clone());
                            }
                        });
                        ui.end_row();
                    }
                });
        });
        self.tag_output(ui, "site.delete");
    }

    fn site_detail(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        host: &gopanel_core::Host,
        site: &Site,
    ) {
        let p = theme::palette_for(ui);
        theme::card(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button("← All sites").clicked() {
                    self.input.manage.selected = None;
                    self.site_files_for = None;
                }
                let (rect, _) =
                    ui.allocate_exact_size(egui::Vec2::splat(22.0), egui::Sense::hover());
                theme::paint_icon(
                    ui.painter(),
                    egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(18.0)),
                    Icon::Globe,
                    p.accent,
                );
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(&site.domain)
                            .size(crate::theme::fs(ui, 17.0))
                            .strong(),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "{} · {} · {}",
                            kind_label(&site.kind),
                            ssl_label(&site.ssl_mode),
                            site.web_server
                        ))
                        .size(crate::theme::fs(ui, 10.5))
                        .weak(),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::tab(
                        ui,
                        self.input.manage.tab == ManageSiteTab::Settings,
                        "Settings",
                    )
                    .clicked()
                    {
                        self.input.manage.tab = ManageSiteTab::Settings;
                    }
                    if theme::tab(ui, self.input.manage.tab == ManageSiteTab::Files, "Files")
                        .clicked()
                    {
                        self.input.manage.tab = ManageSiteTab::Files;
                    }
                });
            });
        });
        ui.add_space(10.0);
        match self.input.manage.tab {
            ManageSiteTab::Files => self.site_files(ui, ctx, host, site),
            ManageSiteTab::Settings => self.site_settings(ui, host, site),
        }
    }

    fn site_files(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        host: &gopanel_core::Host,
        site: &Site,
    ) {
        let subdir = self.input.manage.subdir.clone();
        let load_key = format!("{}:{}", site.key, subdir);
        if self.site_files_for.as_deref() != Some(load_key.as_str())
            && !self.bus.loading.contains("site.files")
        {
            self.site_files_for = Some(load_key);
            self.spawn_site_files(ctx, host.clone(), site.clone(), subdir.clone());
        }

        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new("Path")
                    .size(crate::theme::fs(ui, 10.5))
                    .weak(),
            );
            ui.label(
                egui::RichText::new(if subdir.is_empty() {
                    format!("/{}", site.directory.trim_start_matches('/'))
                } else {
                    format!("/{}/{}", site.directory.trim_matches('/'), subdir)
                })
                .monospace()
                .size(crate::theme::fs(ui, 10.5)),
            );
            if !subdir.is_empty() && ui.button("Up").clicked() {
                self.input.manage.subdir = parent_dir(&subdir);
                self.site_files_for = None;
            }
            if ui.button("Refresh").clicked() {
                self.site_files_for = None;
            }
        });
        if let Some(err) = &self.bus.site_files_err {
            ui.colored_label(ui.visuals().error_fg_color, err);
        }

        let files = self.bus.site_files.clone();
        theme::card(ui, |ui| {
            if self.bus.loading.contains("site.files") {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(
                        egui::RichText::new("Loading files…")
                            .size(crate::theme::fs(ui, 10.5))
                            .weak(),
                    );
                });
            }
            if files.is_empty() && !self.bus.loading.contains("site.files") {
                ui.label(
                    egui::RichText::new("This directory is empty.")
                        .size(crate::theme::fs(ui, 11.0))
                        .weak(),
                );
            }
            egui::Grid::new("site_files_grid")
                .striped(true)
                .num_columns(3)
                .spacing([20.0, 8.0])
                .show(ui, |ui| {
                    for file in &files {
                        if file.is_dir {
                            let clicked = ui
                                .horizontal(|ui| {
                                    let (rect, _) = ui.allocate_exact_size(
                                        egui::Vec2::splat(16.0),
                                        egui::Sense::hover(),
                                    );
                                    theme::paint_icon(
                                        ui.painter(),
                                        rect,
                                        Icon::Folder,
                                        theme::palette_for(ui).accent,
                                    );
                                    ui.add(
                                        egui::Button::new(
                                            egui::RichText::new(&file.name)
                                                .size(crate::theme::fs(ui, 11.5))
                                                .strong(),
                                        )
                                        .frame(false),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                })
                                .inner;
                            if clicked {
                                self.input.manage.subdir = join_remote(&subdir, &file.name);
                                self.site_files_for = None;
                            }
                            ui.label(
                                egui::RichText::new("folder")
                                    .size(crate::theme::fs(ui, 10.0))
                                    .weak(),
                            );
                            ui.label("");
                        } else {
                            ui.label(
                                egui::RichText::new(&file.name).size(crate::theme::fs(ui, 11.5)),
                            );
                            ui.label(
                                egui::RichText::new(format_size(file.size))
                                    .monospace()
                                    .size(crate::theme::fs(ui, 10.0))
                                    .weak(),
                            );
                            ui.horizontal(|ui| {
                                if ui.small_button("Download").clicked() {
                                    let remote = join_remote(&subdir, &file.name);
                                    let local =
                                        download_path(&self.input.manage.download_dir, &file.name);
                                    let target = host.clone();
                                    let site = site.clone();
                                    self.spawn_text(ctx, "site.file", async move {
                                        let mut session = SshSession::connect(&target).await?;
                                        let bytes =
                                            site::read_site_file(&mut session, &site, &remote)
                                                .await?;
                                        session.disconnect().await;
                                        if let Some(parent) = Path::new(&local).parent()
                                            && !parent.as_os_str().is_empty()
                                        {
                                            std::fs::create_dir_all(parent).map_err(|err| {
                                                gopanel_core::Error::Other(err.to_string())
                                            })?;
                                        }
                                        std::fs::write(&local, bytes).map_err(|err| {
                                            gopanel_core::Error::Other(err.to_string())
                                        })?;
                                        Ok(format!("Downloaded {remote} to {local}"))
                                    });
                                }
                                if ui.small_button("Delete").clicked() {
                                    let remote = join_remote(&subdir, &file.name);
                                    let target = host.clone();
                                    let site = site.clone();
                                    self.ask_confirm(
                                        "Delete file",
                                        format!("Delete {remote}? This cannot be undone."),
                                        move |app, ctx| {
                                            app.spawn_text(ctx, "site.file", async move {
                                                let mut session =
                                                    SshSession::connect(&target).await?;
                                                let result = site::delete_site_path(
                                                    &mut session,
                                                    &site,
                                                    &remote,
                                                )
                                                .await;
                                                session.disconnect().await;
                                                result?;
                                                Ok(format!("Deleted {remote}"))
                                            });
                                        },
                                    );
                                }
                            });
                        }
                        ui.end_row();
                    }
                });
        });

        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section_label(ui, "Upload");
            ui.horizontal(|ui| {
                ui.label("Local file");
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.manage.upload_local)
                        .hint_text("/Users/me/file.zip")
                        .desired_width(360.0),
                );
            });
            ui.horizontal(|ui| {
                ui.label("Remote name");
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.manage.upload_name)
                        .hint_text("file.zip")
                        .desired_width(260.0),
                );
                ui.add_space(12.0);
                ui.label("Download folder");
                ui.add(
                    egui::TextEdit::singleline(&mut self.input.manage.download_dir)
                        .desired_width(220.0),
                );
            });
            ui.add_space(6.0);
            if theme::primary_button(ui, "Upload file").clicked() {
                let local = self.input.manage.upload_local.trim().to_string();
                let mut name = self.input.manage.upload_name.trim().to_string();
                if name.is_empty() {
                    name = Path::new(&local)
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("")
                        .to_string();
                }
                if local.is_empty() || name.is_empty() {
                    self.set_notice("Choose a local file and a remote name.", true);
                } else {
                    let remote = join_remote(&subdir, &name);
                    let local = expand_home(&local);
                    let target = host.clone();
                    let site = site.clone();
                    self.spawn_text(ctx, "site.file", async move {
                        let bytes = std::fs::read(&local)
                            .map_err(|err| gopanel_core::Error::Other(err.to_string()))?;
                        let mut session = SshSession::connect(&target).await?;
                        let result =
                            site::upload_site_file(&mut session, &site, &remote, &bytes).await;
                        session.disconnect().await;
                        result?;
                        Ok(format!("Uploaded {local} to {remote}"))
                    });
                }
            }
            ui.label(
                egui::RichText::new(
                    "Uploads are written into the current directory. Nested paths are created if needed.",
                )
                .size(crate::theme::fs(ui, 10.5))
                .weak(),
            );
        });

        self.tag_output(ui, "site.file");
    }

    fn site_settings(&mut self, ui: &mut egui::Ui, host: &gopanel_core::Host, site: &Site) {
        theme::card(ui, |ui| {
            theme::section_label(ui, "Site configuration");
            egui::Grid::new("site_settings_grid")
                .num_columns(2)
                .spacing([24.0, 8.0])
                .show(ui, |ui| {
                    review_row(ui, "Domain", &site.domain);
                    review_row(ui, "Directory", &site.directory);
                    review_row(ui, "Type", kind_label(&site.kind));
                    review_row(ui, "Web server", &site.web_server);
                    if site.kind == "php" {
                        review_row(
                            ui,
                            "PHP version",
                            if site.php_version.is_empty() {
                                "auto"
                            } else {
                                &site.php_version
                            },
                        );
                    }
                    if site.kind == "node" {
                        review_row(ui, "Node port", &site.node_port.to_string());
                    }
                });
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(
                    "Domain, directory, and site type are fixed after provisioning. Delete the site and recreate it to change those.",
                )
                .size(crate::theme::fs(ui, 10.5))
                .weak(),
            );
        });

        ui.add_space(10.0);
        theme::card(ui, |ui| {
            theme::section_label(ui, "SSL configuration");
            ssl_choice(
                ui,
                &mut self.input.manage.ssl,
                SslMode::SelfSigned,
                "Self-signed certificate",
                "Immediate, no public DNS requirement; browsers show a warning.",
            );
            ssl_choice(
                ui,
                &mut self.input.manage.ssl,
                SslMode::LetsEncrypt,
                "Let's Encrypt",
                "Trusted certificate via certbot. Requires public DNS, ports 80/443, and an email.",
            );
            if self.input.manage.ssl == SslMode::LetsEncrypt {
                ui.horizontal(|ui| {
                    ui.label("Email");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.input.manage.email)
                            .hint_text("admin@example.com")
                            .desired_width(320.0),
                    );
                });
            }
            ui.add_space(8.0);
            let valid = self.input.manage.ssl == SslMode::SelfSigned
                || gopanel_core::service::is_email(self.input.manage.email.trim());
            if ui
                .add_enabled(
                    valid && !self.bus.loading.contains("site.ssl"),
                    egui::Button::new("Update SSL")
                        .fill(ui.visuals().selection.bg_fill)
                        .corner_radius(8),
                )
                .clicked()
            {
                let mode = self.input.manage.ssl;
                let email = self.input.manage.email.clone();
                let target = host.clone();
                let site = site.clone();
                self.ask_confirm(
                    "Update SSL",
                    format!(
                        "Reconfigure HTTPS for {} as {}? The web server will reload, and Let's Encrypt requires public DNS.",
                        site.domain,
                        mode.label()
                    ),
                    move |app, ctx| {
                        app.spawn_site_ssl(ctx, target, site, mode, email);
                    },
                );
            }
        });

        ui.add_space(10.0);
        let p = theme::palette_for(ui);
        egui::Frame::new()
            .fill(p.danger.gamma_multiply(0.06))
            .stroke(egui::Stroke::new(1.0, p.danger.gamma_multiply(0.35)))
            .corner_radius(10)
            .inner_margin(16)
            .show(ui, |ui| {
                theme::section_label(ui, "Danger zone");
                ui.checkbox(
                    &mut self.input.manage.delete_files,
                    egui::RichText::new(format!("Also delete files in {}", site.directory))
                        .size(crate::theme::fs(ui, 11.5)),
                );
                ui.add_space(8.0);
                if theme::danger_button(ui, "Delete website").clicked() {
                    self.confirm_delete_with_files(
                        host.clone(),
                        site.clone(),
                        self.input.manage.delete_files,
                    );
                }
            });

        self.tag_output(ui, "site.ssl");
        self.tag_output(ui, "site.delete");
    }

    fn confirm_delete(&mut self, host: gopanel_core::Host, site: Site) {
        self.confirm_delete_with_files(host, site, false);
    }

    fn confirm_delete_with_files(
        &mut self,
        host: gopanel_core::Host,
        site: Site,
        delete_files: bool,
    ) {
        let message = if delete_files {
            format!(
                "Delete site {} and permanently remove {}? This cannot be undone.",
                site.domain, site.directory
            )
        } else {
            format!(
                "Delete site {}? The vhost, SSL configuration, and Node service will be removed. Files at {} are kept.",
                site.domain, site.directory
            )
        };
        self.ask_confirm("Delete website", message, move |app, ctx| {
            app.spawn_site_delete(ctx, host, site, delete_files);
        });
    }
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

fn ssl_choice(
    ui: &mut egui::Ui,
    value: &mut SslMode,
    mode: SslMode,
    title: &str,
    description: &str,
) {
    ui.horizontal(|ui| {
        ui.radio_value(value, mode, "");
        ui.vertical(|ui| {
            ui.label(
                egui::RichText::new(title)
                    .size(crate::theme::fs(ui, 12.0))
                    .strong(),
            );
            ui.label(
                egui::RichText::new(description)
                    .size(crate::theme::fs(ui, 10.5))
                    .weak(),
            );
        });
    });
}

fn kind_label(kind: &str) -> &str {
    SiteKind::from_id(kind).map(SiteKind::label).unwrap_or(kind)
}

fn ssl_label(ssl: &str) -> &str {
    SslMode::from_id(ssl).map(SslMode::label).unwrap_or(ssl)
}

fn join_remote(subdir: &str, name: &str) -> String {
    if subdir.is_empty() {
        name.to_string()
    } else {
        format!("{subdir}/{name}")
    }
}

fn parent_dir(subdir: &str) -> String {
    subdir
        .rsplit_once('/')
        .map(|(parent, _)| parent.to_string())
        .unwrap_or_default()
}

fn format_size(size: u64) -> String {
    if size >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", size as f64 / 1024.0 / 1024.0 / 1024.0)
    } else if size >= 1024 * 1024 {
        format!("{:.1} MB", size as f64 / 1024.0 / 1024.0)
    } else if size >= 1024 {
        format!("{:.1} KB", size as f64 / 1024.0)
    } else {
        format!("{size} B")
    }
}

fn download_path(directory: &str, name: &str) -> String {
    let directory = directory.trim();
    let directory = if directory.is_empty() {
        "~/Downloads"
    } else {
        directory
    };
    let path = PathBuf::from(expand_home(directory)).join(name);
    path.to_string_lossy().to_string()
}

fn expand_home(path: &str) -> String {
    if path == "~" {
        return std::env::var("HOME").unwrap_or_else(|_| ".".into());
    }
    if let Some(rest) = path.strip_prefix("~/")
        && let Ok(home) = std::env::var("HOME")
    {
        return format!("{home}/{rest}");
    }
    path.to_string()
}
