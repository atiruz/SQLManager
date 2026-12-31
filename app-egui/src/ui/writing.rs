//! Ayudas para escribir consultas: parámetros, buscar y reemplazar, favoritas
//! y formato.
use crate::core::i18n::{fill, tr};
use super::App;
use crate::core::{
    favorites::{self, Favorite},
    find, format,
    params::{self, Value},
};
use eframe::egui::{self, Key, Modifiers};
use std::collections::HashMap;

/// Lo que se quería hacer con la consulta al pedir sus parámetros.
#[derive(Clone, Copy)]
pub enum Pending {
    Run,
    Plan(bool),
    Export,
}

struct Ask {
    action: Pending,
    tab: u64,
    sql: String,
    names: Vec<String>,
}

#[derive(Default)]
struct Find {
    text: String,
    with: String,
    focus: bool,
}

#[derive(Default)]
pub struct Writing {
    ask: Option<Ask>,
    /// Últimos valores escritos, por nombre.
    values: HashMap<String, Value>,
    find: Option<Find>,
    pub list: Vec<Favorite>,
    /// Ventana de favoritas: nombre para guardar y filtro.
    window: Option<(String, String)>,
}

impl App {
    /// Si la consulta tiene `:parámetros` los pide antes; si no, la lanza.
    pub(super) fn launch(&mut self, action: Pending) {
        let sql = self.editor.current_sql();
        let names = params::names(&sql);
        if names.is_empty() {
            self.perform(action, sql);
        } else if let Some(tab) = self.editor.current_query() {
            self.writing.ask = Some(Ask { action, tab, sql, names });
        }
    }

    fn perform(&mut self, action: Pending, sql: String) {
        match action {
            Pending::Run => self.execute(sql),
            Pending::Plan(run_it) => self.explain(sql, run_it),
            Pending::Export => {
                if let Some(conn) = self.editor.current_conn() {
                    self.export_query(conn, sql);
                }
            }
        }
    }

    pub(super) fn params_ui(&mut self, ctx: &egui::Context) {
        let Some(ask) = &self.writing.ask else { return };
        let (mut run, mut close) = (false, false);
        let values = &mut self.writing.values;
        egui::Window::new(tr("Parámetros de la consulta"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                egui::Grid::new("params").num_columns(4).show(ui, |ui| {
                    for name in &ask.names {
                        let v = values.entry(name.clone()).or_default();
                        ui.label(name);
                        let field = ui.add_enabled(!v.null, egui::TextEdit::singleline(&mut v.text).min_size(egui::vec2(220.0, 0.0)));
                        run |= field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        ui.checkbox(&mut v.null, "NULL");
                        ui.checkbox(&mut v.raw, tr("sin comillas"))
                            .on_hover_text(tr("Se inserta tal cual; por ejemplo para una lista o un nombre de columna"));
                        ui.end_row();
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    run |= ui.button(tr("Ejecutar")).clicked();
                    close = ui.button(tr("Cancelar")).clicked() || ui.input(|i| i.key_pressed(Key::Escape));
                });
            });
        if run {
            if let Some(ask) = self.writing.ask.take() {
                // La pestaña pudo cambiar mientras se escribían los valores.
                self.editor.activate(ask.tab);
                let sql = params::apply(&ask.sql, &self.writing.values);
                self.perform(ask.action, sql);
            }
        } else if close {
            self.writing.ask = None;
        }
    }

    pub(super) fn toggle_find(&mut self) {
        self.writing.find = match self.writing.find.take() {
            Some(_) => None,
            None => Some(Find { focus: true, ..Default::default() }),
        };
    }

    pub(super) fn format_current(&mut self) {
        let Some((sql, selection)) = self.editor.text_and_selection() else { return };
        let (a, b) = selection;
        let chosen: String = sql.chars().skip(a).take(b - a).collect();
        let (new, range) = if chosen.trim().is_empty() {
            (format::format(&sql), (0, 0))
        } else {
            let formatted = format::format(&chosen);
            let head: String = sql.chars().take(a).collect();
            let tail: String = sql.chars().skip(b).collect();
            let end = a + formatted.chars().count();
            (format!("{head}{formatted}{tail}"), (a, end))
        };
        self.editor.set_text(new, range);
    }

    /// Atajos y barra de búsqueda, encima del cuadro de SQL.
    pub(super) fn find_ui(&mut self, ui: &mut egui::Ui) {
        let (format_key, find_key, next_key) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::F),
                i.consume_key(Modifiers::COMMAND, Key::F),
                i.consume_key(Modifiers::COMMAND, Key::G),
            )
        });
        if format_key {
            self.format_current();
        }
        if find_key {
            self.toggle_find();
        }
        let Some(bar) = &mut self.writing.find else { return };
        let (mut next, mut previous, mut one, mut all, mut close) = (next_key, false, false, false, false);
        let found = self.editor.text_and_selection().map(|(t, s)| (find::all(&t, &bar.text), t, s));
        let Some((found, text, selection)) = found else { return };
        ui.horizontal_wrapped(|ui| {
            let field = ui.add(egui::TextEdit::singleline(&mut bar.text).hint_text(tr("Buscar")).desired_width(180.0));
            if std::mem::take(&mut bar.focus) {
                field.request_focus();
            }
            next |= field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            close |= field.has_focus() && ui.input(|i| i.key_pressed(Key::Escape));
            previous = ui.button("<").on_hover_text(tr("Anterior")).clicked();
            next |= ui.button(">").on_hover_text(tr("Siguiente (⌘/Ctrl+G)")).clicked();
            ui.weak(fill(tr("{} coincidencias"), &[&found.len()]));
            ui.add(egui::TextEdit::singleline(&mut bar.with).hint_text(tr("Reemplazar por")).desired_width(180.0));
            one = ui.add_enabled(!found.is_empty(), egui::Button::new(tr("Reemplazar"))).clicked();
            all = ui.add_enabled(!found.is_empty(), egui::Button::new(tr("Todo"))).clicked();
            close |= ui.button("×").clicked();
        });
        let length = bar.text.chars().count();
        let current = found.iter().copied().find(|&s| selection == (s, s + length));
        let after = |from: usize| found.iter().copied().find(|&s| s >= from).or_else(|| found.first().copied());
        if all {
            let new = find::replace(&text, &found, length, &bar.with);
            self.editor.set_text(new, (0, 0));
        } else if one {
            match current {
                Some(start) => {
                    let new = find::replace(&text, &[start], length, &bar.with);
                    let end = start + bar.with.chars().count();
                    self.editor.set_text(new, (start, end));
                }
                None => next = true,
            }
        }
        if next {
            if let Some(s) = after(selection.1) {
                self.editor.select(s, s + length);
            }
        } else if previous {
            let before = found.iter().rev().copied().find(|&s| s < selection.0).or_else(|| found.last().copied());
            if let Some(s) = before {
                self.editor.select(s, s + length);
            }
        }
        if close {
            self.writing.find = None;
        }
    }

    pub(super) fn open_favorites(&mut self) {
        self.writing.window = Some(Default::default());
    }

    fn save_favorites(&mut self) {
        let saved = self.store.set_setting("favorites", &favorites::to_json(&self.writing.list));
        self.report(saved);
    }

    pub(super) fn favorites_ui(&mut self, ctx: &egui::Context) {
        let Some((name, filter)) = &mut self.writing.window else { return };
        let (mut open, mut save, mut insert, mut remove) = (true, false, None, None);
        let list = &self.writing.list;
        egui::Window::new(tr("Consultas favoritas")).open(&mut open).default_width(520.0).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(name).hint_text(tr("Nombre")).desired_width(240.0));
                save = ui
                    .add_enabled(!name.trim().is_empty(), egui::Button::new(tr("Guardar la consulta actual")))
                    .on_hover_text(tr("La selección o, si no hay, toda la pestaña"))
                    .clicked();
            });
            ui.separator();
            ui.add(egui::TextEdit::singleline(filter).hint_text(tr("Filtrar")).desired_width(f32::INFINITY));
            let needle = filter.to_lowercase();
            egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                for f in list.iter().filter(|f| {
                    f.name.to_lowercase().contains(&needle) || f.sql.to_lowercase().contains(&needle)
                }) {
                    ui.horizontal(|ui| {
                        if ui.button(tr("Abrir")).clicked() {
                            insert = Some(f.clone());
                        }
                        if ui.button(tr("Eliminar")).clicked() {
                            remove = Some(f.name.clone());
                        }
                        ui.label(&f.name).on_hover_text(&f.sql);
                    });
                }
                if list.is_empty() {
                    ui.weak(tr("Aún no hay favoritas."));
                }
            });
        });
        if save {
            let favorite = Favorite { name: name.trim().to_string(), sql: self.editor.current_sql() };
            name.clear();
            favorites::put(&mut self.writing.list, favorite);
            self.save_favorites();
        }
        if let Some(name) = remove {
            self.writing.list.retain(|f| f.name != name);
            self.save_favorites();
        }
        if let Some(f) = insert {
            self.open_saved(f.name, f.sql);
        }
        if !open {
            self.writing.window = None;
        }
    }
}
