//! Sección «Secuencia»: sus propiedades en un formulario que se compila.
use crate::core::i18n::{tr};
use super::icons::{self, Glyph};
use super::{
    script::{After, Script},
    App,
};
use crate::core::{catalog::Details, sequence::SequenceProps};
use eframe::egui::{self, Key, Modifiers};

#[derive(Default)]
pub struct SequenceForm {
    edited: SequenceProps,
    /// Lo que hay en el servidor, sobre lo que se está editando.
    original: SequenceProps,
    error: String,
}

impl SequenceForm {
    fn dirty(&self) -> bool {
        self.edited != self.original
    }

    /// Toma los datos del servidor si no hay cambios que perder o ya se aplicaron.
    fn follow(&mut self, server: &SequenceProps) {
        if !self.dirty() || self.edited == *server {
            self.original = server.clone();
            self.edited = server.clone();
        }
    }
}

impl App {
    pub(super) fn sequence_ui(&mut self, ui: &mut egui::Ui, tab: u64, conn: i64, d: &Details) {
        let ready = self.session(conn).is_some();
        let shortcut = ui.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND, Key::F9) || i.consume_key(Modifiers::NONE, Key::F9)
        });
        let Some(server) = &d.sequence else { return };
        let Some((_, view)) = self.editor.view_mut(tab) else { return };
        let form = &mut *view.sequence;
        form.follow(server);
        let mut compile = shortcut;
        ui.horizontal(|ui| {
            compile |= icons::enabled(ui, ready && form.dirty(), Glyph::Bolt, tr("Compilar"))
                .on_hover_text(tr("Muestra el SQL y lo ejecuta al confirmar (F9 o ⌘/Ctrl+F9)"))
                .clicked();
            if ui.add_enabled(form.dirty(), egui::Button::new(tr("Descartar cambios"))).clicked() {
                form.edited = form.original.clone();
                form.follow(server);
                form.error.clear();
            }
            if form.dirty() {
                ui.colored_label(ui.visuals().warn_fg_color, tr("Cambios sin compilar"));
            }
        });
        if !form.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &form.error);
        }
        ui.add_space(6.0);
        let before = form.original.clone();
        let s = &mut form.edited;
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            egui::Grid::new(("sequence", tab)).num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                // Las casillas cambiadas van en otro color.
                let field = |ui: &mut egui::Ui, label: &str, value: &mut String, old: &str, number: bool, enabled: bool| {
                    ui.label(label);
                    let changed = *value != old;
                    let mut edit = egui::TextEdit::singleline(value).desired_width(260.0);
                    if number {
                        edit = edit.horizontal_align(egui::Align::RIGHT);
                    }
                    if changed {
                        edit = edit.text_color(ui.visuals().warn_fg_color);
                    }
                    ui.add_enabled(enabled, edit);
                    ui.end_row();
                };
                field(ui, tr("Esquema"), &mut s.schema, &before.schema, false, true);
                field(ui, tr("Nombre"), &mut s.name, &before.name, false, true);
                ui.label(tr("Tipo"));
                ui.label(crate::core::format::type_name(&s.data_type));
                ui.end_row();
                field(ui, tr("Siguiente valor"), &mut s.next, &before.next, true, !before.next.is_empty());
                field(ui, tr("Valor inicial"), &mut s.start, &before.start, true, true);
                field(ui, tr("Incremento"), &mut s.increment, &before.increment, true, true);
                field(ui, tr("Valor mínimo"), &mut s.min, &before.min, true, true);
                field(ui, tr("Valor máximo"), &mut s.max, &before.max, true, true);
                field(ui, tr("Caché"), &mut s.cache, &before.cache, true, true);
                ui.label(tr("Ciclo"));
                ui.checkbox(&mut s.cycle, tr("Vuelve a empezar al llegar al límite"));
                ui.end_row();
                field(ui, tr("Propiedad de"), &mut s.owner, &before.owner, false, !before.identity);
                field(ui, tr("Descripción"), &mut s.comment, &before.comment, false, true);
                if before.temporary {
                    ui.label("");
                    ui.weak(tr("Secuencia temporal"));
                    ui.end_row();
                }
            });
            if before.identity {
                ui.weak(tr("La creó una columna de identidad: su dueño no se puede cambiar."));
            }
        });
        if compile && form.dirty() {
            match form.edited.changes(&form.original) {
                Ok(statements) => {
                    form.error.clear();
                    let restart = form.edited.next != form.original.next;
                    let mut script = Script::new(conn, tr("Compilar secuencia"), statements, After::Schema);
                    script.warning = restart.then(|| {
                        tr("Cambiar el siguiente valor puede repetir números ya usados y provocar claves duplicadas.").into()
                    });
                    self.review(script);
                }
                Err(e) => form.error = format!("{e:#}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_edits_until_the_server_has_them() {
        let server = |next: &str| SequenceProps { next: next.into(), ..Default::default() };
        let mut form = SequenceForm::default();
        form.follow(&server("3"));
        form.follow(&server("4"));
        assert_eq!(form.edited.next, "4");
        form.edited.next = "9".into();
        form.follow(&server("5"));
        assert!(form.dirty() && form.edited.next == "9");
        form.follow(&server("9"));
        assert!(!form.dirty());
    }
}
