//! Edición de los datos de una tabla: modificar, insertar y borrar filas.
use crate::core::i18n::{fill, tr};
use super::grid;
use super::{
    script::{After, Script},
    App,
};
use crate::core::{
    catalog::{Column as Field, Details},
    db,
    edit::{self, Changes, Row},
};
use eframe::egui;
use egui_extras::{Column, TableBuilder};

pub struct DataEditor {
    conn: i64,
    schema: String,
    table: String,
    columns: Vec<Field>,
    rows: Vec<Row>,
    changes: Changes,
    filter: String,
    offset: u64,
    page: u32,
    /// (fila, columna); las filas nuevas van después de las leídas.
    selected: Option<(usize, usize)>,
    buffer: String,
    /// Tras un doble clic, el cuadro de la celda toma el teclado.
    focus: bool,
    loading: bool,
    request: u64,
    message: String,
    viewer: Option<grid::Viewer>,
}

impl DataEditor {
    /// Valor que tendrá la celda; `None` es "por defecto" en filas nuevas.
    fn value(&self, row: usize, column: usize) -> Option<Option<String>> {
        match row.checked_sub(self.rows.len()) {
            Some(new) => self.changes.inserted[new][column].clone(),
            None => Some(self.changes.updates.get(&(row, column)).unwrap_or(&self.rows[row][column]).clone()),
        }
    }

    fn set(&mut self, row: usize, column: usize, value: Option<Option<String>>) {
        match row.checked_sub(self.rows.len()) {
            Some(new) => self.changes.inserted[new][column] = value,
            None => match value {
                Some(v) if v != self.rows[row][column] => {
                    self.changes.updates.insert((row, column), v);
                }
                _ => {
                    self.changes.updates.remove(&(row, column));
                }
            },
        }
    }

    fn select(&mut self, row: usize, column: usize) {
        self.selected = Some((row, column));
        self.buffer = self.value(row, column).flatten().unwrap_or_default();
    }

    fn editable(&self, row: usize, column: usize) -> bool {
        let c = &self.columns[column];
        let keyed = self.columns.iter().any(|c| c.primary_key);
        // Las filas existentes necesitan clave; las columnas calculadas no se escriben.
        !c.generated && !c.identity && (keyed || row >= self.rows.len()) && !self.changes.deleted.contains(&row)
    }
}

impl App {
    pub(super) fn open_data_editor(&mut self, conn: i64, d: &Details) {
        if self.data.as_ref().is_some_and(|e| !e.changes.is_empty()) {
            self.status = tr("Aplique o descarte los cambios del editor de datos abierto").into();
            return;
        }
        let limit = self.profile(conn).map_or(0, |p| p.row_limit);
        self.data = Some(DataEditor {
            conn,
            viewer: None,
            schema: d.object.schema.clone(),
            table: d.object.name.clone(),
            columns: d.columns.clone(),
            rows: Vec::new(),
            changes: Changes::default(),
            filter: String::new(),
            offset: 0,
            page: if limit == 0 { 1000 } else { limit.min(5000) },
            selected: None,
            buffer: String::new(),
            focus: false,
            loading: false,
            request: 0,
            message: String::new(),
        });
        self.load_data();
    }

    fn load_data(&mut self) {
        let Some(e) = &self.data else { return };
        let conn = e.conn;
        let query = edit::page_query(&e.schema, &e.table, &e.columns, &e.filter, e.page, e.offset);
        let Some(session) = self.session(conn) else { return };
        self.next_epoch += 1;
        let request = self.next_epoch;
        let Some(e) = &mut self.data else { return };
        let query = match query {
            Ok(q) => q,
            Err(error) => {
                e.message = format!("{error:#}");
                return;
            }
        };
        (e.request, e.loading, e.selected) = (request, true, None);
        e.message.clear();
        let max = e.page as usize;
        self.spawn(
            async move {
                let client = session.extra_connection().await?;
                // El filtro lo escribe el usuario: leer nunca debe modificar.
                db::run(&client, "BEGIN READ ONLY", 0).await?;
                db::run(&client, &query, max).await
            },
            move |app, result| {
                let Some(e) = app.data.as_mut().filter(|e| e.request == request) else { return };
                e.loading = false;
                e.rows.clear();
                match result {
                    Ok(mut sets) => e.rows = sets.pop().map(|s| s.rows).unwrap_or_default(),
                    Err(error) => e.message = format!("{error:#}"),
                }
            },
        );
    }

    pub(super) fn data_applied(&mut self) {
        if let Some(e) = &mut self.data {
            e.changes = Changes::default();
        }
        self.load_data();
    }

    pub(super) fn data_editor_ui(&mut self, ctx: &egui::Context) {
        let Some(conn) = self.data.as_ref().map(|e| e.conn) else { return };
        if self.session(conn).is_none() {
            self.data = None;
            return;
        }
        let Some(e) = &mut self.data else { return };
        let (mut open, mut reload, mut apply) = (true, false, false);
        let title = fill(tr("Datos de {}.{}"), &[&e.schema, &e.table]);
        let mut window = egui::Window::new(title).id(egui::Id::new("data-editor")).default_size([820.0, 480.0]);
        if e.changes.is_empty() {
            window = window.open(&mut open);
        }
        window.show(ctx, |ui| {
            let clean = e.changes.is_empty();
            ui.horizontal_wrapped(|ui| {
                ui.add(egui::TextEdit::singleline(&mut e.filter).hint_text(tr("Condición WHERE")).desired_width(220.0));
                if ui.add_enabled(clean && !e.loading, egui::Button::new(tr("Cargar"))).clicked() {
                    e.offset = 0;
                    reload = true;
                }
                if ui.add_enabled(clean && e.offset > 0, egui::Button::new(tr("< Anteriores"))).clicked() {
                    e.offset = e.offset.saturating_sub(e.page.into());
                    reload = true;
                }
                if ui.add_enabled(clean && e.rows.len() == e.page as usize, egui::Button::new(tr("Siguientes >"))).clicked() {
                    e.offset += u64::from(e.page);
                    reload = true;
                }
                ui.weak(fill(tr("filas {} a {}"), &[&(e.offset + 1), &(e.offset + e.rows.len() as u64)]));
                if e.loading {
                    ui.spinner();
                }
            });
            if !e.columns.iter().any(|c| c.primary_key) {
                ui.colored_label(ui.visuals().warn_fg_color, tr("Sin clave primaria: solo se pueden insertar filas."));
            }
            if !e.message.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &e.message);
            }
            ui.horizontal(|ui| {
                if ui.button(tr("Nueva fila")).clicked() {
                    e.changes.inserted.push(vec![None; e.columns.len()]);
                    e.select(e.rows.len() + e.changes.inserted.len() - 1, 0);
                }
                let row = e.selected.map(|s| s.0);
                if ui.add_enabled(row.is_some(), egui::Button::new(tr("Borrar / recuperar fila"))).clicked() {
                    if let Some(row) = row {
                        match row.checked_sub(e.rows.len()) {
                            Some(new) => {
                                e.changes.inserted.remove(new);
                                e.selected = None;
                            }
                            None => {
                                if !e.changes.deleted.remove(&row) {
                                    e.changes.deleted.insert(row);
                                }
                            }
                        }
                    }
                }
                if ui.add_enabled(!clean, egui::Button::new(tr("Descartar"))).clicked() {
                    e.changes = Changes::default();
                    e.selected = None;
                }
                apply = ui.add_enabled(!clean, egui::Button::new(tr("Revisar y aplicar…"))).clicked();
                ui.weak(fill(tr("{} celdas · {} nuevas · {} a borrar"), &[&e.changes.updates.len(), &e.changes.inserted.len(), &e.changes.deleted.len()]));
            });
            // Barra de edición de la celda seleccionada.
            if let Some((row, column)) = e.selected {
                ui.horizontal(|ui| {
                    ui.strong(&e.columns[column].name);
                    ui.weak(&e.columns[column].data_type);
                    let editable = e.editable(row, column);
                    let hint = match e.value(row, column) {
                        None => tr("por defecto"),
                        Some(None) => "NULL",
                        Some(Some(_)) => "",
                    };
                    let field = egui::TextEdit::multiline(&mut e.buffer).hint_text(hint).desired_rows(1).desired_width(360.0);
                    let response = ui.add_enabled(editable, field);
                    if std::mem::take(&mut e.focus) {
                        response.request_focus();
                    }
                    if response.changed() {
                        e.set(row, column, Some(Some(e.buffer.clone())));
                    }
                    let value = e.value(row, column).flatten();
                    if ui.add_enabled(value.is_some(), egui::Button::new(tr("Ver"))).clicked() {
                        e.viewer = value.map(|v| grid::Viewer::new(e.columns[column].name.clone(), &v));
                    }
                    if ui.add_enabled(editable, egui::Button::new("NULL")).clicked() {
                        e.set(row, column, Some(None));
                        e.buffer.clear();
                    }
                    if ui.add_enabled(editable, egui::Button::new(tr("Restablecer"))).clicked() {
                        e.set(row, column, None);
                        e.select(row, column);
                    }
                });
            } else {
                ui.weak(tr("Seleccione una celda para editarla."));
            }
            ui.separator();
            let total = e.rows.len() + e.changes.inserted.len();
            let (mut clicked, mut view) = (None, None);
            let (mut moved, mut scroll_to) = (false, None);
            if let Some((row, column)) = e.selected.filter(|_| e.viewer.is_none()) {
                let (down, right, _) = grid::keys(ui);
                if down != 0 || right != 0 {
                    let row = grid::stepped(row, down, total);
                    e.select(row, grid::stepped(column, right, e.columns.len()));
                    (moved, scroll_to) = (true, Some(row));
                }
            }
            egui::ScrollArea::horizontal().show(ui, |ui| {
                let mut builder = TableBuilder::new(ui);
                if let Some(row) = scroll_to {
                    builder = builder.scroll_to_row(row, None);
                }
                builder
                    .striped(true)
                    .auto_shrink(false)
                    .sense(egui::Sense::click())
                    .column(Column::exact(50.0))
                    .columns(Column::initial(140.0).at_least(40.0).resizable(true).clip(true), e.columns.len())
                    .header(22.0, |mut header| {
                        header.col(|_| {});
                        for (at, c) in e.columns.iter().enumerate() {
                            header.col(|ui| {
                                if moved && e.selected.is_some_and(|s| s.1 == at) {
                                    ui.scroll_to_rect(ui.max_rect(), None);
                                }
                                let key = if c.primary_key { tr(" (clave)") } else { "" };
                                ui.strong(format!("{}{key}", c.name));
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(20.0, total, |mut table_row| {
                            let row = table_row.index();
                            let deleted = e.changes.deleted.contains(&row);
                            table_row.col(|ui| {
                                ui.weak(if row >= e.rows.len() {
                                    tr("nueva")
                                } else if deleted {
                                    "borrar"
                                } else {
                                    ""
                                });
                            });
                            for column in 0..e.columns.len() {
                                table_row.set_selected(e.selected == Some((row, column)));
                                let (_, response) = table_row.col(|ui| {
                                    let value = e.value(row, column);
                                    let changed = row >= e.rows.len() || e.changes.updates.contains_key(&(row, column));
                                    let mut text = match &value {
                                        Some(Some(v)) => egui::RichText::new(
                                            v.chars().take(300).collect::<String>().replace('\n', " \\n "),
                                        ),
                                        Some(None) => egui::RichText::new("NULL").weak().italics(),
                                        None => egui::RichText::new(tr("por defecto")).weak().italics(),
                                    };
                                    if changed && value.is_some() {
                                        text = text.color(ui.visuals().warn_fg_color);
                                    }
                                    if deleted {
                                        text = text.strikethrough();
                                    }
                                    ui.add(egui::Label::new(text).truncate().selectable(false));
                                });
                                if response.clicked() {
                                    clicked = Some((row, column));
                                }
                                if response.double_clicked() {
                                    view = Some((row, column));
                                }
                            }
                        });
                    });
            });
            if let Some((row, column)) = clicked {
                e.select(row, column);
            }
            if let Some((row, column)) = view {
                // Si se puede escribir se edita; si no, se ve.
                if e.editable(row, column) {
                    e.focus = true;
                } else {
                    let value = e.value(row, column).flatten();
                    e.viewer = value.map(|v| grid::Viewer::new(e.columns[column].name.clone(), &v));
                }
            }
        });
        let mut message = None;
        if let Some(e) = &mut self.data {
            if e.viewer.as_mut().is_some_and(|v| !v.show(ctx, &mut message)) {
                e.viewer = None;
            }
        }
        if let Some(message) = message {
            self.status = message;
        }
        if reload {
            self.load_data();
        }
        if apply {
            let Some(e) = &self.data else { return };
            match edit::statements(&e.schema, &e.table, &e.columns, &e.rows, &e.changes) {
                Ok(statements) => {
                    let deleted = e.changes.deleted.len();
                    let mut script = Script::new(e.conn, tr("Aplicar cambios a los datos"), statements, After::Data);
                    script.one_row = true;
                    script.warning = (deleted > 0).then(|| fill(tr("Se borrarán {} filas."), &[&deleted]));
                    self.review(script);
                }
                Err(error) => self.status = format!("{error:#}"),
            }
        }
        if !open {
            self.data = None;
        }
    }
}
