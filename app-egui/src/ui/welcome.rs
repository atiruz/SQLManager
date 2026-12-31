//! Pantalla de bienvenida: ocupa el lugar del editor mientras no hay ninguna
//! conexión abierta.
use crate::core::i18n::{fill, tr};
use super::{colors, icons::{self, Glyph}};
use super::App;
use eframe::egui;

impl App {
    /// ¿Toca mostrar la bienvenida en lugar del editor?
    pub(super) fn welcoming(&self) -> bool {
        // Una ventana de administración ocupa el lugar de la bienvenida.
        !self.links.values().any(|l| l.session.is_some()) && self.editor.active_panel().is_none()
    }

    pub(super) fn welcome_ui(&mut self, ctx: &egui::Context) {
        let recent = self.store.recent();
        let recent = self.report(recent).unwrap_or_default();
        let (mut connect, mut register, mut history, mut manage) = (None, false, false, false);
        let mut import = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.heading(egui::RichText::new("SQLManager").size(30.0));
                    ui.label(tr("Consultas, datos y análisis para PostgreSQL"));
                    ui.weak(fill(tr("Versión {} · rev. {} · servidores PostgreSQL 10 o posteriores"), &[&env!("CARGO_PKG_VERSION"), &crate::core::REVISION]));
                });
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    register = icons::button(ui, Glyph::Plus, tr("Registrar base o servidor")).clicked();
                    manage = ui
                        .add_enabled(!self.profiles.is_empty(), egui::Button::new(tr("Administrar registros…")))
                        .clicked();
                    history = icons::button(ui, Glyph::Clock, tr("Historial")).clicked();
                    import = icons::button(ui, Glyph::Download, tr("Importar configuración")).clicked();
                });

                ui.add_space(18.0);
                ui.strong(tr("Últimas conexiones"));
                if self.profiles.is_empty() {
                    ui.label(tr("Todavía no hay conexiones. Registre una base o un servidor para empezar."));
                } else if recent.is_empty() {
                    ui.label(tr("Aún no se ha conectado a ninguna base. Elija una en el árbol con doble clic."));
                }
                egui::Grid::new("welcome-connections").num_columns(3).striped(true).spacing([18.0, 6.0]).show(ui, |ui| {
                    for p in recent.iter().filter_map(|&id| self.profile(id)) {
                        let name = p.name.clone();
                        let shown = ui.label(icons::padded(&name));
                        let color = colors::of(&self.colors, p).unwrap_or(ui.visuals().text_color());
                        icons::paint_at(ui, &shown, Glyph::Database, 2.0, color);
                        ui.weak(&p.user);
                        // Un enlace sin sesión es una conexión en curso.
                        if self.links.contains_key(&p.id) {
                            ui.spinner();
                        } else if icons::button(ui, Glyph::Play, tr("Conectar")).clicked() {
                            connect = Some(p.id);
                        }
                        ui.end_row();
                    }
                });

                ui.add_space(18.0);
                ui.strong(tr("Para sacarle partido"));
                shortcuts(ui);
                ui.add_space(12.0);
                ui.weak(tr("Las contraseñas se guardan en el llavero del sistema; las conexiones y el historial, en este equipo."));
            });
        });
        if let Some(id) = connect {
            self.connect(id);
        }
        if register {
            self.open_wizard(None);
        }
        if manage {
            self.open_manager(None);
        }
        if import {
            self.pick_import();
        }
        if history {
            self.open_history();
        }
    }

    /// Abre SQL guardado en una consulta de la base activa. No hay consultas
    /// sin conexión: primero hay que conectar.
    pub(super) fn open_saved(&mut self, title: String, sql: String) {
        let connected = |c: &i64| self.session(*c).is_some();
        let Some(conn) = self.editor.current_conn().filter(connected).or(self.active.filter(connected)) else {
            self.status = tr("Conecte una base de datos primero").into();
            self.toasts.push(tr("Conecte una base de datos primero"), true);
            return;
        };
        self.editor.open(title, sql, Some(conn));
    }
}

/// Tabla de atajos, también en «Ayuda».
pub(super) fn shortcuts(ui: &mut egui::Ui) {
    egui::Grid::new("welcome-tips").num_columns(2).spacing([18.0, 4.0]).show(ui, |ui| {
        for (keys, what) in [
            (tr("Doble clic / Enter"), tr("Conectar la base marcada en el árbol")),
            ("F9", tr("Ejecutar la consulta o solo lo seleccionado")),
            ("⌘/Ctrl+N", tr("Nueva consulta")),
        ("⌘/Ctrl+K", tr("Ir a una acción, base u objeto")),
        (tr("Ctrl+Espacio"), tr("Listar columnas u objetos de la base")),
            ("⇧⌘/Ctrl+F", tr("Formatear el SQL")),
            ("⌘/Ctrl+F", tr("Buscar y reemplazar")),
            (tr("⌘/Ctrl+clic"), tr("Abrir el objeto subrayado en el editor")),
            (tr(":nombre"), tr("Parámetro que se pide al ejecutar")),
            (tr("Arrastrar un encabezado"), tr("Agrupar los resultados por esa columna")),
        ] {
            ui.monospace(keys);
            ui.label(what);
            ui.end_row();
        }
    });
}
