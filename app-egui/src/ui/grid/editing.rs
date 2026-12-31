//! Edición en la propia rejilla: una fila a la vez, que no se guarda hasta
//! confirmarla. Aquí no se ejecuta nada: se deja la petición para quien la use.
use crate::core::i18n::{fill, tr};
use crate::ui::icons::{self, Glyph};
use super::State;
use crate::core::{
    db::ResultSet,
    result::{self, Edit, Kind},
    edit::Row,
};
use eframe::egui::{self, Align, Key, Modifiers};
use std::collections::BTreeMap;

/// Fila en edición; `row` es `None` en una fila nueva.
pub(super) struct Draft {
    pub row: Option<usize>,
    pub values: BTreeMap<usize, Option<String>>,
}

/// Celda que se está escribiendo.
pub(super) struct Cell {
    pub row: Option<usize>,
    pub column: usize,
    text: String,
    focus: bool,
    /// Textos largos o de varias líneas: se escriben en una ventana.
    long: bool,
}

#[derive(Default)]
pub struct Editing {
    pub(super) draft: Option<Draft>,
    pub(super) cell: Option<Cell>,
    confirm_delete: Option<usize>,
    request: Option<Edit>,
    busy: bool,
    error: String,
}

impl Editing {
    /// Hay algo sin guardar o guardándose: no se debe perder.
    pub fn pending(&self) -> bool {
        self.draft.is_some() || self.cell.is_some() || self.busy
    }

    pub fn take_request(&mut self) -> Option<Edit> {
        self.request.take()
    }

    fn send(&mut self, edit: Edit) {
        self.busy = true;
        self.error.clear();
        self.request = Some(edit);
    }

    /// Valor que se ve en la celda; `None` es «por defecto» en una fila nueva.
    pub(super) fn value<'a>(&'a self, r: &'a ResultSet, row: Option<usize>, column: usize) -> Option<Option<&'a str>> {
        let changed = self.draft.as_ref().filter(|d| d.row == row).and_then(|d| d.values.get(&column));
        match changed {
            Some(v) => Some(v.as_deref()),
            None => row.map(|i| r.rows[i][column].as_deref()),
        }
    }

    pub(super) fn changed(&self, row: Option<usize>, column: usize) -> bool {
        self.draft.as_ref().is_some_and(|d| d.row == row && d.values.contains_key(&column))
    }

    /// ¿Se puede escribir esa celda? Con otra fila en edición, no.
    pub(super) fn editable(&self, r: &ResultSet, row: Option<usize>, column: usize) -> bool {
        let source = r.meta.as_ref().and_then(|m| m.source.as_ref());
        !self.busy
            && source.is_some_and(|s| s.editable[column])
            && self.draft.as_ref().is_none_or(|d| d.row == row)
    }

    pub(super) fn set(&mut self, r: &ResultSet, row: Option<usize>, column: usize, value: Option<String>) {
        if !self.editable(r, row, column) {
            return;
        }
        let draft = self.draft.get_or_insert_with(|| Draft { row, values: BTreeMap::new() });
        if row.is_some_and(|i| r.rows[i][column] == value) {
            draft.values.remove(&column);
        } else {
            draft.values.insert(column, value);
        }
        if draft.row.is_some() && draft.values.is_empty() {
            self.draft = None;
        }
    }

    pub(super) fn begin(&mut self, r: &ResultSet, row: Option<usize>, column: usize) {
        self.commit_cell(r);
        if !self.editable(r, row, column) {
            if self.draft.as_ref().is_some_and(|d| d.row != row) {
                self.error = tr("Confirme o cancele la fila en edición antes de cambiar otra").into();
            }
            return;
        }
        let text = self.value(r, row, column).flatten().unwrap_or_default().to_string();
        let long = text.contains('\n') || text.chars().count() > 120;
        self.cell = Some(Cell { row, column, text, focus: true, long });
    }

    fn commit_cell(&mut self, r: &ResultSet) {
        let Some(cell) = self.cell.take() else { return };
        let before = self.value(r, cell.row, cell.column);
        // Vacío es NULL salvo en textos que ya tenían valor.
        let text = r.meta.as_ref().is_some_and(|m| m.kinds[cell.column] == Kind::Text);
        let value = (!cell.text.is_empty() || (text && before.flatten().is_some())).then_some(cell.text);
        // En una fila nueva, dejar vacío lo no tocado conserva el valor por defecto.
        if before.is_none() && value.is_none() {
            return;
        }
        self.set(r, cell.row, cell.column, value);
    }

    /// El cuadro de texto de la celda, si es la que se está escribiendo.
    pub(super) fn field(&mut self, ui: &mut egui::Ui, r: &ResultSet, row: Option<usize>, column: usize, right: bool) -> bool {
        let Some(cell) = self.cell.as_mut().filter(|c| c.row == row && c.column == column && !c.long) else {
            return false;
        };
        let field = egui::TextEdit::singleline(&mut cell.text)
            .desired_width(f32::INFINITY)
            .horizontal_align(if right { Align::RIGHT } else { Align::LEFT })
            .margin(egui::Margin::symmetric(2, 0));
        let response = ui.add(field);
        if std::mem::take(&mut cell.focus) {
            response.request_focus();
        } else if response.lost_focus() {
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                self.cell = None;
            } else {
                self.commit_cell(r);
            }
        }
        true
    }

    fn confirm(&mut self, r: &ResultSet) {
        self.commit_cell(r);
        let Some(draft) = &self.draft else { return };
        let edit = match draft.row {
            Some(row) => Edit::Update(row, draft.values.clone()),
            None => Edit::Insert(draft.values.clone()),
        };
        self.send(edit);
    }

    fn cancel(&mut self) {
        (self.draft, self.cell, self.confirm_delete) = (None, None, None);
        self.error.clear();
    }
}

/// Barra de edición: añadir, eliminar y recargar filas; confirmar o cancelar.
pub(super) fn toolbar(ui: &mut egui::Ui, r: &ResultSet, state: &mut State) {
    let Some(meta) = &r.meta else { return };
    if meta.source.is_none() {
        ui.weak(fill(tr("Solo lectura: {}."), &[&meta.read_only]));
        return;
    }
    let grouped = !state.options.groups.is_empty();
    let selected = state.selected.filter(|s| s.0 < r.rows.len());
    let e = &mut state.edit;
    let new_row = e.draft.as_ref().is_some_and(|d| d.row.is_none());
    ui.horizontal_wrapped(|ui| {
        let free = !e.busy && e.draft.is_none();
        let add = icons::enabled(ui, free && !grouped, Glyph::Plus, tr("Añadir fila"))
            .on_disabled_hover_text(tr("Confirme la fila en edición y quite la agrupación"));
        if add.clicked() {
            e.cell = None;
            e.draft = Some(Draft { row: None, values: BTreeMap::new() });
        }
        let can_delete = !e.busy && (new_row || selected.is_some() && e.draft.is_none());
        if icons::enabled(ui, can_delete, Glyph::Minus, tr("Eliminar fila")).clicked() {
            if new_row {
                e.cancel();
            } else {
                e.confirm_delete = selected.map(|s| s.0);
            }
        }
        if icons::enabled(ui, !e.busy && selected.is_some(), Glyph::Refresh, tr("Recargar fila"))
            .on_hover_text(tr("Vuelve a leer la fila del servidor y descarta sus cambios"))
            .clicked()
        {
            if let Some((row, _)) = selected {
                e.cancel();
                e.send(Edit::Reload(row));
            }
        }
        let cell = state.selected.filter(|s| s.0 < r.rows.len());
        let nullable = cell.is_some_and(|(row, c)| e.editable(r, Some(row), c));
        if ui.add_enabled(nullable, egui::Button::new("NULL")).on_hover_text(tr("Deja en NULL la celda marcada")).clicked() {
            if let Some((row, column)) = cell {
                e.cell = None;
                e.set(r, Some(row), column, None);
            }
        }
        ui.separator();
        let waiting = !e.busy && (e.draft.is_some() || e.cell.is_some());
        let shortcut = waiting && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S));
        if icons::enabled(ui, waiting, Glyph::Check, tr("Confirmar")).on_hover_text(tr("Guardar la fila (⌘/Ctrl+S)")).clicked() || shortcut {
            e.confirm(r);
        }
        if icons::enabled(ui, waiting, Glyph::Cross, tr("Cancelar")).clicked() {
            e.cancel();
        }
        if e.busy {
            ui.spinner();
        } else if e.draft.is_some() {
            ui.colored_label(ui.visuals().warn_fg_color, if new_row { tr("Fila nueva sin guardar") } else { tr("Fila modificada sin guardar") });
        }
    });
    if let Some(row) = e.confirm_delete {
        ui.horizontal(|ui| {
            ui.colored_label(ui.visuals().warn_fg_color, tr("¿Eliminar de la tabla la fila marcada? No se puede deshacer."));
            if ui.button(tr("Eliminar")).clicked() {
                e.confirm_delete = None;
                e.send(Edit::Delete(row));
            }
            if ui.button("No").clicked() {
                e.confirm_delete = None;
            }
        });
    }
    if !e.error.is_empty() {
        ui.colored_label(ui.visuals().error_fg_color, &e.error);
    }
}

/// Ventana para escribir textos largos.
pub(super) fn long_text(ctx: &egui::Context, r: &ResultSet, e: &mut Editing) {
    let Some(cell) = e.cell.as_mut().filter(|c| c.long) else { return };
    let (mut accept, mut cancel) = (false, false);
    egui::Window::new(fill(tr("Editar · {}"), &[&r.columns[cell.column]]))
        .id(egui::Id::new("cell-editor"))
        .collapsible(false)
        .default_size([520.0, 320.0])
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                ui.add(egui::TextEdit::multiline(&mut cell.text).desired_width(f32::INFINITY).desired_rows(12));
            });
            ui.horizontal(|ui| {
                accept = ui.button(tr("Aceptar")).clicked();
                cancel = ui.button(tr("Descartar")).clicked();
            });
        });
    if accept {
        e.commit_cell(r);
    } else if cancel {
        e.cell = None;
    }
}

impl State {
    /// Aplica al resultado lo que respondió el servidor. Devuelve el aviso.
    pub fn finish(&mut self, r: &mut ResultSet, edit: Edit, outcome: anyhow::Result<Option<Row>>) -> Result<String, String> {
        self.edit.busy = false;
        let returned = match outcome {
            Ok(returned) => returned,
            Err(e) => {
                let text = format!("{e:#}");
                self.edit.error = text.clone();
                return Err(text);
            }
        };
        let meta = r.meta.clone();
        let Some(source) = meta.as_ref().and_then(|m| m.source.as_ref()) else { return Ok(String::new()) };
        let done = match (edit, returned) {
            (Edit::Delete(i), _) => {
                r.rows.remove(i);
                r.count = r.count.saturating_sub(1);
                self.selected = None;
                tr("Fila eliminada")
            }
            (Edit::Update(i, _), Some(values)) => {
                result::merge(source, &mut r.rows[i], values);
                tr("Fila actualizada")
            }
            (Edit::Reload(i), Some(values)) => {
                result::merge(source, &mut r.rows[i], values);
                tr("Fila recargada")
            }
            (Edit::Insert(_), Some(values)) => {
                let mut row = vec![None; r.columns.len()];
                result::merge(source, &mut row, values);
                self.selected = Some((r.rows.len(), 0));
                r.rows.push(row);
                r.count += 1;
                tr("Fila añadida")
            }
            _ => tr("Sin cambios"),
        };
        self.edit.draft = None;
        self.view = None;
        Ok(done.to_string())
    }
}
