//! Administrador de registros: qué bases de cada servidor están registradas,
//! y edición o baja de un servidor completo.
use crate::core::i18n::{fill, tr};
use super::{connections::Secrets, forms, tree::server_heading, App};
use crate::core::{
    catalog,
    db::Session,
    store::{self, Profile, ServerKey},
};
use eframe::egui;

struct Row {
    database: String,
    /// Registro existente, si lo hay.
    id: Option<i64>,
    checked: bool,
}

/// Cambios comunes a todas las bases de un servidor.
struct ServerEdit {
    before: Profile,
    after: Profile,
    /// Vacías: se conservan las actuales.
    secrets: Secrets,
    remember: bool,
}

#[derive(Default)]
pub struct Manager {
    key: ServerKey,
    /// Distingue consultas, para descartar respuestas antiguas.
    request: u64,
    /// Bases que hay en el servidor; `None` si aún no se sabe.
    available: Option<Vec<String>>,
    rows: Vec<Row>,
    loading: bool,
    message: String,
    edit: Option<ServerEdit>,
    confirm_apply: bool,
    confirm_remove: bool,
}

impl Manager {
    /// Una fila por registro y otra por cada base sin registrar.
    fn rebuild(&mut self, list: &[Profile]) {
        let mut rows: Vec<Row> = list
            .iter()
            .map(|p| Row { database: p.database.clone(), id: Some(p.id), checked: true })
            .collect();
        for database in self.available.iter().flatten() {
            if !list.iter().any(|p| &p.database == database) {
                rows.push(Row { database: database.clone(), id: None, checked: false });
            }
        }
        rows.sort_by(|a, b| a.database.to_lowercase().cmp(&b.database.to_lowercase()));
        self.rows = rows;
        self.confirm_apply = false;
    }

    /// El registro existe pero el servidor ya no tiene esa base.
    fn missing(&self, database: &str) -> bool {
        self.available.as_ref().is_some_and(|a| !a.iter().any(|d| d == database))
    }
}

impl App {
    fn group(&self, key: &ServerKey) -> Vec<Profile> {
        self.profiles.iter().filter(|p| &p.server_key() == key).cloned().collect()
    }

    /// Registro que presta los datos de acceso: uno conectado, si lo hay.
    fn reference(&self, list: &[Profile]) -> Option<Profile> {
        list.iter().find(|p| self.session(p.id).is_some()).or(list.first()).cloned()
    }

    pub(super) fn open_manager(&mut self, key: Option<ServerKey>) {
        let Some(key) = key.or_else(|| self.profiles.first().map(Profile::server_key)) else { return };
        let mut manager = Manager { key, ..Default::default() };
        manager.rebuild(&self.group(&manager.key));
        self.manager = Some(manager);
        self.refresh_manager();
    }

    /// Pide al servidor su lista de bases de datos.
    fn refresh_manager(&mut self) {
        let Some(key) = self.manager.as_ref().map(|m| m.key.clone()) else { return };
        let Some(profile) = self.reference(&self.group(&key)) else { return };
        let session = self.session(profile.id);
        let secrets = self.secrets(profile.id);
        let Some(secrets) = self.report(secrets) else { return };
        self.next_epoch += 1;
        let request = self.next_epoch;
        let Some(m) = &mut self.manager else { return };
        m.request = request;
        m.loading = true;
        m.available = None;
        m.message.clear();
        self.spawn(
            async move {
                let session = match session {
                    Some(s) => s,
                    None => Session::open(profile, secrets.database, secrets.ssh).await?,
                };
                catalog::databases(&session.meta).await
            },
            move |app, result| {
                let Some(key) = app.manager.as_ref().filter(|m| m.request == request).map(|m| m.key.clone()) else {
                    return;
                };
                let list = app.group(&key);
                let Some(m) = &mut app.manager else { return };
                m.loading = false;
                match result {
                    Ok(databases) => m.available = Some(databases),
                    Err(e) => m.message = fill(tr("No se pudo leer el servidor: {}"), &[&format!("{:#}", e)]),
                }
                m.rebuild(&list);
            },
        );
    }

    /// Registra las marcadas, quita las desmarcadas .
    fn apply_rows(&mut self) {
        let Some(m) = &self.manager else { return };
        let list = self.group(&m.key);
        let Some(template) = self.reference(&list) else { return };
        let changes: Vec<(Option<i64>, String, bool)> =
            m.rows.iter().map(|r| (r.id, r.database.clone(), r.checked)).collect();
        let secrets = self.secrets(template.id);
        let Some(secrets) = self.report(secrets) else { return };
        let stored = store::load_password(template.id).and_then(|a| Ok((a, store::load_ssh_secret(template.id)?)));
        let remember = self.report(stored).is_some_and(|(a, b)| !a.is_empty() || !b.is_empty());
        let (mut added, mut removed) = (0, 0);
        let mut failed = false;
        // Primero las altas: así el servidor no desaparece a medias.
        for (_, database, _) in changes.iter().filter(|c| c.0.is_none() && c.2) {
            let profile = Profile { id: 0, database: database.clone(), autoconnect: false, ..template.clone() };
            let saved = self.store.save_profile(&profile);
            let Some(id) = self.report(saved) else {
                failed = true;
                break;
            };
            added += 1;
            let kept = self.keep_secrets(id, &secrets, remember);
            failed |= self.report(kept).is_none();
        }
        for (id, _, checked) in &changes {
            let Some(id) = id.filter(|_| !checked) else { continue };
            if self.unregister(id) {
                removed += 1;
            } else {
                failed = true;
            }
        }
        self.reload_profiles();
        if !failed {
            self.status = fill(tr("Registradas: {} · quitadas: {}"), &[&added, &removed]);
        }
        let Some(key) = self.manager.as_ref().map(|m| m.key.clone()) else { return };
        let list = self.group(&key);
        if list.is_empty() {
            self.manager = None;
        } else if let Some(m) = &mut self.manager {
            m.rebuild(&list);
        }
    }

    fn remove_server(&mut self) {
        let Some(key) = self.manager.as_ref().map(|m| m.key.clone()) else { return };
        let mut all = true;
        for p in self.group(&key) {
            all &= self.unregister(p.id);
        }
        if all {
            self.manager = None;
            self.status = tr("Servidor quitado de la lista").into();
        }
    }

    fn save_server(&mut self) {
        let Some(edit) = self.manager.as_mut().and_then(|m| m.edit.take()) else { return };
        let Some(key) = self.manager.as_ref().map(|m| m.key.clone()) else { return };
        let mut new_key = key.clone();
        let mut failed = false;
        let before = self.group(&key);
        for mut p in before.clone() {
            store::apply_server_changes(&mut p, &edit.before, &edit.after);
            let saved = self.store.save_profile(&p);
            if self.report(saved).is_none() {
                failed = true;
                continue;
            }
            new_key = p.server_key();
            if !edit.secrets.database.is_empty() || !edit.secrets.ssh.is_empty() {
                let current = self.secrets(p.id);
                let Some(mut secrets) = self.report(current) else {
                    failed = true;
                    continue;
                };
                if !edit.secrets.database.is_empty() {
                    secrets.database = edit.secrets.database.clone();
                }
                if !edit.secrets.ssh.is_empty() {
                    secrets.ssh = edit.secrets.ssh.clone();
                }
                let kept = self.keep_secrets(p.id, &secrets, edit.remember);
                failed |= self.report(kept).is_none();
            }
        }
        self.reload_profiles();
        if !failed {
            self.status = tr("Servidor guardado. Las conexiones abiertas lo aplican al reconectar").into();
        }
        if let Some(m) = &mut self.manager {
            m.key = new_key;
        }
        self.refresh_manager();
    }

    pub(super) fn manager_ui(&mut self, ctx: &egui::Context) {
        let Some(key) = self.manager.as_ref().map(|m| m.key.clone()) else { return };
        let list = self.group(&key);
        if list.is_empty() {
            self.manager = None;
            return;
        }
        let servers: Vec<(ServerKey, String)> = store::by_server(&self.profiles)
            .into_iter()
            .map(|(k, l)| {
                let heading = server_heading(&k, &l);
                (k, heading)
            })
            .collect();
        let template = self.reference(&list);
        let Some(m) = &mut self.manager else { return };
        // Los registros pueden haber cambiado desde otra ventana.
        let shown: std::collections::BTreeSet<i64> = m.rows.iter().filter_map(|r| r.id).collect();
        if shown != list.iter().map(|p| p.id).collect() {
            m.rebuild(&list);
        }

        let (mut open, mut refresh, mut apply, mut remove, mut save) = (true, false, false, false, false);
        let mut chosen = key.clone();
        let profiles = &self.profiles;
        egui::Window::new(tr("Administrador de registros"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(660.0);
                ui.horizontal(|ui| {
                    ui.label(tr("Servidor"));
                    let current = servers.iter().find(|(k, _)| *k == key).map_or("", |(_, h)| h.as_str());
                    ui.add_enabled_ui(m.edit.is_none(), |ui| {
                        egui::ComboBox::from_id_salt("manager-server").width(320.0).selected_text(current).show_ui(ui, |ui| {
                            for (k, heading) in &servers {
                                ui.selectable_value(&mut chosen, k.clone(), heading);
                            }
                        });
                    });
                });
                ui.separator();
                let mut back = false;
                if let Some(e) = &mut m.edit {
                    egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| server_form(ui, e, profiles));
                    ui.separator();
                    ui.horizontal(|ui| {
                        let ready = !e.after.host.trim().is_empty() && !e.after.user.trim().is_empty();
                        save = ui.add_enabled(ready, egui::Button::new(tr("Guardar servidor"))).clicked();
                        back = ui.button(tr("Volver")).clicked();
                    });
                    if back {
                        m.edit = None;
                    }
                    return;
                }

                ui.horizontal(|ui| {
                    refresh = ui.add_enabled(!m.loading, egui::Button::new(tr("Actualizar lista"))).clicked();
                    if ui.button(tr("Editar servidor…")).clicked() {
                        // Se parte de los datos del registro de referencia.
                        if let Some(p) = &template {
                            m.edit = Some(ServerEdit {
                                before: p.clone(),
                                after: p.clone(),
                                secrets: Secrets::default(),
                                remember: false,
                            });
                        }
                    }
                    if m.confirm_remove {
                        remove = ui.button(fill(tr("Confirmar: quitar {} registros"), &[&list.len()])).clicked();
                        if ui.button(tr("No quitar")).clicked() {
                            m.confirm_remove = false;
                        }
                    } else if ui.button(tr("Quitar servidor…")).clicked() {
                        m.confirm_remove = true;
                    }
                    if m.loading {
                        ui.spinner();
                    }
                });
                if !m.message.is_empty() {
                    ui.colored_label(ui.visuals().warn_fg_color, &m.message);
                }
                let missing: Vec<bool> = m.rows.iter().map(|r| m.missing(&r.database)).collect();
                ui.horizontal(|ui| {
                    if ui.button(tr("Marcar todas")).clicked() {
                        m.rows.iter_mut().zip(&missing).filter(|(_, gone)| !**gone).for_each(|(r, _)| r.checked = true);
                        m.confirm_apply = false;
                    }
                    if ui.button(tr("Desmarcar todas")).clicked() {
                        m.rows.iter_mut().for_each(|r| r.checked = false);
                        m.confirm_apply = false;
                    }
                    if ui.add_enabled(missing.contains(&true), egui::Button::new(tr("Desmarcar inexistentes"))).clicked() {
                        m.rows.iter_mut().zip(&missing).filter(|(_, gone)| **gone).for_each(|(r, _)| r.checked = false);
                        m.confirm_apply = false;
                    }
                });
                egui::ScrollArea::vertical().max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
                    egui::Grid::new("manager-rows").num_columns(2).striped(true).show(ui, |ui| {
                        ui.strong(tr("Registrar"));
                        ui.strong(tr("Base de datos"));
                        ui.end_row();
                        for (r, gone) in m.rows.iter_mut().zip(&missing) {
                            if ui.checkbox(&mut r.checked, "").changed() {
                                m.confirm_apply = false;
                            }
                            if *gone {
                                ui.colored_label(ui.visuals().error_fg_color, fill(tr("{} (ya no existe)"), &[&r.database]));
                            } else {
                                ui.label(&r.database);
                            }
                            ui.end_row();
                        }
                    });
                });
                ui.separator();
                let added = m.rows.iter().filter(|r| r.id.is_none() && r.checked).count();
                let removed: Vec<&str> =
                    m.rows.iter().filter(|r| r.id.is_some() && !r.checked).map(|r| r.database.as_str()).collect();
                if m.confirm_apply {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        fill(tr("Se quitarán de la lista: {}. Las bases no se borran del servidor."), &[&removed.join(", ")]),
                    );
                }
                ui.horizontal(|ui| {
                    let label = if m.confirm_apply { tr("Confirmar cambios") } else { tr("Aplicar cambios") };
                    if ui.button(label).clicked() {
                        if removed.is_empty() || m.confirm_apply {
                            apply = true;
                        } else {
                            m.confirm_apply = true;
                        }
                    }
                    ui.weak(fill(tr("Altas: {} · bajas: {}"), &[&added, &removed.len()]));
                });
            });

        if !open {
            self.manager = None;
        } else if chosen != key {
            self.open_manager(Some(chosen));
        } else if refresh {
            self.refresh_manager();
        } else if apply {
            self.apply_rows();
        } else if remove {
            self.remove_server();
        } else if save {
            self.save_server();
        }
    }
}

fn server_form(ui: &mut egui::Ui, e: &mut ServerEdit, profiles: &[Profile]) {
    ui.weak(tr("Solo lo que cambie se aplica a todas las bases registradas de este servidor."));
    let p = &mut e.after;
    egui::Grid::new("manager-server-fields").num_columns(2).show(ui, |ui| {
        ui.label(tr("Alias del servidor"));
        ui.text_edit_singleline(&mut p.host_alias);
        ui.end_row();
        ui.label(tr("Servidor"));
        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut p.host);
            ui.label(tr("Puerto"));
            ui.add(egui::DragValue::new(&mut p.port).range(1..=65535));
        });
        ui.end_row();
        ui.label(tr("Usuario"));
        ui.text_edit_singleline(&mut p.user);
        ui.end_row();
        ui.label(tr("Contraseña nueva"));
        ui.add(egui::TextEdit::singleline(&mut e.secrets.database).password(true).hint_text(tr("vacía: no cambia")));
        ui.end_row();
        ui.label("SSL");
        forms::ssl_mode(ui, &mut p.ssl_mode);
        ui.end_row();
    });
    ui.checkbox(&mut e.remember, tr("Guardar en el llavero las contraseñas nuevas"));
    ui.separator();
    forms::ssh(ui, p, &mut e.secrets.ssh, profiles);
}
