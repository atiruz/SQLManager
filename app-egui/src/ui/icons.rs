//! Iconos del árbol, dibujados a mano para no depender de la fuente.
use crate::core::catalog::{Flavor, ObjectKind};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Painter, Rect, Shape, Stroke, StrokeKind};

/// Lado del cuadro que ocupa un icono.
pub const SIZE: f32 = 14.0;

const BLUE: Color32 = Color32::from_rgb(66, 153, 225);
const GREEN: Color32 = Color32::from_rgb(72, 187, 120);
const PURPLE: Color32 = Color32::from_rgb(159, 122, 234);
const ORANGE: Color32 = Color32::from_rgb(237, 137, 54);
const TEAL: Color32 = Color32::from_rgb(56, 178, 172);
const AMBER: Color32 = Color32::from_rgb(214, 158, 46);
const RED: Color32 = Color32::from_rgb(229, 100, 100);
const GRAY: Color32 = Color32::from_rgb(160, 160, 160);

/// Carpeta: identifica un esquema.
pub fn schema(painter: &Painter, at: Rect) {
    let tab = Rect::from_min_size(at.min + vec2(1.0, 2.0), vec2(6.0, 3.0));
    let body = Rect::from_min_max(at.min + vec2(1.0, 4.0), at.max - vec2(1.0, 2.0));
    painter.rect_filled(tab, 1.0, AMBER);
    painter.rect_filled(body, 1.5, AMBER);
}

pub fn object(painter: &Painter, at: Rect, kind: ObjectKind, flavor: Flavor) {
    match kind {
        ObjectKind::Table => grid(painter, at, BLUE),
        ObjectKind::ForeignTable => {
            grid(painter, at, PURPLE);
            letter(painter, at.translate(vec2(2.0, 2.0)), "↗", Color32::WHITE);
        }
        ObjectKind::View => eye(painter, at, GREEN),
        ObjectKind::MaterializedView => {
            painter.rect_filled(at.shrink(1.0), 2.0, GREEN.gamma_multiply(0.35));
            eye(painter, at, GREEN);
        }
        ObjectKind::Sequence => badge(painter, at, TEAL, "#"),
        ObjectKind::Function => match flavor {
            // Círculo: un valor. Cuadro con filas: un conjunto (SETOF o TABLE).
            Flavor::Value => {
                painter.circle_filled(at.center(), SIZE / 2.0 - 0.5, ORANGE);
                letter(painter, at, "ƒ", Color32::WHITE);
            }
            Flavor::Set => {
                let box_ = at.shrink(0.5);
                painter.rect_filled(box_, 2.0, PURPLE);
                letter(painter, at.translate(vec2(-3.0, 0.0)), "ƒ", Color32::WHITE);
                for y in [4.0, 7.0, 10.0] {
                    let line = [at.min + vec2(7.5, y), at.min + vec2(12.0, y)];
                    painter.line_segment(line, Stroke::new(1.4, Color32::WHITE));
                }
            }
            Flavor::Procedure => badge(painter, at, TEAL, "P"),
        },
        ObjectKind::Type => badge(painter, at, GRAY, "T"),
        ObjectKind::Index => badge(painter, at, AMBER, "I"),
        ObjectKind::Trigger => {
            // Rayo.
            let p = |x: f32, y: f32| at.min + vec2(x, y);
            for triangle in [[p(8.5, 0.5), p(2.5, 8.0), p(7.5, 8.0)], [p(6.5, 6.0), p(11.5, 6.0), p(5.5, 13.5)]] {
                painter.add(Shape::convex_polygon(triangle.to_vec(), RED, Stroke::NONE));
            }
        }
    }
}

fn badge(painter: &Painter, at: Rect, color: Color32, text: &str) {
    painter.rect_filled(at.shrink(0.5), 2.0, color);
    letter(painter, at, text, Color32::WHITE);
}

fn letter(painter: &Painter, at: Rect, text: &str, color: Color32) {
    painter.text(at.center(), Align2::CENTER_CENTER, text, FontId::proportional(11.0), color);
}

fn grid(painter: &Painter, at: Rect, color: Color32) {
    let table = Rect::from_min_max(at.min + vec2(1.0, 2.0), at.max - vec2(1.0, 2.0));
    let line = Stroke::new(1.0, color);
    painter.rect_filled(Rect::from_min_size(table.min, vec2(table.width(), 3.0)), 0.0, color);
    painter.rect_stroke(table, 0.0, line, StrokeKind::Inside);
    painter.line_segment([pos2(table.center().x, table.top()), pos2(table.center().x, table.bottom())], line);
    painter.line_segment([pos2(table.left(), table.center().y + 1.5), pos2(table.right(), table.center().y + 1.5)], line);
}

fn eye(painter: &Painter, at: Rect, color: Color32) {
    let c = at.center();
    let outline: Vec<egui::Pos2> = [(-6.5, 0.0), (-3.5, -3.0), (0.0, -4.0), (3.5, -3.0), (6.5, 0.0), (3.5, 3.0), (0.0, 4.0), (-3.5, 3.0)]
        .iter()
        .map(|&(x, y)| c + vec2(x, y))
        .collect();
    painter.add(Shape::closed_line(outline, Stroke::new(1.3, color)));
    painter.circle_filled(c, 2.0, color);
}

/// Iconos de botones y ventanas: trazos del color del texto.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Glyph {
    Plus,
    Minus,
    Pencil,
    Refresh,
    Check,
    Cross,
    Play,
    Stop,
    Undo,
    Bolt,
    Gear,
    Chart,
    Disk,
    User,
    Users,
    Clock,
    Download,
    Server,
    Database,
    Query,
    Object,
    Search,
    Wrench,
}

/// Espacios que reservan el sitio del icono delante del texto.
const ROOM: &str = "      ";

pub fn padded(text: &str) -> String {
    format!("{ROOM}{text}")
}

/// Pinta el icono al comienzo de un botón cuyo texto empieza con [`ROOM`].
pub fn decorate(ui: &egui::Ui, response: &egui::Response, icon: Glyph) {
    if !ui.is_rect_visible(response.rect) {
        return;
    }
    let color = ui.style().interact(response).text_color();
    let color = if ui.is_enabled() && response.enabled() { color } else { color.gamma_multiply(0.45) };
    paint_at(ui, response, icon, ui.spacing().button_padding.x, color);
}

/// Como [`decorate`], a `inset` puntos del borde y con el color que se indique.
pub fn paint_at(ui: &egui::Ui, response: &egui::Response, icon: Glyph, inset: f32, color: Color32) {
    let center = pos2(response.rect.left() + inset + 6.0, response.rect.center().y);
    glyph(ui.painter(), Rect::from_center_size(center, egui::Vec2::splat(13.0)), icon, color);
}

/// Lo que se ve donde todavía no hay nada: qué es y qué hacer.
pub fn empty_state(ui: &mut egui::Ui, icon: Glyph, title: &str, hint: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.18).min(90.0));
        let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(40.0), egui::Sense::hover());
        glyph(ui.painter(), rect, icon, ui.visuals().weak_text_color().gamma_multiply(0.7));
        ui.add_space(8.0);
        ui.label(egui::RichText::new(title).size(16.0).strong());
        ui.weak(hint);
        ui.add_space(8.0);
    });
}

pub fn button(ui: &mut egui::Ui, icon: Glyph, text: &str) -> egui::Response {
    enabled(ui, true, icon, text)
}

pub fn enabled(ui: &mut egui::Ui, enabled: bool, icon: Glyph, text: &str) -> egui::Response {
    let label = if text.is_empty() { ROOM.to_string() } else { padded(text) };
    let response = ui.add_enabled(enabled, egui::Button::new(label));
    decorate(ui, &response, icon);
    response
}

/// `at` es un cuadrado de unos 13 puntos.
pub fn glyph(painter: &Painter, at: Rect, icon: Glyph, color: Color32) {
    let line = Stroke::new(1.4, color);
    let p = |x: f32, y: f32| at.min + vec2(x, y) * (at.width() / 12.0);
    let path = |points: &[(f32, f32)]| {
        painter.add(Shape::line(points.iter().map(|&(x, y)| p(x, y)).collect(), line));
    };
    let filled = |points: &[(f32, f32)]| {
        painter.add(Shape::convex_polygon(points.iter().map(|&(x, y)| p(x, y)).collect(), color, Stroke::NONE));
    };
    let circle = |x: f32, y: f32, r: f32| {
        painter.circle_stroke(p(x, y), r * at.width() / 12.0, line);
    };
    let person = |x: f32| {
        circle(x, 3.5, 2.2);
        path(&[(x - 4.0, 11.0), (x - 3.2, 8.2), (x - 1.2, 7.2), (x + 1.2, 7.2), (x + 3.2, 8.2), (x + 4.0, 11.0)]);
    };
    match icon {
        Glyph::Plus => {
            path(&[(6.0, 1.5), (6.0, 10.5)]);
            path(&[(1.5, 6.0), (10.5, 6.0)]);
        }
        Glyph::Minus => path(&[(1.5, 6.0), (10.5, 6.0)]),
        Glyph::Pencil => {
            path(&[(1.0, 11.0), (2.0, 8.0), (8.5, 1.5), (10.5, 3.5), (4.0, 10.0), (1.0, 11.0)]);
            path(&[(7.0, 3.0), (9.0, 5.0)]);
        }
        Glyph::Refresh => {
            path(&[(10.0, 3.5), (7.5, 1.5), (4.0, 1.8), (1.7, 4.5), (1.7, 7.8), (4.0, 10.2), (7.5, 10.5), (10.3, 8.0)]);
            path(&[(10.5, 0.8), (10.0, 3.7), (7.2, 3.6)]);
        }
        Glyph::Check => path(&[(1.5, 6.5), (4.8, 9.8), (10.8, 2.5)]),
        Glyph::Cross => {
            path(&[(2.5, 2.5), (9.5, 9.5)]);
            path(&[(9.5, 2.5), (2.5, 9.5)]);
        }
        Glyph::Play => filled(&[(2.5, 1.0), (11.0, 6.0), (2.5, 11.0)]),
        Glyph::Stop => filled(&[(2.0, 2.0), (10.0, 2.0), (10.0, 10.0), (2.0, 10.0)]),
        Glyph::Undo => {
            path(&[(3.0, 1.5), (1.0, 4.0), (3.5, 6.0)]);
            path(&[(1.0, 4.0), (7.5, 4.0), (10.5, 6.0), (10.5, 8.5), (7.5, 10.5), (4.0, 10.5)]);
        }
        Glyph::Bolt => {
            filled(&[(7.0, 0.0), (2.0, 7.0), (6.5, 6.5)]);
            filled(&[(5.5, 5.5), (10.0, 5.0), (4.5, 12.0)]);
        }
        Glyph::Gear => {
            circle(6.0, 6.0, 3.0);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let (x, y) = (a.cos(), a.sin());
                path(&[(6.0 + 3.6 * x, 6.0 + 3.6 * y), (6.0 + 5.8 * x, 6.0 + 5.8 * y)]);
            }
        }
        Glyph::Chart => {
            path(&[(1.0, 1.0), (1.0, 11.0), (11.5, 11.0)]);
            for (x, top) in [(3.5, 6.5), (6.5, 3.0), (9.5, 5.0)] {
                path(&[(x, 10.0), (x, top)]);
            }
        }
        Glyph::Disk => {
            path(&[(1.0, 1.0), (9.0, 1.0), (11.0, 3.0), (11.0, 11.0), (1.0, 11.0), (1.0, 1.0)]);
            path(&[(3.5, 1.0), (3.5, 4.0), (8.0, 4.0), (8.0, 1.0)]);
            path(&[(3.0, 11.0), (3.0, 7.0), (9.0, 7.0), (9.0, 11.0)]);
        }
        Glyph::User => person(6.0),
        Glyph::Users => {
            person(4.5);
            circle(9.0, 3.5, 1.8);
            path(&[(9.0, 7.0), (11.0, 8.0), (12.0, 10.5)]);
        }
        Glyph::Clock => {
            circle(6.0, 6.0, 5.3);
            path(&[(6.0, 3.0), (6.0, 6.0), (8.5, 7.5)]);
        }
        Glyph::Download => {
            path(&[(6.0, 1.0), (6.0, 8.0)]);
            path(&[(3.0, 5.0), (6.0, 8.0), (9.0, 5.0)]);
            path(&[(1.0, 9.0), (1.0, 11.0), (11.0, 11.0), (11.0, 9.0)]);
        }
        Glyph::Server => {
            for top in [1.0, 6.8] {
                path(&[(1.0, top), (11.0, top), (11.0, top + 4.2), (1.0, top + 4.2), (1.0, top)]);
                path(&[(3.0, top + 2.1), (4.5, top + 2.1)]);
            }
        }
        Glyph::Database => {
            path(&[(1.5, 2.5), (3.5, 1.0), (8.5, 1.0), (10.5, 2.5), (8.5, 4.0), (3.5, 4.0), (1.5, 2.5)]);
            path(&[(1.5, 2.5), (1.5, 9.5), (3.5, 11.0), (8.5, 11.0), (10.5, 9.5), (10.5, 2.5)]);
            path(&[(1.5, 6.0), (3.5, 7.5), (8.5, 7.5), (10.5, 6.0)]);
        }
        Glyph::Query => {
            path(&[(1.0, 2.5), (5.0, 6.0), (1.0, 9.5)]);
            path(&[(6.0, 10.0), (11.0, 10.0)]);
        }
        Glyph::Object => {
            path(&[(2.0, 0.5), (8.0, 0.5), (10.5, 3.0), (10.5, 11.5), (2.0, 11.5), (2.0, 0.5)]);
            for y in [4.0, 6.5, 9.0] {
                path(&[(4.0, y), (8.5, y)]);
            }
        }
        Glyph::Search => {
            circle(5.0, 5.0, 3.8);
            path(&[(7.8, 7.8), (11.2, 11.2)]);
        }
        Glyph::Wrench => {
            path(&[(1.5, 10.5), (6.0, 6.0)]);
            path(&[(10.8, 2.8), (9.0, 4.6), (7.4, 3.0), (9.2, 1.2), (6.8, 1.4), (5.5, 3.2), (6.0, 6.0), (8.8, 6.5), (10.6, 5.2), (10.8, 2.8)]);
        }
    }
}
