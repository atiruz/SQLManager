//! Rejilla de resultados: edición en la celda con confirmación por fila,
//! alta, baja y exportación.
use crate::state::Message;
use crate::{icons, theme};
use app_core::engine::{Cell, ColumnKind, Engine, ResultGrid};
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::{button, checkbox, column, row, scrollable, space, table, text, text_input};
use iced::{Element, Fill, Font};
use std::collections::BTreeMap;

/// Filas que se dibujan a la vez; Iced no virtualiza la tabla.
pub const PAGE: usize = 100;

/// Identifica el campo de la celda en edición.
const CELL: &str = "cell";

#[derive(Debug, Clone)]
pub enum GridMsg {
    /// Fila y columna marcadas.
    Select(usize, usize),
    Input(String),
    Toggle(usize, usize),
    Null,
    Add,
    Delete,
    Confirm,
    Cancel,
    Page(usize),
    Export,
    ExportTo(Option<String>),
}

/// Lo que se está cambiando de una fila.
struct Editing {
    row: usize,
    is_new: bool,
    changes: BTreeMap<usize, Option<String>>,
}

pub struct GridState {
    pub conn: i64,
    pub grid: ResultGrid,
    cell: Option<(usize, usize)>,
    editing: Option<Editing>,
    page: usize,
    confirm_delete: bool,
    pub message: String,
}

impl GridState {
    pub fn new(conn: i64, grid: ResultGrid) -> Self {
        Self { conn, grid, cell: None, editing: None, page: 0, confirm_delete: false, message: String::new() }
    }

    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    fn writable(&self, column: usize) -> bool {
        self.grid.editable.get(column).copied().unwrap_or(false)
    }

    fn value(&self, row: usize, column: usize) -> Option<&str> {
        match self.editing.as_ref().filter(|e| e.row == row).and_then(|e| e.changes.get(&column)) {
            Some(changed) => changed.as_deref(),
            None => self.grid.rows[row][column].as_deref(),
        }
    }

    fn set(&mut self, row: usize, column: usize, value: Option<String>) {
        if !self.writable(column) {
            return;
        }
        let editing = self.editing.get_or_insert_with(|| Editing { row, is_new: false, changes: BTreeMap::new() });
        if editing.row != row {
            self.message = "Confirme o cancele la fila en edición".into();
            return;
        }
        editing.changes.insert(column, value);
    }

    fn confirm(&mut self, engine: &Engine) {
        let Some(editing) = &self.editing else { return };
        let cells = editing.changes.iter().map(|(&c, v)| Cell { column: c as u32, value: v.clone() }).collect();
        let row = editing.row;
        let saved = if editing.is_new {
            engine.insert_row(self.conn, self.grid.handle, cells)
        } else {
            engine.update_row(self.conn, self.grid.handle, self.grid.rows[row].clone(), cells)
        };
        match saved {
            Ok(saved) => {
                self.grid.rows[row] = saved;
                self.editing = None;
                self.message = "Fila guardada".into();
            }
            Err(e) => self.message = e.to_string(),
        }
    }

    pub fn update(&mut self, message: GridMsg, engine: &Engine) -> iced::Task<GridMsg> {
        match message {
            GridMsg::Select(row, column) => {
                self.cell = Some((row, column));
                self.confirm_delete = false;
                // El campo recién creado recibe el teclado.
                return iced::widget::operation::focus(CELL);
            }
            GridMsg::Input(value) => {
                if let Some((row, column)) = self.cell {
                    self.set(row, column, Some(value));
                }
            }
            GridMsg::Toggle(row, column) => {
                self.cell = Some((row, column));
                let next = if self.value(row, column) == Some("t") { "f" } else { "t" };
                self.set(row, column, Some(next.into()));
            }
            GridMsg::Null => {
                if let Some((row, column)) = self.cell {
                    self.set(row, column, None);
                }
            }
            GridMsg::Add => {
                if self.editing.is_none() && !self.grid.editable.is_empty() {
                    let row = self.grid.rows.len();
                    self.grid.rows.push(vec![None; self.grid.columns.len()]);
                    self.editing = Some(Editing { row, is_new: true, changes: BTreeMap::new() });
                    self.page = row / PAGE;
                    self.cell = None;
                }
            }
            GridMsg::Delete => match (self.cell, self.editing.is_some()) {
                // Se pide una segunda pulsación para no borrar por accidente.
                (Some(_), false) if !self.confirm_delete => self.confirm_delete = true,
                (Some((row, _)), false) => {
                    self.confirm_delete = false;
                    match engine.delete_row(self.conn, self.grid.handle, self.grid.rows[row].clone()) {
                        Ok(()) => {
                            self.grid.rows.remove(row);
                            self.cell = None;
                            self.message = "Fila eliminada".into();
                        }
                        Err(e) => self.message = e.to_string(),
                    }
                }
                _ => {}
            },
            GridMsg::Confirm => self.confirm(engine),
            GridMsg::Cancel => {
                if self.editing.take().is_some_and(|e| e.is_new) {
                    self.grid.rows.pop();
                    self.cell = None;
                }
                self.message.clear();
            }
            GridMsg::Page(page) => (self.page, self.cell) = (page, None),
            GridMsg::Export => {
                let dialog = rfd::AsyncFileDialog::new()
                    .set_file_name("resultado.xlsx")
                    .add_filter("Excel, CSV o INSERT", &["xlsx", "csv", "sql"])
                    .save_file();
                return iced::Task::perform(dialog, |f| GridMsg::ExportTo(f.map(|f| f.path().display().to_string())));
            }
            GridMsg::ExportTo(Some(path)) => {
                let (columns, rows) = (self.grid.columns.clone(), self.grid.rows.clone());
                match engine.export(path.clone(), columns, rows, self.grid.handle) {
                    Ok(()) => self.message = format!("Exportado a {path}"),
                    Err(e) => self.message = e.to_string(),
                }
            }
            GridMsg::ExportTo(None) => {}
        }
        iced::Task::none()
    }

    /// `wrap` convierte los mensajes de la rejilla en los de la aplicación.
    pub fn view<'a>(&'a self, wrap: fn(GridMsg) -> Message) -> Element<'a, Message> {
        let action = |icon, label: &'static str, message: Option<GridMsg>| {
            button(row![icons::icon(icon, icons::WHITE), text(label).size(12)].spacing(5).align_y(iced::Center))
                .padding([4, 9])
                .style(theme::quiet(false))
                .on_press_maybe(message.map(wrap))
        };
        let pages = self.grid.rows.len().div_ceil(PAGE).max(1);
        let page = self.page.min(pages - 1);
        let mut bar = row![].spacing(4).align_y(iced::Center);
        if !self.grid.editable.is_empty() {
            let idle = self.editing.is_none();
            let delete = if self.confirm_delete { "Confirmar borrado" } else { "Eliminar" };
            bar = bar
                .push(action(icons::PLUS, "Fila", idle.then_some(GridMsg::Add)))
                .push(action(icons::MINUS, delete, (idle && self.cell.is_some()).then_some(GridMsg::Delete)))
                .push(action(icons::CROSS, "NULL", self.cell.filter(|c| self.writable(c.1)).map(|_| GridMsg::Null)));
            if !idle {
                bar = bar
                    .push(action(icons::CHECK, "Confirmar fila", Some(GridMsg::Confirm)))
                    .push(action(icons::UNDO, "Cancelar", Some(GridMsg::Cancel)));
            }
        } else if !self.grid.read_only.is_empty() {
            bar = bar.push(text(format!("Solo lectura: {}", self.grid.read_only)).size(12).color(theme::MUTED));
        }
        bar = bar
            .push(text(self.message.as_str()).size(12).color(theme::MUTED))
            .push(space().width(Fill))
            .push(text(format!("{} filas", self.grid.rows.len())).size(12).color(theme::MUTED));
        if pages > 1 {
            bar = bar
                .push(action(icons::UNDO, "Anterior", page.checked_sub(1).map(GridMsg::Page)))
                .push(text(format!("{} de {pages}", page + 1)).size(12))
                .push(action(icons::RIGHT, "Siguiente", (page + 1 < pages).then_some(GridMsg::Page(page + 1))));
        }
        bar = bar.push(action(icons::UPLOAD, "Exportar", Some(GridMsg::Export)));

        let columns = self.grid.columns.iter().enumerate().map(|(i, name)| {
            // Ancho según el encabezado y las primeras filas.
            let longest = self.grid.rows.iter().take(100).filter_map(|r| r[i].as_ref()).map(|v| v.chars().count()).max();
            let width = longest.unwrap_or(4).max(name.chars().count()).clamp(4, 50) as f32 * 7.8 + 20.0;
            let kind = self.grid.kinds[i];
            let header = text(name.as_str()).size(12).color(theme::MUTED);
            let cell = move |r: usize| -> Element<'a, Message> {
                let value = self.value(r, i);
                let selected = self.cell == Some((r, i));
                if kind == ColumnKind::Bool {
                    let toggle = self.writable(i).then_some(move |_| wrap(GridMsg::Toggle(r, i)));
                    let mark = checkbox(value == Some("t")).on_toggle_maybe(toggle).size(14);
                    let note = if value.is_none() { "NULL" } else { "" };
                    return row![mark, text(note).size(11).color(theme::MUTED)].spacing(4).into();
                }
                if selected && self.writable(i) {
                    return text_input("NULL", value.unwrap_or(""))
                        .id(CELL)
                        .on_input(move |v| wrap(GridMsg::Input(v)))
                        .on_submit(wrap(GridMsg::Confirm))
                        .font(Font::MONOSPACE)
                        .size(12)
                        .padding(2)
                        .width(width)
                        .into();
                }
                let shown: String = value.unwrap_or("NULL").chars().take(50).map(|c| if c == '\n' { ' ' } else { c }).collect();
                let mut label = text(shown).size(12).font(Font::MONOSPACE).wrapping(text::Wrapping::None).width(width - 4.0);
                if value.is_none() {
                    label = label.color(theme::MUTED);
                }
                if kind == ColumnKind::Number {
                    label = label.align_x(iced::Right);
                }
                button(label).padding(1).width(width).style(theme::quiet(selected)).on_press(wrap(GridMsg::Select(r, i))).into()
            };
            table::column(header, cell).width(width)
        });
        let rows = page * PAGE..((page + 1) * PAGE).min(self.grid.rows.len());
        let both = Direction::Both { vertical: Scrollbar::new(), horizontal: Scrollbar::new() };
        let body = scrollable(table(columns, rows).padding_x(8).padding_y(4)).direction(both).width(Fill).height(Fill);
        column![bar, body].spacing(8).into()
    }
}
