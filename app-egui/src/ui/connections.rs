//! Edición, prueba, apertura y eliminación de conexiones registradas.
use crate::core::i18n::{fill, tr};
use super::{forms, App, Link};
use crate::core::{catalog, db::Session, store::{self, Profile}};
use eframe::egui;

#[derive(Default, Clone, Copy, PartialEq)]
enum Page {
    #[default]
    Connection,
    Options,
    Ssl,
    Ssh,
    Data,
}

/// Contraseñas de una conexión.
#[derive(Default, Clone)]
pub struct Secrets {
    pub database: String,
    pub ssh: String,
}

#[derive(Default)]
pub struct Dialog {
    open: bool,
    /// Distingue aperturas, para descartar pruebas de un diálogo anterior.
    id: u64,
    page: Page,
    profile: Profile,
    secrets: Secrets,
    remember: bool,
    confirm_delete: bool,
    testing: bool,
    message: String,
    /// Bases del servidor, tras una prueba correcta.
    databases: Vec<String>,
}

impl App {
    /// Contraseñas de esta ejecución o, si no hay, las del llavero.
    pub(super) fn secrets(&self, id: i64) -> anyhow::Result<Secrets> {
        if let Some(s) = self.passwords.get(&id) {
            return Ok(s.clone());
        }
        if id == 0 {
            return Ok(Secrets::default());
        }
        Ok(Secrets { database: store::load_password(id)?, ssh: store::load_ssh_secret(id)? })
    }

    /// Guarda en memoria y, si `remember`, en el llavero.
    pub(super) fn keep_secrets(&mut self, id: i64, secrets: &Secrets, remember: bool) -> anyhow::Result<()> {
        self.passwords.insert(id, secrets.clone());
        let pick = |s: &str| if remember { s.to_string() } else { String::new() };
        store::save_password(id, &pick(&secrets.database))?;
        store::save_ssh_secret(id, &pick(&secrets.ssh))
    }

    pub(super) fn edit_connection(&mut self, profile: Profile) {
        let secrets = self.secrets(profile.id);
        let secrets = self.report(secrets).unwrap_or_default();
        let stored = store::load_password(profile.id).and_then(|a| Ok((a, store::load_ssh_secret(profile.id)?)));
        let remember = self.report(stored).is_some_and(|(a, b)| !a.is_empty() || !b.is_empty());
        self.next_epoch += 1;
        self.dialog = Dialog { open: true, id: self.next_epoch, profile, secrets, remember, ..Default::default() };
    }

    fn test_connection(&mut self) {
        let d = &mut self.dialog;
        d.testing = true;
        d.message = tr("Probando…").into();
        let id = d.id;
        let (profile, secrets) = (d.profile.clone(), d.secrets.clone());
        self.spawn(
            async move {
                let session = Session::open(profile, secrets.database, secrets.ssh).await?;
                let databases = catalog::databases(&session.meta).await?;
                anyhow::Ok((session.version_text(), databases))
            },
            move |app, result| {
                let d = &mut app.dialog;
                if d.id != id {
                    return;
                }
                d.testing = false;
                match result {
                    Ok((version, databases)) => {
                        d.message = fill(tr("Conexión correcta: PostgreSQL {}"), &[&version]);
                        d.databases = databases;
                    }
                    Err(e) => d.message = format!("{e:#}"),
                }
            },
        );
    }

    pub(super) fn connections_ui(&mut self, ctx: &egui::Context) {
        if !self.dialog.open {
            return;
        }
        let mut open = true;
        let (mut test, mut save, mut connect, mut delete, mut cancel) = (false, false, false, false, false);
        egui::Window::new(tr("Registro de la base de datos"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(640.0);
                let d = &mut self.dialog;
                // Alto fijo: el separador vertical ocuparía todo el disponible.
                ui.allocate_ui(egui::vec2(640.0, 290.0), |ui| {
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(130.0);
                            for (page, name) in [
                                (Page::Connection, tr("Conexión")),
                                (Page::Options, tr("Opciones")),
                                (Page::Ssl, "SSL"),
                                (Page::Ssh, tr("Túnel")),
                            (Page::Data, tr("Datos")),
                            ] {
                                ui.selectable_value(&mut d.page, page, name);
                            }
                        });
                        ui.separator();
                        ui.vertical(|ui| {
                            ui.set_min_height(250.0);
                            page(ui, d, &self.profiles);
                        });
                    });
                });
                if !d.message.is_empty() {
                    ui.separator();
                    ui.label(&d.message);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    test = ui.add_enabled(!d.testing, egui::Button::new(tr("Probar conexión"))).clicked();
                    if d.confirm_delete {
                        delete = ui.button(tr("Confirmar eliminación")).clicked();
                    } else if ui.button(tr("Eliminar")).clicked() {
                        d.confirm_delete = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        cancel = ui.button(tr("Cancelar")).clicked();
                        connect = ui.button(tr("Guardar y conectar")).clicked();
                        save = ui.button(tr("Guardar")).clicked();
                    });
                });
            });
        self.dialog.open = open && !cancel;

        if test {
            self.test_connection();
        }
        if save {
            if let Some(id) = self.save_dialog() {
                self.status = if self.links.contains_key(&id) {
                    tr("Guardado. Los datos de conexión se aplican al reconectar").into()
                } else {
                    tr("Conexión guardada").into()
                };
                self.dialog = Dialog::default();
            }
        }
        if connect {
            if let Some(id) = self.save_dialog() {
                self.disconnect(id);
                self.dialog = Dialog::default();
                self.connect(id);
            }
        }
        if delete && self.unregister(self.dialog.profile.id) {
            self.status = tr("Registro eliminado").into();
        }
    }

    pub(super) fn reload_profiles(&mut self) {
        let profiles = self.store.profiles();
        if let Some(p) = self.report(profiles) {
            self.profiles = p;
        }
    }

    fn save_dialog(&mut self) -> Option<i64> {
        let (mut profile, secrets, remember) =
            (self.dialog.profile.clone(), self.dialog.secrets.clone(), self.dialog.remember);
        let saved = self.store.save_profile(&profile);
        let id = self.report(saved)?;
        self.dialog.profile.id = id;
        profile.id = id;
        // El alias del servidor es común a todas sus bases.
        let aliased = self.store.set_host_alias(&profile);
        let kept = aliased
            .and_then(|_| self.keep_secrets(id, &secrets, remember));
        self.reload_profiles();
        self.report(kept)?;
        Some(id)
    }

    /// Quita el registro y sus contraseñas; la base de datos no se toca.
    pub(super) fn unregister(&mut self, id: i64) -> bool {
        self.disconnect(id);
        let result = store::save_password(id, "")
            .and_then(|_| store::save_ssh_secret(id, ""))
            .and_then(|_| self.store.delete_profile(id));
        if self.report(result).is_none() {
            return false;
        }
        // SQLite puede reutilizar el id: nada debe seguir apuntando a él.
        self.passwords.remove(&id);
        self.editor.forget(id);
        if self.dialog.profile.id == id {
            self.dialog = Dialog::default();
        }
        self.reload_profiles();
        true
    }

    pub(super) fn connect(&mut self, id: i64) {
        if self.links.contains_key(&id) {
            return;
        }
        let Some(profile) = self.profile(id).cloned() else { return };
        let secrets = self.secrets(id);
        let Some(secrets) = self.report(secrets) else { return };
        self.next_epoch += 1;
        self.links.insert(id, Link { epoch: self.next_epoch, session: None, objects: Default::default(), symbols: Default::default() });
        self.status = fill(tr("Conectando a {}…"), &[&profile.name]);
        self.tree.reveal_base(id);
        let task = Session::open(profile, secrets.database, secrets.ssh);
        self.spawn_for(id, task, move |app, result| match result {
            Ok(session) => {
                app.status = fill(tr("Conectado a PostgreSQL {}"), &[&session.version_text()]);
                if let Some(link) = app.links.get_mut(&id) {
                    link.session = Some(session);
                }
                app.active = Some(id);
                let remembered = app.store.add_recent(id);
                app.report(remembered);
                app.load_schemas(id);
                app.editor.connected(id);
                app.tree.reveal_base(id);
                app.reload_objects(id);
            }
            Err(e) => {
                app.links.remove(&id);
                // Se ofrece corregir los datos (p. ej. la contraseña).
                if let Some(profile) = app.profile(id).cloned() {
                    app.edit_connection(profile);
                    app.dialog.message = format!("{e:#}");
                }
                app.status = format!("{e:#}");
            }
        });
    }
}

fn page(ui: &mut egui::Ui, d: &mut Dialog, profiles: &[Profile]) {
    let p = &mut d.profile;
    match d.page {
        Page::Connection => {
            egui::Grid::new("registration").num_columns(2).show(ui, |ui| {
                let field = |ui: &mut egui::Ui, label: &str, value: &mut String| {
                    ui.label(label);
                    ui.add(egui::TextEdit::singleline(value).desired_width(330.0));
                    ui.end_row();
                };
                ui.label(tr("Servidor"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut p.host).desired_width(230.0));
                    ui.label(tr("Puerto"));
                    ui.add(egui::DragValue::new(&mut p.port).range(1..=65535));
                });
                ui.end_row();
                field(ui, tr("Usuario"), &mut p.user);
                ui.label(tr("Contraseña"));
                ui.add(egui::TextEdit::singleline(&mut d.secrets.database).password(true).desired_width(330.0));
                ui.end_row();
                ui.label(tr("Base de datos"));
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut p.database).desired_width(280.0));
                    ui.add_enabled_ui(!d.databases.is_empty(), |ui| {
                        ui.menu_button(tr("Lista"), |ui| {
                            for name in &d.databases {
                                if ui.button(name).clicked() {
                                    p.database = name.clone();
                                    ui.close_menu();
                                }
                            }
                        })
                        .response
                        .on_disabled_hover_text(tr("Pruebe la conexión para ver la lista"));
                    });
                });
                ui.end_row();
                field(ui, tr("Alias del servidor"), &mut p.host_alias);
                ui.label("");
                ui.checkbox(&mut d.remember, tr("Guardar contraseñas en el llavero"));
                ui.end_row();
            });
        }
        Page::Options => {
            ui.checkbox(&mut p.show_system, tr("Mostrar objetos del sistema"));
        }
        Page::Ssl => {
            ui.horizontal(|ui| {
                ui.label(tr("Modo SSL"));
                forms::ssl_mode(ui, &mut p.ssl_mode);
            });
            ui.weak(match p.ssl_mode.as_str() {
                "disable" => tr("Sin cifrado."),
                "prefer" => tr("Cifra si el servidor lo admite; no verifica su identidad."),
                "require" => tr("Exige cifrado; no verifica la identidad del servidor."),
                _ => tr("Exige cifrado y verifica el certificado y el nombre del servidor."),
            });
        }
        Page::Ssh => forms::ssh(ui, p, &mut d.secrets.ssh, profiles),
        Page::Data => forms::data(ui, p),
    }
}
