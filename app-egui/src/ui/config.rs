//! Importar y exportar la configuración, y contraseñas por servidor.
use crate::core::i18n::{fill, tr};
use super::{icons::{self, Glyph}, tree::server_heading, App};
use crate::core::{
    config::{Config, Parts},
    store::{self, ServerKey},
    templates::Templates,
};
use anyhow::{Context as _, Result};
use eframe::egui;

/// Archivo leído, a la espera de confirmar.
pub struct Import {
    file: String,
    config: Config,
    parts: Parts,
}

/// Una contraseña para todas las bases de un usuario en un servidor.
struct Entry {
    label: String,
    ids: Vec<i64>,
    password: String,
}

pub struct Passwords(Vec<Entry>);

impl App {
    pub(super) fn config_menu(&mut self, ui: &mut egui::Ui) {
        let menu = ui.menu_button(icons::padded(tr("Configuración")), |ui| {
            if ui.button(tr("Importar…")).clicked() {
                ui.close_menu();
                self.pick_import();
            }
            if ui.button(tr("Exportar…")).clicked() {
                ui.close_menu();
                self.export_config();
            }
            ui.separator();
            if ui.button(tr("Contraseñas por servidor…")).clicked() {
                ui.close_menu();
                self.ask_passwords(None, None);
            }
            ui.separator();
            ui.menu_button(tr("Idioma"), |ui| {
                let current = self.store.setting("language").ok().flatten().unwrap_or_default();
                for (code, name) in [("", tr("Del sistema")), ("es", "Español"), ("en", "English")] {
                    if ui.radio(current == code, name).clicked() {
                        ui.close_menu();
                        let saved = self.store.set_setting("language", code);
                        if self.report(saved).is_some() {
                            self.status = tr("El idioma cambia al volver a abrir SQLManager.").into();
                            self.toasts.push(&self.status, false);
                        }
                    }
                }
            });
            ui.separator();
            if ui.button(tr("Buscar actualizaciones…")).clicked() {
                ui.close_menu();
                self.check_updates(true);
            }
            if ui.button(tr("Acerca de SQLManager")).clicked() {
                ui.close_menu();
                self.about = true;
            }
        });
        icons::decorate(ui, &menu.response, Glyph::Gear);
    }

    pub(super) fn pick_import(&mut self) {
        let dialog = rfd::FileDialog::new().add_filter(tr("Configuración (.json o .reg)"), &["json", "reg"]);
        let Some(path) = dialog.pick_file() else { return };
        let read = std::fs::read(&path)
            .with_context(|| fill(tr("No se puede leer {}"), &[&path.display()]))
            .and_then(|bytes| Config::read(&bytes));
        if let Some(config) = self.report(read) {
            let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let parts = Parts { connections: true, templates: true, favorites: true, settings: true, queries: true };
            self.import = Some(Import { file, config, parts });
        }
    }

    pub(super) fn export_config(&mut self) {
        let dialog = rfd::FileDialog::new().set_file_name("SQLManager-config.json").add_filter("JSON", &["json"]);
        let Some(path) = dialog.save_file() else { return };
        // Las pestañas abiertas se exportan como están ahora.
        self.save_session();
        let written = Config::current(&self.store).and_then(|c| {
            std::fs::write(&path, c.to_json()?)?;
            Ok(c.connections.len())
        });
        if let Some(count) = self.report(written) {
            self.status = fill(tr("Exportadas {} conexiones a {} (sin contraseñas)"), &[&count, &path.display()]);
        }
    }

    /// `only` limita a un servidor; `ids`, a esas conexiones.
    pub(super) fn ask_passwords(&mut self, only: Option<ServerKey>, ids: Option<&[i64]>) {
        let mut entries = Vec::new();
        for (key, list) in store::by_server(&self.profiles) {
            if only.as_ref().is_some_and(|o| *o != key) {
                continue;
            }
            let mut users: Vec<&str> = list.iter().map(|p| p.user.as_str()).collect();
            users.sort_unstable();
            users.dedup();
            for user in users {
                let chosen: Vec<i64> = list
                    .iter()
                    .filter(|p| p.user == user && ids.is_none_or(|ids| ids.contains(&p.id)))
                    .map(|p| p.id)
                    .collect();
                if !chosen.is_empty() {
                    let label = format!("{user} @ {}", server_heading(&key, &list));
                    entries.push(Entry { label, ids: chosen, password: String::new() });
                }
            }
        }
        if !entries.is_empty() {
            self.server_passwords = Some(Passwords(entries));
        }
    }

    fn apply_import(&mut self, import: &Import) -> Result<()> {
        let summary = import.config.apply(&self.store, import.parts)?;
        self.profiles = self.store.profiles()?;
        if import.parts.templates {
            if let Some(saved) = self.store.setting("templates")? {
                self.templates = Templates::from_json(&saved).unwrap_or_default();
            }
        }
        if import.parts.favorites {
            if let Some(saved) = self.store.setting("favorites")? {
                self.writing.list = crate::core::favorites::from_json(&saved);
            }
        }
        if import.parts.settings {
            self.apply_settings()?;
        }
        let tabs = self.editor.import(summary.queries);
        let windows = self.editor.import_objects(summary.windows);
        self.save_session();
        self.status = fill(tr("Importado: {} conexiones nuevas ({} ya estaban), {} consultas, {} fichas, {} plantillas, {} favoritos"), &[&summary.added.len(), &summary.existing, &tabs, &windows, &summary.templates, &summary.favorites]);
        self.ask_passwords(None, Some(&summary.added));
        Ok(())
    }

    pub(super) fn config_ui(&mut self, ctx: &egui::Context) {
        self.import_ui(ctx);
        self.passwords_ui(ctx);
    }

    fn import_ui(&mut self, ctx: &egui::Context) {
        let Some(import) = &mut self.import else { return };
        let existing = import.config.already_saved(&self.profiles);
        let (mut open, mut accept, mut cancel) = (true, false, false);
        egui::Window::new(tr("Importar configuración")).open(&mut open).collapsible(false).show(ctx, |ui| {
            let (c, p) = (&import.config, &mut import.parts);
            ui.label(&import.file);
            ui.add_space(4.0);
            let total = c.connections.len();
            let label = fill(tr("Conexiones: {} ({} ya registradas: se conservan y reciben lo suyo)"), &[&total, &existing]);
            ui.add_enabled(total > 0, egui::Checkbox::new(&mut p.connections, label));
            let (queries, windows) = (c.queries.len(), c.windows.len());
            let label = fill(tr("Consultas y ventanas: {} pestañas y {} fichas (se añaden a las que haya)"), &[&queries, &windows]);
            ui.add_enabled(queries + windows > 0, egui::Checkbox::new(&mut p.queries, label));
            let templates = c.templates.as_ref().map_or(0, |t| t.list.len());
            let label = fill(tr("Plantillas de teclado: {} (sustituyen a las de igual abreviatura)"), &[&templates]);
            ui.add_enabled(templates > 0, egui::Checkbox::new(&mut p.templates, label));
            let label = fill(tr("Consultas favoritas: {}"), &[&c.favorites.len()]);
            ui.add_enabled(!c.favorites.is_empty(), egui::Checkbox::new(&mut p.favorites, label));
            ui.add_enabled(!c.settings.is_empty(), egui::Checkbox::new(&mut p.settings, tr("Preferencias")));
            for note in &c.notes {
                ui.colored_label(ui.visuals().warn_fg_color, note);
            }
            ui.separator();
            ui.horizontal(|ui| {
                accept = ui.button(tr("Importar")).clicked();
                cancel = ui.button(tr("Cancelar")).clicked();
            });
        });
        if accept {
            if let Some(import) = self.import.take() {
                let applied = self.apply_import(&import);
                self.report(applied);
            }
        } else if cancel || !open {
            self.import = None;
        }
    }

    fn passwords_ui(&mut self, ctx: &egui::Context) {
        let Some(passwords) = &mut self.server_passwords else { return };
        let (mut open, mut save, mut cancel) = (true, false, false);
        egui::Window::new(tr("Contraseñas por servidor")).open(&mut open).collapsible(false).show(ctx, |ui| {
            ui.label(tr("Se guardan en el llavero. Las casillas vacías no cambian nada."));
            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                egui::Grid::new("server-passwords").num_columns(3).striped(true).show(ui, |ui| {
                    for e in &mut passwords.0 {
                        ui.label(&e.label);
                        ui.weak(fill(tr("{} bases"), &[&e.ids.len()]));
                        ui.add(egui::TextEdit::singleline(&mut e.password).password(true).desired_width(200.0));
                        ui.end_row();
                    }
                });
            });
            ui.separator();
            ui.horizontal(|ui| {
                save = ui.button(tr("Guardar")).clicked();
                cancel = ui.button(tr("Cerrar")).clicked();
            });
        });
        if save {
            if let Some(passwords) = self.server_passwords.take() {
                let chosen: Vec<(i64, String)> = passwords
                    .0
                    .into_iter()
                    .filter(|e| !e.password.is_empty())
                    .flat_map(|e| e.ids.into_iter().map(move |id| (id, e.password.clone())))
                    .collect();
                let saved = store::save_passwords(&chosen);
                if self.report(saved).is_some() {
                    for (id, _) in &chosen {
                        // La próxima conexión lee la nueva del llavero.
                        self.passwords.remove(id);
                    }
                    self.status = fill(tr("Contraseña guardada en {} conexiones"), &[&chosen.len()]);
                }
            }
        } else if cancel || !open {
            self.server_passwords = None;
        }
    }
}
