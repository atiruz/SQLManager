//! Ventana del diagrama de un esquema: dibuja lo que coloca `core::diagram`.
use crate::core::i18n::{fill, tr};
use super::editor::Panel;
use super::icons::{self, Glyph};
use super::tree::visible_schemas;
use super::App;
use crate::core::catalog::{Object, ObjectKind};
use crate::core::diagram::{self, Diagram, HEADER, ROW};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Stroke};

pub struct DiagramView {
    pub(super) conn: i64,
    pub(super) schema: String,
    /// `None` mientras se lee.
    data: Option<Result<Diagram, String>>,
    zoom: f32,
}

impl App {
    pub(super) fn open_diagram(&mut self, conn: i64, schema: String) {
        if self.session(conn).is_none() {
            return;
        }
        self.active = Some(conn);
        let found = self.editor.find_panel(|p| matches!(p, Panel::Diagram(d) if d.conn == conn));
        let tab = match found {
            Some(tab) => {
                self.editor.activate(tab);
                tab
            }
            None => {
                let view = DiagramView { conn, schema: schema.clone(), data: None, zoom: 1.0 };
                self.editor.add_panel(String::new(), Panel::Diagram(Box::new(view)))
            }
        };
        self.load_diagram(tab, schema);
    }

    fn load_diagram(&mut self, tab: u64, schema: String) {
        let Some(Panel::Diagram(view)) = self.editor.panel_mut(tab) else { return };
        let conn = view.conn;
        (view.schema, view.data) = (schema.clone(), None);
        let database = self.profile(conn).map_or_else(String::new, |p| p.database.clone());
        self.editor.set_title(tab, fill(tr("Diagrama · {} · {}"), &[&database, &schema]));
        let Some(session) = self.session(conn) else { return };
        let task = async move { diagram::load(&session.meta, &schema).await.map(|d| (schema, d)) };
        self.spawn_for(conn, task, move |app, result| {
            let Some(Panel::Diagram(view)) = app.editor.panel_mut(tab) else { return };
            match result {
                // Se descarta si entretanto se eligió otro esquema.
                Ok((schema, d)) if schema == view.schema => view.data = Some(Ok(d)),
                Ok(_) => {}
                Err(e) => view.data = Some(Err(format!("{e:#}"))),
            }
        });
    }

    pub(super) fn diagram_ui(&mut self, ctx: &egui::Context, tab: u64) {
        let Some(Panel::Diagram(view)) = self.editor.panel_mut(tab) else { return };
        let (conn, current) = (view.conn, view.schema.clone());
        let mut schemas: Vec<String> = match (self.profile(conn), self.links.get(&conn)) {
            (Some(p), Some(link)) => visible_schemas(p, &link.objects).cloned().collect(),
            _ => Vec::new(),
        };
        if !schemas.contains(&current) {
            schemas.push(current.clone());
        }
        let Some(Panel::Diagram(view)) = self.editor.panel_mut(tab) else { return };
        let (mut chosen, mut open) = (None, None);
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(tr("Esquema"));
                egui::ComboBox::from_id_salt("diagram-schema").selected_text(&current).show_ui(ui, |ui| {
                    for s in &schemas {
                        if ui.selectable_label(*s == current, s).clicked() {
                            chosen = Some(s.clone());
                        }
                    }
                });
                if ui.button(tr("Actualizar")).clicked() {
                    chosen = Some(current.clone());
                }
                ui.separator();
                if ui.button("−").on_hover_text(tr("Alejar")).clicked() {
                    view.zoom = (view.zoom - 0.1).max(0.3);
                }
                if ui.button(format!("{:.0} %", view.zoom * 100.0)).on_hover_text(tr("Tamaño real")).clicked() {
                    view.zoom = 1.0;
                }
                if ui.button("+").on_hover_text(tr("Acercar")).clicked() {
                    view.zoom = (view.zoom + 0.1).min(2.0);
                }
                if let Some(Ok(d)) = &view.data {
                    ui.weak(fill(tr("{} tablas · {} relaciones · doble clic abre una tabla"), &[&d.tables.len(), &d.links.len()]));
                }
            });
            ui.separator();
            match &view.data {
                None => {
                    ui.spinner();
                }
                Some(Err(e)) => {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                Some(Ok(d)) if d.tables.is_empty() => {
                    icons::empty_state(ui, Glyph::Object, tr("Sin tablas"), tr("Este esquema no tiene tablas."));
                }
                Some(Ok(d)) => {
                    egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| open = canvas(ui, d, view.zoom));
                }
            }
        });
        if let Some(schema) = chosen {
            self.load_diagram(tab, schema);
        }
        if let Some(object) = open {
            self.open_object(conn, object);
        }
    }
}

/// Devuelve la tabla en la que se hizo doble clic.
fn canvas(ui: &mut egui::Ui, d: &Diagram, zoom: f32) -> Option<Object> {
    let size = vec2(d.width as f32, d.height as f32) * zoom;
    let (area, response) = ui.allocate_exact_size(size.max(ui.available_size()), egui::Sense::click());
    let at = |x: f64, y: f64| area.min + vec2(x as f32, y as f32) * zoom;
    let visuals = ui.visuals().clone();
    let accent = visuals.selection.bg_fill;
    let line = Stroke::new(1.5 * zoom, visuals.weak_text_color());
    let painter = ui.painter_at(ui.clip_rect());
    for l in &d.links {
        let points = [at(l.x1, l.y1), at(l.cx1, l.cy1), at(l.cx2, l.cy2), at(l.x2, l.y2)];
        painter.add(egui::epaint::CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, line));
        // Punto en el extremo referenciado.
        painter.circle_filled(points[3], 3.5 * zoom, visuals.weak_text_color());
    }
    let pointer = response.double_clicked().then(|| response.interact_pointer_pos()).flatten();
    let font = FontId::proportional(12.0 * zoom);
    let mut open = None;
    for t in &d.tables {
        let rect = Rect::from_min_size(at(t.x, t.y), vec2(t.width as f32, t.height as f32) * zoom);
        if pointer.is_some_and(|p| rect.contains(p)) {
            open = Some(Object {
                schema: t.schema.clone(),
                name: t.name.clone(),
                kind: ObjectKind::Table,
                oid: t.oid,
                flavor: Default::default(),
            });
        }
        if !ui.clip_rect().intersects(rect) {
            continue;
        }
        let radius = 6.0 * zoom;
        painter.rect_filled(rect, radius, visuals.extreme_bg_color);
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER as f32 * zoom));
        painter.rect_filled(header, radius, accent);
        painter.rect_stroke(rect, radius, Stroke::new(1.0, visuals.weak_text_color()), egui::StrokeKind::Inside);
        let inside = painter.with_clip_rect(rect.intersect(ui.clip_rect()));
        let title = FontId::proportional(13.0 * zoom);
        inside.text(header.center(), Align2::CENTER_CENTER, &t.title, title, visuals.strong_text_color());
        for (i, c) in t.columns.iter().enumerate() {
            let y = header.bottom() + (ROW as f32 * (i as f32 + 0.5) + 2.0) * zoom;
            let (mark, color) = match (c.primary, c.foreign) {
                (true, _) => ("PK", accent),
                (false, true) => ("FK", visuals.hyperlink_color),
                _ => ("", visuals.text_color()),
            };
            let x = rect.left() + 8.0 * zoom;
            inside.text(pos2(x, y), Align2::LEFT_CENTER, mark, FontId::proportional(9.0 * zoom), color);
            inside.text(pos2(x + 20.0 * zoom, y), Align2::LEFT_CENTER, &c.name, font.clone(), visuals.text_color());
            let right = pos2(rect.right() - 8.0 * zoom, y);
            inside.text(right, Align2::RIGHT_CENTER, &c.kind, font.clone(), visuals.weak_text_color());
        }
    }
    open
}
