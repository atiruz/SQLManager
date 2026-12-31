//! Cuadro de SQL: números de línea, objetos subrayados y autocompletado.
use crate::core::highlight::{paint, Paint};
use crate::core::i18n::{fill, tr};
use crate::core::{
    templates::Templates,
    catalog::Object,
    complete::{self, Completion},
    symbols::Index,
};
use eframe::egui::{
    self,
    text::{CCursor, CCursorRange, LayoutJob},
    Color32, FontId, Key, Modifiers,
};

const VISIBLE: usize = 14;
const ALL: &str = "<TODAS>";

/// Lista de columnas abierta junto al cursor.
#[derive(Default)]
pub struct Popup {
    completion: Option<Completion>,
    chosen: usize,
    /// Byte del cursor al que corresponde la lista.
    cursor: usize,
    /// La lista se pidió con Ctrl+Espacio y se filtra al escribir.
    listing: bool,
    rect: Option<egui::Rect>,
    /// Selección pedida desde fuera (buscar, formatear).
    show: Option<(usize, usize)>,
}

impl Popup {
    pub fn show_selection(&mut self, from: usize, to: usize) {
        self.show = Some((from, to));
        self.completion = None;
    }
}

/// Cómo se colorea cada trozo de SQL o de XML.
pub(super) fn paint_color(paint: Paint, dark: bool) -> Color32 {
    match (paint, dark) {
        (Paint::Keyword, true) => Color32::from_rgb(110, 170, 255),
        (Paint::Keyword, false) => Color32::from_rgb(0, 70, 190),
        (Paint::Type, true) => Color32::from_rgb(120, 200, 235),
        (Paint::Type, false) => Color32::from_rgb(0, 105, 150),
        (Paint::Function, true) => Color32::from_rgb(230, 215, 120),
        (Paint::Function, false) => Color32::from_rgb(130, 95, 0),
        (Paint::Operator, true) => Color32::from_rgb(240, 130, 170),
        (Paint::Operator, false) => Color32::from_rgb(175, 0, 85),
        (Paint::Str, true) => Color32::from_rgb(230, 170, 100),
        (Paint::Str, false) => Color32::from_rgb(160, 70, 0),
        (Paint::Comment, _) => Color32::GRAY,
        (Paint::Number, true) => Color32::from_rgb(140, 210, 140),
        (Paint::Number, false) => Color32::from_rgb(0, 110, 50),
        (Paint::Plain, true) => Color32::from_gray(220),
        (Paint::Plain, false) => Color32::from_gray(20),
    }
}

/// SQL coloreado. Con `underline` los objetos de la base van subrayados, como
/// enlaces que se pueden abrir.
pub(super) fn highlight(text: &str, symbols: &Index, dark: bool, wrap: f32, underline: bool) -> LayoutJob {
    let color = |paint| paint_color(paint, dark);
    // Los objetos de la base van en otro color.
    let link = if dark { Color32::from_rgb(90, 210, 200) } else { Color32::from_rgb(0, 115, 110) };
    let references = symbols.references(text);
    let mut next = references.iter().map(|r| &r.range).peekable();
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap;
    let mut start = 0;
    for (kind, part) in paint(text) {
        let end = start + part.len();
        while next.peek().is_some_and(|r| r.end <= start) {
            next.next();
        }
        let mut format = egui::TextFormat::simple(FontId::monospace(14.0), color(kind));
        if next.peek().is_some_and(|r| r.start <= start) {
            format.color = link;
            if underline {
                format.underline = egui::Stroke::new(1.0, link);
            }
        }
        job.append(part, 0.0, format);
        start = end;
    }
    job
}

#[cfg(test)]
mod paint_tests {
    use super::*;

    #[test]
    fn colors_every_part_including_function_bodies() {
        let text = "CREATE FUNCTION f(a integer) RETURNS text AS $x$ BEGIN RETURN upper('z') || a; END $x$";
        let found = paint(text);
        assert_eq!(found.iter().map(|p| p.1).collect::<String>(), text);
        let of = |word: &str| found.iter().find(|p| p.1 == word).map(|p| p.0);
        assert_eq!(of("integer"), Some(Paint::Type));
        assert_eq!(of("RETURNS"), Some(Paint::Keyword));
        assert_eq!(of("upper"), Some(Paint::Function));
        assert_eq!(of("RETURN"), Some(Paint::Keyword));
        assert_eq!(of("|"), Some(Paint::Operator));
        assert_eq!(of("'z'"), Some(Paint::Str));
    }
}

fn byte_of(text: &str, chars: usize) -> usize {
    text.char_indices().nth(chars).map_or(text.len(), |c| c.0)
}

/// Sustituye lo ya escrito por la columna elegida y deja el cursor detrás.
fn accept(ctx: &egui::Context, id: egui::Id, text: &mut String, popup: &mut Popup) {
    let Some(completion) = popup.completion.take() else { return };
    // En las funciones con argumentos el cursor queda entre los paréntesis.
    let mut back = 0;
    let column = if completion.all && popup.chosen == 0 {
        "*".to_string()
    } else {
        let Some(c) = completion.columns.get(popup.chosen - usize::from(completion.all)) else { return };
        if completion.objects {
            back = usize::from(c.name.ends_with("()") && !c.data_type.ends_with("()"));
            c.name.clone()
        } else if completion.ready {
            c.name.clone()
        } else {
            complete::written(&c.name)
        }
    };
    if completion.start > popup.cursor || popup.cursor > text.len() {
        return;
    }
    text.replace_range(completion.start..popup.cursor, &column);
    let position = text[..completion.start + column.len() - back].chars().count();
    let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(position))));
    state.store(ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
}

/// Devuelve el objeto sobre el que se hizo ⌘+clic o Ctrl+clic.
// Cada argumento es una pieza distinta del editor.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut egui::Ui,
    tab: u64,
    text: &mut String,
    selection: &mut (usize, usize),
    popup: &mut Popup,
    symbols: &Index,
    templates: &Templates,
    now: &dyn Fn() -> (String, String),
) -> Option<Object> {
    let id = egui::Id::new(("sql", tab));
    let mut open = None;
    let dark = ui.visuals().dark_mode;
    // Ctrl+Espacio pide la lista de objetos.
    let asked = ui.memory(|m| m.has_focus(id)) && ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Space));
    // Las teclas de la lista se toman antes de que las reciba el cuadro de texto.
    if let Some(completion) = popup.completion.as_ref().filter(|_| ui.memory(|m| m.has_focus(id))) {
        let count = completion.columns.len() + usize::from(completion.all);
        let (up, down, take, dismiss) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::Tab) || i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        let (page_up, page_down) = ui.input_mut(|i| {
            (i.consume_key(Modifiers::NONE, Key::PageUp), i.consume_key(Modifiers::NONE, Key::PageDown))
        });
        if page_down {
            popup.chosen = (popup.chosen + VISIBLE).min(count - 1);
        }
        if page_up {
            popup.chosen = popup.chosen.saturating_sub(VISIBLE);
        }
        if down {
            popup.chosen = (popup.chosen + 1) % count;
        }
        if up {
            popup.chosen = (popup.chosen + count - 1) % count;
        }
        if take {
            accept(ui.ctx(), id, text, popup);
        }
        if dismiss {
            popup.completion = None;
        }
    }

    let wanted = popup.show.take();
    if let Some((from, to)) = wanted {
        let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(from), CCursor::new(to))));
        state.store(ui.ctx(), id);
        ui.memory_mut(|m| m.request_focus(id));
    }
    let lines = text.matches('\n').count() + 1;
    let digits = lines.to_string().len().max(2) as f32;
    let number_font = FontId::monospace(12.0);
    // El cuadro llena todo el alto disponible.
    let row_height = ui.fonts(|f| f.row_height(&FontId::monospace(12.0)));
    let rows = ((ui.available_height() - 8.0) / row_height).floor().max(3.0) as usize;
    let out = ui
        .horizontal_top(|ui| {
            let (gutter, _) = ui.allocate_exact_size(egui::vec2(digits * 8.0 + 6.0, 0.0), egui::Sense::hover());
            let out = egui::TextEdit::multiline(text)
                .id(id)
                .code_editor()
                .desired_width(f32::INFINITY)
                .desired_rows(rows)
                .hint_text(tr("Escriba SQL aquí · Ctrl+Espacio lista columnas u objetos"))
                .layouter(&mut |ui, t: &str, wrap| {
                    let job = highlight(t, symbols, dark, wrap, true);
                    ui.fonts(|f| f.layout_job(job))
                })
                .show(ui);
            // Una línea partida por el ancho lleva número solo en su comienzo.
            let (mut number, mut starts) = (1, true);
            for row in &out.galley.rows {
                if starts {
                    let position = egui::pos2(gutter.right() - 4.0, out.galley_pos.y + row.rect.center().y);
                    let color = ui.visuals().weak_text_color();
                    ui.painter().text(position, egui::Align2::RIGHT_CENTER, number, number_font.clone(), color);
                }
                starts = row.ends_with_newline;
                number += usize::from(starts);
            }
            out
        })
        .inner;

    if let Some((from, _)) = wanted {
        let place = out.galley.pos_from_ccursor(CCursor::new(from));
        ui.scroll_to_rect(place.translate(out.galley_pos.to_vec2()), Some(egui::Align::Center));
    }

    // Combinación seguida de un espacio recién escrito: se cambia por su plantilla.
    let spaced = out.response.has_focus()
        && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(t) if t == " ")));
    if let Some(range) = out.cursor_range.filter(|r| spaced && r.primary.ccursor == r.secondary.ccursor) {
        let at = text.char_indices().nth(range.primary.ccursor.index).map_or(text.len(), |(i, _)| i);
        if let Some((new, position)) = templates.expand(text, at, now) {
            *text = new;
            let position = text[..position].chars().count();
            let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
            state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(position))));
            state.store(ui.ctx(), id);
            *selection = (position, position);
            popup.completion = None;
            ui.ctx().request_repaint();
            return None;
        }
    }

    let mut cursor = None;
    if let Some(range) = out.cursor_range {
        let (a, b) = (range.primary.ccursor.index, range.secondary.ccursor.index);
        *selection = (a.min(b), a.max(b));
        cursor = (a == b).then_some(a);
    }

    // ⌘+clic o Ctrl+clic abre el objeto señalado.
    let modifiers = ui.input(|i| i.modifiers);
    let pointer = out.response.hover_pos().or_else(|| out.response.interact_pointer_pos());
    if let Some(position) = pointer.filter(|_| modifiers.command || modifiers.ctrl) {
        let at = out.galley.cursor_from_pos(position - out.galley_pos).ccursor.index;
        let byte = byte_of(text, at);
        if let Some(found) = symbols.references(text).into_iter().find(|r| r.range.contains(&byte)) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            // En macOS, Ctrl+clic llega como clic secundario.
            if out.response.clicked() || (modifiers.ctrl && out.response.secondary_clicked()) {
                open = Some(found.object.clone());
            }
        }
    }

    // La lista se abre o se actualiza al escribir, y se cierra al mover el cursor.
    let over_popup = popup.rect.is_some_and(|r| ui.input(|i| i.pointer.interact_pos().is_some_and(|p| r.contains(p))));
    // La lista pedida sigue abierta y se filtra mientras se escribe.
    let listing = popup.listing && popup.completion.is_some();
    if out.response.changed() || asked {
        let found = cursor.and_then(|c| {
            let byte = byte_of(text, c);
            // Tras `alias.` van sus columnas.
            complete::suggest(text, byte, symbols, asked || listing).map(|list| (byte, list))
        });
        popup.chosen = 0;
        popup.cursor = found.as_ref().map_or(0, |f| f.0);
        popup.completion = found.map(|f| f.1);
        popup.listing = asked || listing;
    } else if !over_popup {
        let moved = cursor.is_some_and(|c| byte_of(text, c) != popup.cursor);
        if moved || !out.response.has_focus() {
            popup.completion = None;
        }
    }

    popup.rect = None;
    let (Some(completion), Some(c)) = (&popup.completion, cursor.or(Some(selection.0))) else { return open };
    let below = out.galley.pos_from_ccursor(CCursor::new(c)).left_bottom();
    let mut clicked = None;
    let area = egui::Area::new(id.with("columns"))
        .order(egui::Order::Foreground)
        .fixed_pos(out.galley_pos + below.to_vec2())
        .constrain(true)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                // Se desplaza para que la elegida quede siempre a la vista.
                let first = popup.chosen.saturating_sub(VISIBLE - 1);
                let labels: Vec<String> = completion
                    .all
                    .then(|| ALL.to_string())
                    .into_iter()
                    .chain(completion.columns.iter().map(|c| {
                        let width = if completion.objects { 11 } else { 4 };
                        format!("{:<width$}{}  {}", c.mark, c.name, c.data_type)
                    }))
                    .collect();
                for (i, label) in labels.iter().enumerate().skip(first).take(VISIBLE) {
                    let text = egui::RichText::new(label).monospace();
                    if ui.selectable_label(i == popup.chosen, text).clicked() {
                        clicked = Some(i);
                    }
                }
                if labels.len() > VISIBLE {
                    let what = if completion.objects { tr("objetos") } else { tr("columnas") };
                    ui.weak(fill(tr("{} {} · siga escribiendo o use las flechas"), &[&completion.columns.len(), &what]));
                }
            });
        });
    popup.rect = Some(area.response.rect);
    if let Some(i) = clicked {
        popup.chosen = i;
        accept(ui.ctx(), id, text, popup);
        ui.ctx().request_repaint();
    }
    open
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{catalog::ObjectKind, symbols::ColumnInfo};
    use std::collections::HashMap;

    fn frame(ctx: &egui::Context, events: Vec<egui::Event>, text: &mut String, popup: &mut Popup, index: &Index) {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 600.0));
        let input = egui::RawInput { events, screen_rect: Some(screen), ..Default::default() };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                show(ui, 1, text, &mut (0, 0), popup, index, &Templates::default(), &|| Default::default());
            });
        });
    }

    fn key(key: Key) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
    }

    #[test]
    fn control_space_lists_objects_and_inserts_the_chosen_one() {
        let object = |name: &str, kind| Object { schema: "public".into(), name: name.into(), kind, oid: 1, flavor: Default::default() };
        let index = Index::new(vec![
            (object("usuario", ObjectKind::Table), true),
            (object("fn_usuario(_id integer)", ObjectKind::Function), true),
        ]);
        let ctx = egui::Context::default();
        let id = egui::Id::new(("sql", 1u64));
        let (mut text, mut popup) = (String::from("select "), Popup::default());
        ctx.memory_mut(|m| m.request_focus(id));
        let mut state = egui::text_edit::TextEditState::default();
        state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(7))));
        state.store(&ctx, id);
        frame(&ctx, Vec::new(), &mut text, &mut popup, &index);
        let space = egui::Event::Key { key: Key::Space, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::CTRL };
        frame(&ctx, vec![space], &mut text, &mut popup, &index);
        assert_eq!(popup.completion.as_ref().map(|c| c.columns.len()), Some(2), "{text}");
        frame(&ctx, vec![egui::Event::Text("fn".into())], &mut text, &mut popup, &index);
        assert_eq!(popup.completion.as_ref().map(|c| c.columns.len()), Some(1), "{text}");
        frame(&ctx, vec![key(Key::Enter)], &mut text, &mut popup, &index);
        assert_eq!(text, "select fn_usuario()");
        assert!(popup.completion.is_none());
    }

    #[test]
    fn typing_a_dot_offers_columns_and_keys_choose_one() {
        let object = Object { schema: "public".into(), name: "usuario".into(), kind: ObjectKind::Table, oid: 1, flavor: Default::default() };
        let column = |n: &str, mark| ColumnInfo { name: n.into(), data_type: "text".into(), mark };
        let index = Index::new(vec![(object, true)])
            .with_columns(HashMap::from([(1, vec![column("id", "[P]"), column("email", "[U]")])]));
        let ctx = egui::Context::default();
        let id = egui::Id::new(("sql", 1u64));
        let (mut text, mut popup) = (String::from("select * from usuario u where u"), Popup::default());
        let start = |ctx: &egui::Context, text: &mut String, popup: &mut Popup| {
            ctx.memory_mut(|m| m.request_focus(id));
            let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
            state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(text.chars().count()))));
            state.store(ctx, id);
            frame(ctx, Vec::new(), text, popup, &index);
        };
        start(&ctx, &mut text, &mut popup);
        frame(&ctx, vec![egui::Event::Text(".".into())], &mut text, &mut popup, &index);
        assert_eq!(popup.completion.as_ref().map(|c| c.columns.len()), Some(2), "{text}");
        // Primera opción "todas", luego en orden alfabético: email, id.
        frame(&ctx, vec![key(Key::ArrowDown)], &mut text, &mut popup, &index);
        frame(&ctx, vec![key(Key::ArrowDown)], &mut text, &mut popup, &index);
        frame(&ctx, vec![key(Key::Tab)], &mut text, &mut popup, &index);
        assert_eq!(text, "select * from usuario u where u.id");
        assert!(popup.completion.is_none());

        // Intro sobre "todas" deja el asterisco, sin salto de línea.
        text = "select u".into();
        text.push_str(" from usuario u where u");
        start(&ctx, &mut text, &mut popup);
        frame(&ctx, vec![egui::Event::Text(".".into())], &mut text, &mut popup, &index);
        frame(&ctx, vec![key(Key::Enter)], &mut text, &mut popup, &index);
        assert_eq!(text, "select u from usuario u where u.*");
    }

    #[test]
    fn a_template_expands_when_space_is_typed() {
        let ctx = egui::Context::default();
        let id = egui::Id::new(("sql", 1u64));
        let (mut text, mut popup, index) = (String::from("s*"), Popup::default(), Index::new(Vec::new()));
        ctx.memory_mut(|m| m.request_focus(id));
        let mut state = egui::text_edit::TextEditState::load(&ctx, id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(2))));
        state.store(&ctx, id);
        frame(&ctx, Vec::new(), &mut text, &mut popup, &index);
        frame(&ctx, vec![egui::Event::Text(" ".into())], &mut text, &mut popup, &index);
        assert_eq!(text, "SELECT * FROM ");
        // El cursor queda donde indica la plantilla: se sigue escribiendo ahí.
        frame(&ctx, vec![egui::Event::Text("t".into())], &mut text, &mut popup, &index);
        assert_eq!(text, "SELECT * FROM t");
    }
}
