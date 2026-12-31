//! Rejilla de resultados: orden, filtro, agrupación, totales, visor de celdas
//! y exportación de lo que se ve.
use crate::core::i18n::{fill, tr};
mod editing;

use crate::core::{
    db::ResultSet,
    excel,
    result::Kind,
    view::{self, Agg, Line, Options, View},
    xml,
};
use std::sync::atomic::{AtomicU64, Ordering};
use eframe::egui;
use egui_extras::{Column, TableBuilder};
use std::collections::HashSet;
use std::path::PathBuf;

/// Ajustes de la rejilla para el resultado que se está viendo.
#[derive(Default)]
pub struct State {
    options: Options,
    hidden: HashSet<usize>,
    /// Se recalcula solo cuando cambian los ajustes.
    view: Option<View>,
    /// (fila, columna)
    selected: Option<(usize, usize)>,
    /// Columnas con las que se calculó el grupo abierto.
    grouped_by: Vec<usize>,
    viewer: Option<Viewer>,
    /// Ancho de cada columna según su contenido, y un número que distingue la
    /// tabla para que no herede los anchos de un resultado anterior.
    widths: Option<(u64, Vec<f32>)>,
    pub edit: editing::Editing,
    /// Quien muestra la rejilla atiende las peticiones de edición.
    pub can_edit: bool,
}

/// Ancho que pide cada columna, mirando el encabezado y las primeras filas.
fn widths(ui: &egui::Ui, r: &ResultSet) -> Vec<f32> {
    let body = egui::TextStyle::Body.resolve(ui.style());
    let measure = |text: String| {
        ui.fonts(|f| f.layout_no_wrap(text, body.clone(), egui::Color32::PLACEHOLDER).size().x)
    };
    (0..r.columns.len())
        .map(|c| {
            // El encabezado va en negrita y puede llevar la flecha del orden.
            let title = measure(r.columns[c].clone()) + 22.0;
            let boolean = r.meta.as_ref().is_some_and(|m| m.kinds[c] == Kind::Bool);
            let longest = r
                .rows
                .iter()
                .take(500)
                .filter_map(|row| row[c].as_deref())
                .max_by_key(|v| v.chars().take(100).count());
            let content = match longest {
                _ if boolean => 30.0,
                Some(v) => measure(v.chars().take(100).collect::<String>().replace('\n', " \\n ")),
                None => measure("NULL".into()),
            };
            (title.max(content) + 12.0).clamp(40.0, 420.0)
        })
        .collect()
}

/// Casilla de un booleano: marcada, vacía, o con raya si es NULL. Sin valor
/// (fila nueva sin tocar) se ve apagada.
pub(super) fn checkbox(ui: &mut egui::Ui, value: Option<Option<&str>>, enabled: bool, changed: bool) -> egui::Response {
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(14.0), sense);
    let visuals = ui.visuals();
    let color = if changed { visuals.warn_fg_color } else { visuals.text_color() };
    let color = if value.is_none() { color.gamma_multiply(0.3) } else { color };
    let painter = ui.painter();
    painter.rect_stroke(rect.shrink(1.0), 2.0, egui::Stroke::new(1.0, color), egui::StrokeKind::Inside);
    let at = |x: f32, y: f32| rect.min + egui::vec2(x, y);
    match value {
        Some(Some("t")) => {
            let check = vec![at(3.0, 7.0), at(6.0, 10.0), at(11.0, 4.0)];
            painter.add(egui::Shape::line(check, egui::Stroke::new(2.0, color)));
        }
        Some(None) => {
            painter.line_segment([at(4.0, 7.0), at(10.0, 7.0)], egui::Stroke::new(2.0, color.gamma_multiply(0.6)));
        }
        _ => {}
    }
    response.on_hover_text(match value {
        Some(Some("t")) => "true",
        Some(Some(_)) => "false",
        Some(None) => "NULL",
        None => tr("por defecto"),
    })
}

/// true → false → NULL (si la columna lo admite) → true.
fn next_bool(value: Option<Option<&str>>, nullable: bool) -> Option<String> {
    match value {
        Some(Some("t")) => Some("f".into()),
        Some(Some(_)) if nullable => None,
        _ => Some("t".into()),
    }
}

/// Lo pedido desde una celda, que se atiende al terminar de dibujar.
#[derive(Default)]
struct Clicks {
    select: Option<(usize, usize)>,
    view: Option<(usize, usize)>,
    begin: Option<(Option<usize>, usize)>,
    set: Option<(Option<usize>, usize, Option<String>)>,
}

/// Dibuja el contenido de una celda, o su cuadro de texto si se está editando.
fn cell(ui: &mut egui::Ui, r: &ResultSet, edit: &mut editing::Editing, can_edit: bool, row: Option<usize>, c: usize, clicks: &mut Clicks) {
    let kind = r.meta.as_ref().map_or(Kind::Text, |m| m.kinds[c]);
    let right = kind == Kind::Number;
    if can_edit && edit.field(ui, r, row, c, right) {
        return;
    }
    let value = edit.value(r, row, c);
    let changed = edit.changed(row, c);
    if kind == Kind::Bool {
        let enabled = can_edit && edit.editable(r, row, c);
        // La casilla va centrada en su columna.
        let centered = egui::Layout::centered_and_justified(egui::Direction::LeftToRight);
        if ui.with_layout(centered, |ui| checkbox(ui, value, enabled, changed)).inner.clicked() {
            let source = r.meta.as_ref().and_then(|m| m.source.as_ref());
            let nullable = source.is_some_and(|s| !s.fields[c].not_null);
            clicks.set = Some((row, c, next_bool(value, nullable)));
            clicks.select = row.map(|i| (i, c));
        }
        return;
    }
    let mut text = match value {
        // Una celda enorme no debe frenar el dibujo.
        Some(Some(v)) => egui::RichText::new(v.chars().take(300).collect::<String>().replace('\n', " \\n ")),
        Some(None) => egui::RichText::new("NULL").weak().italics(),
        None => egui::RichText::new(tr("por defecto")).weak().italics(),
    };
    if changed {
        text = text.color(ui.visuals().warn_fg_color);
    }
    let label = egui::Label::new(text).truncate().selectable(false);
    if right {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.add(label));
    } else {
        ui.add(label);
    }
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Mode {
    #[default]
    Text,
    Json,
    Xml,
    Hex,
    Image,
}

pub(super) struct Viewer {
    column: String,
    text: String,
    bytes: Vec<u8>,
    json: Option<String>,
    xml: Option<String>,
    check: Option<xml::XmlCheck>,
    mode: Mode,
    image: Option<Result<egui::TextureHandle, String>>,
}

/// `bytea` llega como `\x0a1b…`; cualquier otro valor, tal cual.
fn bytes_of(value: &str) -> Vec<u8> {
    let hex = value.strip_prefix("\\x").filter(|h| h.len() % 2 == 0 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    match hex {
        Some(h) => (0..h.len()).step_by(2).filter_map(|i| u8::from_str_radix(&h[i..i + 2], 16).ok()).collect(),
        None => value.as_bytes().to_vec(),
    }
}

/// Contenido de `data:image/…;base64,…`.
fn data_uri(value: &str) -> Option<Vec<u8>> {
    let value = value.trim_start();
    if !value.get(..11).is_some_and(|p| p.eq_ignore_ascii_case("data:image/")) {
        return None;
    }
    let (head, body) = value.split_once(',')?;
    if !head.to_ascii_lowercase().ends_with(";base64") {
        return None;
    }
    base64(body)
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let (mut out, mut buffer, mut bits) = (Vec::with_capacity(text.len() / 4 * 3), 0u32, 0);
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace()) {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => return None,
        };
        buffer = (buffer << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out)
}

impl Viewer {
    pub(super) fn new(column: String, value: &str) -> Self {
        // En una imagen incrustada se conserva el texto y se decodifica aparte.
        let (bytes, text) = match data_uri(value) {
            Some(image) => (image, value.to_string()),
            None => {
                let bytes = bytes_of(value);
                let text = String::from_utf8_lossy(&bytes).into_owned();
                (bytes, text)
            }
        };
        let json = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .filter(|v| v.is_object() || v.is_array())
            .and_then(|v| serde_json::to_string_pretty(&v).ok());
        // Mal formado se muestra igual, para poder ver dónde falla.
        let xml = xml::looks_like(&text).then(|| xml::pretty(&text).unwrap_or_else(|| text.clone()));
        let mode = if image::guess_format(&bytes).is_ok() {
            Mode::Image
        } else if json.is_some() {
            Mode::Json
        } else if xml.is_some() {
            Mode::Xml
        } else {
            Mode::Text
        };
        Self { column, text, bytes, json, xml, check: None, mode, image: None }
    }

    fn hex(&self) -> String {
        let mut out = String::new();
        for (i, chunk) in self.bytes.chunks(16).take(4096).enumerate() {
            let hex: String = chunk.iter().map(|b| format!("{b:02X} ")).collect();
            let ascii: String =
                chunk.iter().map(|&b| if b.is_ascii_graphic() || b == b' ' { b as char } else { '.' }).collect();
            out += &format!("{:06X}  {hex:<48} {ascii}\n", i * 16);
        }
        out
    }

    fn texture(&self, ctx: &egui::Context) -> Result<egui::TextureHandle, String> {
        let mut reader = image::ImageReader::new(std::io::Cursor::new(&self.bytes))
            .with_guessed_format()
            .map_err(|e| e.to_string())?;
        // Una imagen enorme no debe agotar la memoria.
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        reader.limits(limits);
        let rgba = reader.decode().map_err(|_| tr("No es una imagen reconocida").to_string())?.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let color = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        Ok(ctx.load_texture("cell", color, Default::default()))
    }

    /// Botones y resultado de validar el XML.
    fn validation(&mut self, ui: &mut egui::Ui) {
        // El último XSD elegido se recuerda mientras la aplicación esté abierta.
        let key = egui::Id::new("xsd-path");
        let mut schema: Option<PathBuf> = ui.data(|d| d.get_temp(key));
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr("Comprobar formato")).clicked() {
                self.check = Some(xml::check(&self.text, None));
            }
            if ui.button(tr("Validar con XSD…")).clicked() {
                if let Some(file) = rfd::FileDialog::new().add_filter(tr("Esquema XSD"), &["xsd", "xml"]).pick_file() {
                    self.check = Some(xml::check(&self.text, Some(&file)));
                    ui.data_mut(|d| d.insert_temp(key, file.clone()));
                    schema = Some(file);
                }
            }
            if let Some(file) = &schema {
                let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if ui.button(fill(tr("Validar con «{}»"), &[&name])).on_hover_text(file.display().to_string()).clicked() {
                    self.check = Some(xml::check(&self.text, Some(file)));
                }
            }
        });
        if let Some(check) = &self.check {
            let color = if check.valid { egui::Color32::from_rgb(56, 161, 105) } else { ui.visuals().error_fg_color };
            egui::ScrollArea::vertical().id_salt("xml-check").max_height(180.0).show(ui, |ui| {
                ui.add(egui::Label::new(egui::RichText::new(&check.message).color(color)).wrap());
            });
        }
    }

    /// Devuelve falso cuando se cierra.
    pub(super) fn show(&mut self, ctx: &egui::Context, message: &mut Option<String>) -> bool {
        let mut open = true;
        egui::Window::new(fill(tr("Celda · {}"), &[&self.column]))
            .id(egui::Id::new("cell-viewer"))
            .open(&mut open)
            .default_size([560.0, 380.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.mode, Mode::Text, tr("Texto"));
                    ui.add_enabled_ui(self.json.is_some(), |ui| ui.selectable_value(&mut self.mode, Mode::Json, "JSON"));
                    ui.add_enabled_ui(self.xml.is_some(), |ui| ui.selectable_value(&mut self.mode, Mode::Xml, "XML"));
                    ui.selectable_value(&mut self.mode, Mode::Hex, "Hexadecimal");
                    ui.selectable_value(&mut self.mode, Mode::Image, tr("Imagen"));
                    ui.separator();
                    if ui.button(tr("Copiar texto")).clicked() {
                        ui.ctx().copy_text(self.text.clone());
                    }
                    if ui.button(tr("Guardar en archivo…")).clicked() {
                        let mut dialog = rfd::FileDialog::new();
                        if let Ok(format) = image::guess_format(&self.bytes) {
                            dialog = dialog.set_file_name(format!("{}.{}", self.column, format.extensions_str()[0]));
                        }
                        if let Some(file) = dialog.save_file() {
                            *message = Some(match std::fs::write(&file, &self.bytes) {
                                Ok(()) => fill(tr("Guardado en {}"), &[&file.display()]),
                                Err(e) => fill(tr("No se pudo guardar: {}"), &[&e]),
                            });
                        }
                    }
                });
                ui.weak(fill(tr("{} bytes"), &[&self.bytes.len()]));
                if self.mode == Mode::Xml {
                    self.validation(ui);
                }
                ui.separator();
                egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| match self.mode {
                    Mode::Image => {
                        if self.image.is_none() {
                            self.image = Some(self.texture(ui.ctx()));
                        }
                        match &self.image {
                            Some(Ok(texture)) => {
                                ui.add(egui::Image::new(texture).max_width(ui.available_width()));
                            }
                            Some(Err(e)) => {
                                ui.label(e);
                            }
                            None => {}
                        }
                    }
                    Mode::Hex => {
                        ui.monospace(self.hex());
                        if self.bytes.len() > 65_536 {
                            ui.weak(tr("Se muestran los primeros 64 KB."));
                        }
                    }
                    Mode::Xml => {
                        let full = self.xml.as_deref().unwrap_or_default();
                        let shown: String = full.chars().take(100_000).collect();
                        let dark = ui.visuals().dark_mode;
                        let mut job = egui::text::LayoutJob::default();
                        job.wrap.max_width = ui.available_width();
                        for (paint, part) in xml::paint(&shown) {
                            let color = super::code::paint_color(paint, dark);
                            job.append(part, 0.0, egui::TextFormat::simple(egui::FontId::monospace(13.0), color));
                        }
                        ui.add(egui::Label::new(job));
                        if shown.len() < full.len() {
                            ui.weak(tr("Texto recortado; guárdelo en un archivo para verlo entero."));
                        }
                    }
                    mode => {
                        let full = match (&self.json, mode) {
                            (Some(json), Mode::Json) => json,
                            _ => &self.text,
                        };
                        let shown: String = full.chars().take(100_000).collect();
                        ui.add(egui::Label::new(egui::RichText::new(&shown).monospace()).wrap());
                        if shown.len() < full.len() {
                            ui.weak(tr("Texto recortado; guárdelo en un archivo para verlo entero."));
                        }
                    }
                });
            });
        open
    }
}

/// Lo que se ve: columnas visibles y filas filtradas en su orden.
fn visible<'a>(r: &'a ResultSet, view: &View, columns: &[usize]) -> (Vec<&'a str>, Vec<Vec<Option<&'a str>>>) {
    let headers = columns.iter().map(|&c| r.columns[c].as_str()).collect();
    let rows = view.rows.iter().map(|&i| columns.iter().map(|&c| r.rows[i][c].as_deref()).collect()).collect();
    (headers, rows)
}

fn to_csv(r: &ResultSet, view: &View, columns: &[usize]) -> String {
    let (headers, rows) = visible(r, view, columns);
    let headers: Vec<String> = headers.into_iter().map(str::to_string).collect();
    let rows: Vec<excel::Row> = rows.into_iter().map(|r| r.into_iter().map(|v| v.map(str::to_string)).collect()).collect();
    excel::to_csv(&headers, &rows)
}

fn export(r: &ResultSet, view: &View, columns: &[usize]) -> Option<String> {
    let file = rfd::FileDialog::new()
        .add_filter("Excel", &["xlsx"])
        .add_filter("CSV", &["csv"])
        .add_filter("SQL (INSERT)", &["sql"])
        .set_file_name("datos.xlsx")
        .save_file()?;
    let result = if excel::is_spreadsheet(&file) {
        let (headers, rows) = visible(r, view, columns);
        excel::write_xlsx(&file, &headers, &rows)
    } else if file.extension().is_some_and(|e| e.eq_ignore_ascii_case("sql")) {
        let (headers, rows) = visible(r, view, columns);
        let table = file.file_stem().map_or_else(|| "tabla".into(), |s| s.to_string_lossy().into_owned());
        std::fs::write(&file, excel::to_inserts(&table, &headers, &rows)).map_err(Into::into)
    } else {
        std::fs::write(&file, to_csv(r, view, columns)).map_err(Into::into)
    };
    Some(match result {
        Ok(()) => fill(tr("Exportadas {} filas a {}"), &[&view.rows.len(), &file.display()]),
        Err(e) => format!("{e:#}"),
    })
}

fn toggle_group(o: &mut Options, c: usize) {
    if o.groups.contains(&c) {
        o.groups.retain(|&g| g != c);
    } else {
        o.groups.push(c);
    }
}

fn toggle_total(o: &mut Options, c: usize, agg: Agg) {
    if o.totals.contains(&(c, agg)) {
        o.totals.retain(|&t| t != (c, agg));
    } else {
        o.totals.push((c, agg));
    }
}

fn totals_menu(ui: &mut egui::Ui, o: &mut Options, c: usize, changed: &mut bool) {
    for agg in Agg::ALL {
        let mut on = o.totals.contains(&(c, agg));
        if ui.checkbox(&mut on, agg.label()).changed() {
            toggle_total(o, c, agg);
            *changed = true;
        }
    }
}

fn describe(totals: &[(usize, Agg, String)], column: usize) -> String {
    let found: Vec<String> =
        totals.iter().filter(|t| t.0 == column).map(|t| format!("{}: {}", t.1.label(), t.2)).collect();
    found.join(" · ")
}

/// Barra con filtro, agrupación, totales, columnas y exportación.
/// Columna que se está arrastrando desde un encabezado.
struct Dragged {
    grid: egui::Id,
    column: usize,
}

fn toolbar(ui: &mut egui::Ui, grid: egui::Id, r: &ResultSet, state: &mut State, message: &mut Option<String>) -> bool {
    let mut changed = false;
    let columns: Vec<usize> = (0..r.columns.len()).filter(|c| !state.hidden.contains(c)).collect();
    let o = &mut state.options;
    ui.horizontal_wrapped(|ui| {
        let filter = egui::TextEdit::singleline(&mut o.filter).hint_text(tr("Filtrar filas")).desired_width(160.0);
        changed |= ui.add(filter).changed();
        ui.menu_button(tr("Agrupar"), |ui| {
            for (c, name) in r.columns.iter().enumerate() {
                let mut on = o.groups.contains(&c);
                if ui.checkbox(&mut on, name).changed() {
                    toggle_group(o, c);
                    changed = true;
                }
            }
        });
        ui.menu_button(tr("Totales"), |ui| {
            for (c, name) in r.columns.iter().enumerate() {
                ui.menu_button(name, |ui| totals_menu(ui, o, c, &mut changed));
            }
        });
        ui.menu_button(tr("Columnas"), |ui| {
            for (c, name) in r.columns.iter().enumerate() {
                let mut on = !state.hidden.contains(&c);
                if ui.checkbox(&mut on, name).changed() && !state.hidden.remove(&c) {
                    state.hidden.insert(c);
                }
            }
        });
        let cell = state.selected.and_then(|(row, c)| Some((c, r.rows.get(row)?.get(c)?.as_deref()?)));
        if ui.add_enabled(cell.is_some(), egui::Button::new(tr("Ver celda"))).clicked() {
            state.viewer = cell.map(|(c, v)| Viewer::new(r.columns[c].clone(), v));
        }
        if ui.add_enabled(cell.is_some(), egui::Button::new(tr("Copiar celda"))).clicked() {
            ui.ctx().copy_text(cell.map_or_else(String::new, |(_, v)| v.to_string()));
        }
        if let Some(view) = &state.view {
            if ui.button(tr("Copiar como CSV")).clicked() {
                ui.ctx().copy_text(to_csv(r, view, &columns));
            }
            if ui.button("Copiar como INSERT").on_hover_text(tr("Para la tabla «tabla»: cambie el nombre al pegar")).clicked() {
                let (headers, rows) = visible(r, view, &columns);
                ui.ctx().copy_text(excel::to_inserts("tabla", &headers, &rows));
            }
            if ui.button(tr("Exportar vista…")).on_hover_text(tr("Excel, CSV o INSERT (el nombre del archivo es la tabla)")).clicked() {
                *message = export(r, view, &columns);
            }
        }
    });
    // Cuadro de agrupación: recibe encabezados arrastrados.
    let dragging = egui::DragAndDrop::payload::<Dragged>(ui.ctx()).is_some_and(|d| d.grid == grid);
    let mut frame = egui::Frame::group(ui.style());
    if dragging {
        frame = frame.stroke(ui.visuals().selection.stroke);
    }
    let zone = frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            if o.groups.is_empty() {
                ui.weak(tr("Arrastre aquí el encabezado de una columna para agrupar"));
            }
            let mut ungroup = None;
            for &c in &o.groups {
                if ui.button(format!("{}  ×", r.columns[c])).clicked() {
                    ungroup = Some(c);
                }
            }
            if let Some(c) = ungroup {
                toggle_group(o, c);
                changed = true;
            }
        });
    });
    if let Some(dropped) = zone.response.dnd_release_payload::<Dragged>() {
        if dropped.grid == grid && !o.groups.contains(&dropped.column) {
            o.groups.push(dropped.column);
            changed = true;
        }
    }
    if !o.equals.is_empty() {
        ui.horizontal_wrapped(|ui| {
            let mut unfilter = None;
            for (i, (c, v)) in o.equals.iter().enumerate() {
                let v = v.as_deref().unwrap_or("NULL");
                if ui.button(format!("{} = {v}  ×", r.columns[*c])).clicked() {
                    unfilter = Some(i);
                }
            }
            if let Some(i) = unfilter {
                o.equals.remove(i);
                changed = true;
            }
        });
    }
    changed
}

/// Flechas e Intro, si nadie está escribiendo: (filas, columnas, intro).
pub(super) fn keys(ui: &egui::Ui) -> (isize, isize, bool) {
    if ui.ctx().wants_keyboard_input() {
        return (0, 0, false);
    }
    ui.input_mut(|i| {
        let mut key = |k| isize::from(i.consume_key(egui::Modifiers::NONE, k));
        let rows = key(egui::Key::ArrowDown) - key(egui::Key::ArrowUp);
        let columns = key(egui::Key::ArrowRight) - key(egui::Key::ArrowLeft);
        (rows, columns, key(egui::Key::Enter) != 0)
    })
}

/// La posición a `step` de `at`, sin salirse.
pub(super) fn stepped(at: usize, step: isize, len: usize) -> usize {
    at.saturating_add_signed(step).min(len.saturating_sub(1))
}

fn table(ui: &mut egui::Ui, grid: egui::Id, r: &ResultSet, state: &mut State) -> bool {
    let mut changed = false;
    let Some(view) = &state.view else { return false };
    let o = &mut state.options;
    // Se decide por lo que se va a dibujar: al quitar un grupo desde la barra,
    // la vista sigue agrupada hasta el siguiente cuadro.
    let grouped = matches!(view.lines.first(), Some(Line::Group { .. }));
    // Las columnas agrupadas se ven en las filas de grupo.
    let columns: Vec<usize> =
        (0..r.columns.len()).filter(|c| !state.hidden.contains(c) && !o.groups.contains(c)).collect();
    let footer = usize::from(!view.totals.is_empty());
    let (mut collapse, mut equals) = (None, None);
    let mut clicks = Clicks::default();
    let can_edit = state.can_edit;
    let new_row = usize::from(!grouped && state.edit.draft.as_ref().is_some_and(|d| d.row.is_none()));
    let edit = &mut state.edit;
    // Con las flechas se cambia de celda; las filas de grupo se saltan.
    let (mut moved, mut scroll_to) = (false, None);
    if edit.cell.is_none() && state.viewer.is_none() {
        if let Some((row, column)) = state.selected {
            let (down, right, enter) = keys(ui);
            if down != 0 || right != 0 {
                let lines: Vec<(usize, usize)> = view
                    .lines
                    .iter()
                    .enumerate()
                    .filter_map(|(at, line)| match line {
                        Line::Row(i) => Some((at, *i)),
                        Line::Group { .. } => None,
                    })
                    .collect();
                let found = lines.iter().position(|l| l.1 == row);
                let across = columns.iter().position(|&c| c == column);
                if let (Some(found), Some(across)) = (found, across) {
                    let (line, row) = lines[stepped(found, down, lines.len())];
                    state.selected = Some((row, columns[stepped(across, right, columns.len())]));
                    (moved, scroll_to) = (true, Some(line));
                }
            } else if enter && can_edit && edit.editable(r, Some(row), column) {
                clicks.begin = Some((Some(row), column));
            }
        }
    }
    let selected = state.selected;
    let widths = state.widths.as_ref().map(|w| &w.1);
    let width = |c: usize| widths.map_or(150.0, |w| w[c]);
    egui::ScrollArea::horizontal().show(ui, |ui| {
        let mut builder = TableBuilder::new(ui).striped(true).auto_shrink(false).sense(egui::Sense::click());
        if let Some(line) = scroll_to {
            builder = builder.scroll_to_row(line, None);
        }
        if grouped {
            builder = builder.column(Column::initial(260.0).at_least(80.0).resizable(true).clip(true));
        }
        for &c in &columns {
            builder = builder.column(Column::initial(width(c)).at_least(30.0).resizable(true).clip(true));
        }
        builder
            .header(22.0, |mut header| {
                if grouped {
                    header.col(|ui| {
                        let arrow = if o.groups_descending { "⬇" } else { "⬆" };
                        let title = egui::RichText::new(fill(tr("Grupo {}"), &[&arrow])).strong();
                        let label = egui::Label::new(title).selectable(false).sense(egui::Sense::click());
                        if ui.add(label).on_hover_text(tr("Clic: invertir el orden de los grupos")).clicked() {
                            o.groups_descending = !o.groups_descending;
                            changed = true;
                        }
                    });
                }
                for &c in &columns {
                    header.col(|ui| {
                        // El encabezado siempre se dibuja: sirve para seguir a la celda.
                        if moved && selected.is_some_and(|s| s.1 == c) {
                            ui.scroll_to_rect(ui.max_rect(), None);
                        }
                        let arrow = match o.sort {
                            Some((s, up)) if s == c => if up { " ⬆" } else { " ⬇" },
                            _ => "",
                        };
                        let title = egui::RichText::new(format!("{}{arrow}", r.columns[c])).strong();
                        let label = egui::Label::new(title).truncate().selectable(false).sense(egui::Sense::click_and_drag());
                        let response = ui.add(label);
                        response.dnd_set_drag_payload(Dragged { grid, column: c });
                        // El nombre acompaña al puntero mientras se arrastra.
                        if let Some(position) = response.interact_pointer_pos().filter(|_| response.dragged()) {
                            egui::Area::new(grid.with("dragged"))
                                .order(egui::Order::Tooltip)
                                .fixed_pos(position + egui::vec2(12.0, 8.0))
                                .show(ui.ctx(), |ui| {
                                    egui::Frame::popup(ui.style()).show(ui, |ui| ui.label(&r.columns[c]));
                                });
                        }
                        // Clic: ascendente, descendente, sin orden.
                        if response.clicked() {
                            o.sort = match o.sort {
                                Some((s, true)) if s == c => Some((c, false)),
                                Some((s, false)) if s == c => None,
                                _ => Some((c, true)),
                            };
                            changed = true;
                        }
                        response.on_hover_text(tr("Clic: ordenar. Arrastrar: agrupar. Clic derecho: más opciones")).context_menu(|ui| {
                            if ui.button(tr("Agrupar por esta columna")).clicked() {
                                toggle_group(o, c);
                                changed = true;
                                ui.close_menu();
                            }
                            ui.menu_button(tr("Totales"), |ui| totals_menu(ui, o, c, &mut changed));
                            if ui.button(tr("Ocultar columna")).clicked() {
                                state.hidden.insert(c);
                                ui.close_menu();
                            }
                        });
                    });
                }
            })
            .body(|body| {
                body.rows(20.0, view.lines.len() + new_row + footer, |mut row| match view.lines.get(row.index()) {
                    Some(Line::Group { depth, column, value, key, count, totals }) => {
                        row.col(|ui| {
                            let mark = if view::is_open(&o.open, key) { "-" } else { "+" };
                            let value = value.as_deref().unwrap_or("NULL");
                            let text = format!("{}{mark} {}: {value} ({count})", "    ".repeat(*depth), r.columns[*column]);
                            let label = egui::Label::new(egui::RichText::new(text).strong()).truncate();
                            if ui.add(label.sense(egui::Sense::click())).clicked() {
                                collapse = Some(key.clone());
                            }
                        });
                        for &c in &columns {
                            row.col(|ui| {
                                ui.strong(describe(totals, c));
                            });
                        }
                    }
                    Some(Line::Row(i)) => {
                        let i = *i;
                        // Se marca la fila entera, para no perderla al desplazarse.
                        row.set_selected(selected.is_some_and(|s| s.0 == i));
                        if grouped {
                            row.col(|_| {});
                        }
                        for &c in &columns {
                            let current = selected == Some((i, c));
                            let value = &r.rows[i][c];
                            let (_, response) = row.col(|ui| {
                                if current {
                                    // Recuadro para distinguir la celda dentro de la fila.
                                    let stroke = egui::Stroke::new(2.0, ui.visuals().strong_text_color());
                                    ui.painter().rect_stroke(ui.max_rect(), 2.0, stroke, egui::StrokeKind::Inside);
                                }
                                cell(ui, r, edit, can_edit, Some(i), c, &mut clicks);
                            });
                            if response.clicked() || response.secondary_clicked() {
                                clicks.select = Some((i, c));
                            }
                            let editable = can_edit && edit.editable(r, Some(i), c);
                            if response.double_clicked() {
                                let boolean = r.meta.as_ref().is_some_and(|m| m.kinds[c] == Kind::Bool);
                                // Las imágenes se ven; lo demás se edita si se puede.
                                if editable && !value.as_deref().is_some_and(|v| v.starts_with("data:")) {
                                    if !boolean {
                                        clicks.begin = Some((Some(i), c));
                                    }
                                } else if can_edit && edit.draft.as_ref().is_some_and(|d| d.row != Some(i)) {
                                    clicks.begin = Some((Some(i), c));
                                } else {
                                    clicks.view = Some((i, c));
                                }
                            }
                            response.context_menu(|ui| {
                                if ui.button(tr("Copiar")).clicked() {
                                    ui.ctx().copy_text(value.clone().unwrap_or_default());
                                    ui.close_menu();
                                }
                                if editable && ui.button(tr("Editar")).clicked() {
                                    clicks.begin = Some((Some(i), c));
                                    ui.close_menu();
                                }
                                if editable && ui.button(tr("Poner NULL")).clicked() {
                                    clicks.set = Some((Some(i), c, None));
                                    ui.close_menu();
                                }
                                if ui.button(tr("Ver celda")).clicked() {
                                    clicks.view = Some((i, c));
                                    ui.close_menu();
                                }
                                if ui.button(tr("Filtrar por este valor")).clicked() {
                                    equals = Some((c, value.clone()));
                                    ui.close_menu();
                                }
                            });
                        }
                    }
                    None if row.index() < view.lines.len() + new_row => {
                        // La fila nueva, todavía sin guardar.
                        for &c in &columns {
                            let (_, response) = row.col(|ui| cell(ui, r, edit, can_edit, None, c, &mut clicks));
                            if response.clicked() || response.double_clicked() {
                                clicks.begin = Some((None, c));
                            }
                        }
                    }
                    None => {
                        if grouped {
                            row.col(|ui| {
                                ui.strong(tr("Totales"));
                            });
                        }
                        for &c in &columns {
                            row.col(|ui| {
                                let text = describe(&view.totals, c);
                                ui.add(egui::Label::new(egui::RichText::new(&text).strong()).truncate())
                                    .on_hover_text(&text);
                            });
                        }
                    }
                });
            });
    });
    if let Some(at) = clicks.select {
        state.selected = Some(at);
    }
    if let Some((i, c)) = clicks.view {
        state.viewer = r.rows[i][c].as_deref().map(|v| Viewer::new(r.columns[c].clone(), v));
    }
    if let Some((row, c, value)) = clicks.set {
        state.edit.cell = None;
        state.edit.set(r, row, c, value);
    }
    // Booleanos: no se escriben, se marcan.
    if let Some((row, c)) = clicks.begin.filter(|b| r.meta.as_ref().is_none_or(|m| m.kinds[b.1] != Kind::Bool)) {
        state.edit.begin(r, row, c);
    }
    if let Some(key) = collapse {
        // Abrir uno cierra los demás; volver a pulsarlo lo cierra.
        o.open = if view::is_open(&o.open, &key) { view::parent(&key).to_string() } else { key };
        changed = true;
    }
    if let Some(filter) = equals {
        o.equals.push(filter);
        changed = true;
    }
    changed
}

/// Devuelve un mensaje para la barra de estado, si lo hay.
pub fn show(ui: &mut egui::Ui, tab: u64, results: &[ResultSet], shown: &mut usize, state: &mut State) -> Option<String> {
    let mut message = None;
    if results.len() > 1 {
        let free = !state.edit.pending();
        ui.add_enabled_ui(free, |ui| ui.horizontal_wrapped(|ui| {
            for i in 0..results.len() {
                if ui.selectable_value(shown, i, fill(tr("Resultado {}"), &[&(i + 1)])).changed() {
                    *state = State { can_edit: state.can_edit, ..Default::default() };
                }
            }
        }));
    }
    let Some(r) = results.get(*shown) else {
        ui.label(tr("Sentencia ejecutada."));
        return None;
    };
    if r.columns.is_empty() {
        ui.label(fill(tr("Sentencia ejecutada. Filas afectadas: {}"), &[&r.count]));
        return None;
    }
    // Al cambiar la agrupación solo queda abierto el grupo de la fila seleccionada.
    if state.options.groups != state.grouped_by {
        state.grouped_by = state.options.groups.clone();
        let selected = state.selected.and_then(|(row, _)| r.rows.get(row));
        state.options.open = selected.map_or_else(String::new, |row| view::path(row, &state.options.groups));
        state.view = None;
    }
    if state.view.is_none() {
        state.view = Some(view::build(&r.rows, &state.options));
    }
    if state.widths.is_none() {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        state.widths = Some((NEXT.fetch_add(1, Ordering::Relaxed), widths(ui, r)));
    }
    let grid = egui::Id::new(("grid", tab, *shown));
    let mut changed = toolbar(ui, grid, r, state, &mut message);
    if state.can_edit {
        editing::toolbar(ui, r, state);
        editing::long_text(ui.ctx(), r, &mut state.edit);
    }
    ui.horizontal(|ui| {
        let matching = state.view.as_ref().map_or(0, |v| v.rows.len());
        ui.label(if matching == r.rows.len() {
            fill(tr("{} filas"), &[&r.count])
        } else {
            fill(tr("{} de {} filas"), &[&matching, &r.rows.len()])
        });
        if r.truncated() {
            let warning = fill(tr("cargadas {}: orden, grupos y totales solo consideran esas"), &[&r.rows.len()]);
            ui.colored_label(ui.visuals().warn_fg_color, warning);
        }
        let editable = state.can_edit && r.meta.as_ref().is_some_and(|m| m.source.is_some());
        ui.weak(if editable { tr("Doble clic en una celda para editarla.") } else { tr("Doble clic en una celda para verla.") });
    });
    let generation = state.widths.as_ref().map_or(0, |w| w.0);
    ui.push_id((tab, *shown, generation), |ui| changed |= table(ui, grid, r, state));
    if let Some(viewer) = &mut state.viewer {
        if !viewer.show(ui.ctx(), &mut message) {
            state.viewer = None;
        }
    }
    if changed {
        state.view = None;
        ui.ctx().request_repaint();
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_embedded_images() {
        // PNG de 1×1.
        let uri = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg==";
        let viewer = Viewer::new("foto".into(), uri);
        assert!(viewer.mode == Mode::Image);
        assert_eq!(viewer.text, uri);
        let image = viewer.texture(&egui::Context::default()).unwrap();
        assert_eq!(image.size(), [1, 1]);
        assert_eq!(base64("aG9s\nYQ").as_deref(), Some(&b"hola"[..]));
        for other in ["data:image/png,abc", "data:text/plain;base64,aG9sYQ==", "data:image/png;base64,¿?"] {
            assert!(Viewer::new("x".into(), other).mode == Mode::Text, "{other}");
        }
    }

    fn draw(result: &ResultSet, state: &mut State) {
        let _ = egui::Context::default().run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                table(ui, egui::Id::new("test"), result, state);
            });
        });
    }

    #[test]
    fn survives_grouping_changes_before_the_view_is_rebuilt() {
        let row = vec![Some("a".to_string()), Some("1".to_string())];
        let result = ResultSet { columns: vec!["x".into(), "y".into()], rows: vec![row], count: 1, meta: None };
        let mut state = State::default();
        state.options.groups = vec![0];
        state.view = Some(view::build(&result.rows, &state.options));
        state.options.groups.clear();
        draw(&result, &mut state);
        // Y al revés: se agrupa sobre una vista sin grupos.
        state.view = Some(view::build(&result.rows, &state.options));
        state.options.groups = vec![0];
        draw(&result, &mut state);
    }
}

#[cfg(test)]
mod editing_tests {
    use super::*;
    use crate::core::{
        catalog::Column as Field,
        result::{Edit, Meta, Source},
    };
    use std::sync::Arc;

    fn result() -> ResultSet {
        let field = |name: &str, key: bool| Field {
            name: name.into(),
            data_type: "text".into(),
            not_null: key,
            default: None,
            primary_key: key,
            identity: false,
            generated: false,
            unique: None,
            comment: None,
        };
        let source = Source {
            schema: "s".into(),
            table: "t".into(),
            fields: vec![field("id", true), field("ok", false), field("nombre", false)],
            editable: vec![true, true, true],
        };
        ResultSet {
            columns: vec!["id".into(), "ok".into(), "nombre".into()],
            rows: vec![vec![Some("1".into()), Some("t".into()), None], vec![Some("2".into()), None, Some("b".into())]],
            count: 2,
            meta: Some(Arc::new(Meta { kinds: vec![Kind::Number, Kind::Bool, Kind::Text], source: Some(source), ..Default::default() })),
        }
    }

    #[test]
    fn keeps_one_pending_row_and_applies_the_answer() {
        let mut r = result();
        let mut state = State { can_edit: true, ..Default::default() };
        state.edit.set(&r, Some(0), 1, next_bool(Some(Some("t")), true));
        assert!(state.edit.pending());
        // Con una fila en edición no se toca otra.
        state.edit.set(&r, Some(1), 2, Some("z".into()));
        assert_eq!(state.edit.value(&r, Some(1), 2), Some(Some("b")));
        // Volver al valor original la deja sin cambios.
        state.edit.set(&r, Some(0), 1, Some("t".into()));
        assert!(!state.edit.pending());

        state.finish(&mut r, Edit::Delete(0), Ok(None)).unwrap();
        assert_eq!((r.rows.len(), r.count), (1, 1));
        let row = vec![Some("3".into()), Some("f".into()), Some("c".into())];
        state.finish(&mut r, Edit::Insert(Default::default()), Ok(Some(row))).unwrap();
        assert_eq!(r.rows[1][2].as_deref(), Some("c"));
        assert!(state.finish(&mut r, Edit::Reload(0), Err(anyhow::anyhow!("x"))).is_err());
    }

    #[test]
    fn draws_with_a_new_row() {
        let r = result();
        let mut state = State { can_edit: true, ..Default::default() };
        state.edit.draft = Some(editing::Draft { row: None, values: Default::default() });
        let _ = egui::Context::default().run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut shown = 0;
                super::show(ui, 1, std::slice::from_ref(&r), &mut shown, &mut state);
            });
        });
        assert!(state.widths.is_some() && state.edit.pending());
    }

    #[test]
    fn booleans_cycle() {
        assert_eq!(next_bool(Some(Some("t")), true).as_deref(), Some("f"));
        assert_eq!(next_bool(Some(Some("f")), true), None);
        assert_eq!(next_bool(Some(Some("f")), false).as_deref(), Some("t"));
        assert_eq!(next_bool(Some(None), true).as_deref(), Some("t"));
    }
}
