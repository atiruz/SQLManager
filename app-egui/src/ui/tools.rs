//! Historial, constructor de consultas, carga, exportación, informes y copias.
use crate::core::i18n::{fill, tr};
use super::icons::{self, Glyph};
use crate::core::store::address;
use super::App;
use crate::core::{
    analyze::REPORTS,
    catalog::{Details, SelectSpec},
    store::HistoryEntry,
    excel, transfer::{self, Tool},
};
use eframe::egui;
use std::path::PathBuf;

#[derive(Default)]
pub struct Tools {
    history: Option<History>,
    builder: Option<(i64, Details, SelectSpec)>,
    load: Option<Load>,
    restore: Option<(i64, PathBuf)>,
}

#[derive(Default)]
struct History {
    search: String,
    entries: Vec<HistoryEntry>,
    confirm_clear: bool,
}

struct Load {
    conn: i64,
    schema: String,
    table: String,
    file: Option<PathBuf>,
    delimiter: char,
    /// Hojas del libro elegido, si es una hoja de cálculo.
    sheets: Vec<String>,
    sheet: String,
}

impl App {
    pub(super) fn tools_menu(&mut self, ui: &mut egui::Ui) {
        let menu = ui.menu_button(icons::padded(tr("Análisis")), |ui| {
            for (name, query) in REPORTS {
                if ui.button(*name).clicked() {
                    self.editor.open((*name).into(), (*query).into(), self.active);
                    ui.close_menu();
                }
            }
        });
        icons::decorate(ui, &menu.response, Glyph::Chart);
        let menu = ui.menu_button(icons::padded(tr("Copias")), |ui| {
            if ui.button(tr("Respaldar base de datos…")).clicked() {
                ui.close_menu();
                if let Some(file) = rfd::FileDialog::new().set_file_name("respaldo.dump").save_file() {
                    if let Some(conn) = self.active {
                        self.run_tool(conn, Tool::Backup, file);
                    }
                }
            }
            if ui.button(tr("Restaurar respaldo…")).clicked() {
                ui.close_menu();
                self.tools.restore = self.active.zip(rfd::FileDialog::new().pick_file());
            }
        });
        icons::decorate(ui, &menu.response, Glyph::Disk);
    }

    fn run_tool(&mut self, conn: i64, tool: Tool, file: PathBuf) {
        let Some(session) = self.session(conn) else { return };
        self.working = true;
        self.status = tr("Trabajando…").into();
        // `spawn` y no `spawn_for`: `working` debe apagarse aunque se desconecte.
        self.spawn(async move { transfer::run_tool(&session, tool, &file).await }, move |app, result| {
            app.working = false;
            if let Some(message) = app.report(result) {
                app.status = message;
                app.load_schemas(conn);
            }
        });
    }

    pub(super) fn export_query(&mut self, conn: i64, query: String) {
        let Some(session) = self.session(conn) else { return };
        let dialog = rfd::FileDialog::new()
            .add_filter("Excel", &["xlsx"])
            .add_filter("CSV", &["csv"])
            .add_filter("SQL (INSERT)", &["sql"])
            .set_file_name("datos.xlsx");
        let Some(file) = dialog.save_file() else {
            return;
        };
        self.working = true;
        self.status = tr("Exportando…").into();
        self.spawn(
            async move { transfer::export_query(&session, &query, &file).await.map(|_| file) },
            |app, result| {
                app.working = false;
                if let Some(file) = app.report(result) {
                    app.status = fill(tr("Exportado a {}"), &[&file.display()]);
                }
            },
        );
    }

    pub(super) fn open_load(&mut self, conn: i64, schema: String, table: String) {
        self.tools.load = Some(Load { conn, schema, table, file: None, delimiter: ',', sheets: Vec::new(), sheet: String::new() });
    }

    pub(super) fn open_builder(&mut self, conn: i64, d: Details) {
        let row_limit = self.profile(conn).map_or(1000, |p| p.row_limit);
        let spec = SelectSpec { limit: (row_limit > 0).then_some(row_limit), ..Default::default() };
        self.tools.builder = Some((conn, d, spec));
    }

    pub(super) fn open_history(&mut self) {
        self.tools.history = Some(History::default());
        self.search_history();
    }

    fn search_history(&mut self) {
        let Some(h) = &mut self.tools.history else { return };
        match self.store.history(&h.search, 200) {
            Ok(entries) => h.entries = entries,
            Err(e) => self.status = format!("{e:#}"),
        }
    }

    pub(super) fn tools_ui(&mut self, ctx: &egui::Context) {
        self.history_ui(ctx);
        self.builder_ui(ctx);
        self.load_ui(ctx);
        self.restore_ui(ctx);
    }

    fn history_ui(&mut self, ctx: &egui::Context) {
        let Some(h) = &mut self.tools.history else { return };
        let (mut open, mut search, mut reuse, mut clear) = (true, false, None, false);
        egui::Window::new(tr("Historial")).open(&mut open).default_size([640.0, 420.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                search = ui.add(egui::TextEdit::singleline(&mut h.search).hint_text(tr("Buscar en el SQL"))).changed();
                if h.confirm_clear {
                    clear = ui.button(tr("Confirmar: borrar todo")).clicked();
                } else if ui.button(tr("Borrar historial")).clicked() {
                    h.confirm_clear = true;
                }
            });
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                for e in &h.entries {
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.weak(fill(tr("{} · {} / {} · {} ms · {} filas"), &[&e.at, &e.connection, &e.database, &e.millis, &e.rows]));
                        if ui.small_button(tr("Abrir")).clicked() {
                            reuse = Some(e.sql.clone());
                        }
                    });
                    let preview: String = e.sql.chars().take(400).collect();
                    ui.monospace(preview);
                    if let Some(err) = &e.error {
                        ui.colored_label(ui.visuals().error_fg_color, err.lines().next().unwrap_or_default());
                    }
                }
            });
        });
        if !open {
            self.tools.history = None;
        }
        if clear {
            let result = self.store.clear_history();
            self.report(result);
            self.open_history();
        } else if search {
            self.search_history();
        }
        if let Some(q) = reuse {
            self.open_saved(tr("Historial").into(), q);
        }
    }

    fn builder_ui(&mut self, ctx: &egui::Context) {
        let Some((conn, d, spec)) = &mut self.tools.builder else { return };
        let conn = *conn;
        let (mut open, mut generate) = (true, false);
        egui::Window::new(tr("Constructor de consultas")).open(&mut open).default_width(480.0).show(ctx, |ui| {
            ui.strong(format!("{}.{}", d.object.schema, d.object.name));
            ui.label(tr("Columnas (ninguna marcada = todas)"));
            egui::ScrollArea::vertical().max_height(180.0).show(ui, |ui| {
                for (i, c) in d.columns.iter().enumerate() {
                    toggle(ui, &mut spec.columns, i, &c.name);
                }
            });
            if !d.foreign_keys.is_empty() {
                ui.label(tr("Unir con"));
                for (i, f) in d.foreign_keys.iter().enumerate() {
                    toggle(ui, &mut spec.joins, i, &format!("{}.{} ({})", f.ref_schema, f.ref_table, f.name));
                }
            }
            ui.label(tr("Condición WHERE"));
            ui.add(egui::TextEdit::singleline(&mut spec.filter).code_editor().desired_width(f32::INFINITY));
            ui.horizontal(|ui| {
                ui.label(tr("Ordenar por"));
                let current = spec.order_by.and_then(|i| d.columns.get(i)).map_or("—", |c| c.name.as_str());
                egui::ComboBox::from_id_salt("order").selected_text(current).show_ui(ui, |ui| {
                    ui.selectable_value(&mut spec.order_by, None, "—");
                    for (i, c) in d.columns.iter().enumerate() {
                        ui.selectable_value(&mut spec.order_by, Some(i), &c.name);
                    }
                });
                ui.checkbox(&mut spec.descending, tr("Descendente"));
                let mut limit = spec.limit.unwrap_or(0);
                ui.label(tr("Límite (0 = sin)"));
                ui.add(egui::DragValue::new(&mut limit));
                spec.limit = (limit > 0).then_some(limit);
            });
            ui.separator();
            let preview = d.select(spec);
            ui.monospace(&preview);
            generate = ui.button(tr("Abrir en el editor")).clicked();
        });
        if generate {
            let (title, q) = (d.object.name.clone(), d.select(spec));
            self.editor.open(title, q, Some(conn));
        }
        if !open || generate {
            self.tools.builder = None;
        }
    }

    fn load_ui(&mut self, ctx: &egui::Context) {
        let Some(l) = &self.tools.load else { return };
        let target = self.profile(l.conn).map_or_else(String::new, |p| fill(tr("{} en {}"), &[&p.database, &address(&p.host, p.port)]));
        let Some(l) = &mut self.tools.load else { return };
        let (mut open, mut start) = (true, false);
        let mut problem = None;
        egui::Window::new(tr("Cargar datos")).open(&mut open).collapsible(false).show(ctx, |ui| {
            ui.label(fill(tr("Destino: {}.{} · {}"), &[&l.schema, &l.table, &target]));
            ui.label(tr("La primera fila debe nombrar las columnas. Los CSV, en UTF-8."));
            ui.horizontal(|ui| {
                if ui.button(tr("Elegir archivo…")).clicked() {
                    l.file = rfd::FileDialog::new()
                        .add_filter(tr("Excel o CSV"), &["xlsx", "xlsm", "xls", "ods", "csv", "txt", "tsv"])
                        .pick_file();
                    (l.sheets, problem) = match l.file.as_deref().filter(|f| excel::is_spreadsheet(f)) {
                        Some(f) => match excel::sheet_names(f) {
                            Ok(sheets) => (sheets, None),
                            Err(e) => (Vec::new(), Some(fill(tr("No se pudo leer el libro: {}"), &[&format!("{:#}", e)]))),
                        },
                        None => (Vec::new(), None),
                    };
                    l.sheet = l.sheets.first().cloned().unwrap_or_default();
                }
                ui.label(l.file.as_ref().map_or("ninguno".into(), |f| f.display().to_string()));
            });
            let spreadsheet = l.file.as_deref().is_some_and(excel::is_spreadsheet);
            if spreadsheet {
                ui.horizontal_wrapped(|ui| {
                    ui.label(tr("Hoja"));
                    for name in &l.sheets {
                        ui.selectable_value(&mut l.sheet, name.clone(), name);
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    ui.label(tr("Separador"));
                    for (c, name) in [(',', "coma"), (';', tr("punto y coma")), ('\t', "tabulador"), ('|', "barra")] {
                        ui.selectable_value(&mut l.delimiter, c, name);
                    }
                });
            }
            let ready = l.file.is_some() && (!spreadsheet || !l.sheet.is_empty()) && !self.working;
            start = ui.add_enabled(ready, egui::Button::new(tr("Cargar"))).clicked();
        });
        if start {
            let (conn, file) = (l.conn, l.file.clone());
            let (schema, table, delimiter) = (l.schema.clone(), l.table.clone(), l.delimiter as u8);
            let sheet = l.sheet.clone();
            self.tools.load = None;
            let (Some(session), Some(file)) = (self.session(conn), file) else {
                self.status = tr("La conexión de destino está cerrada").into();
                return;
            };
            self.working = true;
            self.status = tr("Cargando…").into();
            self.spawn(
                async move {
                    if excel::is_spreadsheet(&file) {
                        transfer::import_sheet(&session, &schema, &table, &file, &sheet).await
                    } else {
                        transfer::import_csv(&session, &schema, &table, &file, delimiter).await
                    }
                },
                |app, result| {
                    app.working = false;
                    if let Some(n) = app.report(result) {
                        app.status = fill(tr("Se cargaron {} filas"), &[&n]);
                    }
                },
            );
        } else if !open {
            self.tools.load = None;
        }
        if let Some(problem) = problem {
            self.status = problem;
        }
    }

    fn restore_ui(&mut self, ctx: &egui::Context) {
        let Some((conn, file)) = self.tools.restore.clone() else { return };
        let Some(session) = self.session(conn) else {
            self.tools.restore = None;
            return;
        };
        let (mut confirm, mut cancel) = (false, false);
        egui::Window::new(tr("Restaurar respaldo")).collapsible(false).show(ctx, |ui| {
            ui.label(fill(tr("Se restaurará {} en la base «{}» de {}."), &[&file.display(), &session.profile.database, &session.profile.host]));
            ui.label(tr("Se ejecuta el SQL contenido en el archivo: use solo respaldos de confianza."));
            ui.horizontal(|ui| {
                confirm = ui.button(tr("Restaurar")).clicked();
                cancel = ui.button(tr("Cancelar")).clicked();
            });
        });
        if confirm {
            self.run_tool(conn, Tool::Restore, file);
        }
        if confirm || cancel {
            self.tools.restore = None;
        }
    }
}

fn toggle(ui: &mut egui::Ui, set: &mut Vec<usize>, i: usize, label: &str) {
    let mut on = set.contains(&i);
    if ui.checkbox(&mut on, label).changed() {
        if on {
            set.push(i);
        } else {
            set.retain(|&x| x != i);
        }
    }
}
