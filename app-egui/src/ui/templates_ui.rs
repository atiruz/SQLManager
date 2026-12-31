//! Ventana para configurar las plantillas de teclado.
use crate::core::i18n::{tr};
use super::icons::{self, Glyph};
use super::App;
use crate::core::templates::{Case, Template, Templates, CURSOR, DATE, TIME};
use eframe::egui;

/// Copia en edición: nada cambia hasta guardar.
pub struct TemplateEditor {
    draft: Templates,
    chosen: usize,
}

impl App {
    pub(super) fn open_templates(&mut self) {
        self.template_editor = Some(TemplateEditor { draft: self.templates.clone(), chosen: 0 });
    }

    pub(super) fn templates_ui(&mut self, ctx: &egui::Context) {
        let Some(editor) = &mut self.template_editor else { return };
        let (mut open, mut save, mut close) = (true, false, false);
        egui::Window::new(tr("Plantillas de autocompletado")).open(&mut open).default_width(640.0).resizable(false).show(ctx, |ui| {
            ui.label(tr("Escriba la combinación y un espacio en el editor para insertar su texto."));
            ui.horizontal_top(|ui| {
                // Sin tope, el separador estira la ventana hasta salirse de la pantalla.
                ui.set_max_height(340.0);
                ui.vertical(|ui| {
                    ui.set_width(150.0);
                    egui::ScrollArea::vertical().id_salt("templates").max_height(260.0).show(ui, |ui| {
                        for (i, t) in editor.draft.list.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut t.active, "").on_hover_text(tr("Activa"));
                                let name = if t.abbreviation.is_empty() { tr("(sin nombre)") } else { &t.abbreviation };
                                ui.selectable_value(&mut editor.chosen, i, name);
                            });
                        }
                    });
                    if icons::button(ui, Glyph::Plus, tr("Nueva")).clicked() {
                        let empty =
                            Template { abbreviation: String::new(), expansion: CURSOR.into(), active: true };
                        editor.draft.list.push(empty);
                        editor.chosen = editor.draft.list.len() - 1;
                    }
                    if ui.add_enabled(editor.chosen < editor.draft.list.len(), egui::Button::new(tr("Eliminar"))).clicked() {
                        editor.draft.list.remove(editor.chosen);
                        editor.chosen = editor.chosen.saturating_sub(1);
                    }
                });
                ui.separator();
                ui.vertical(|ui| {
                    let Some(t) = editor.draft.list.get_mut(editor.chosen) else { return };
                    ui.horizontal(|ui| {
                        ui.label(tr("Combinación"));
                        ui.add(egui::TextEdit::singleline(&mut t.abbreviation).desired_width(120.0));
                        t.abbreviation.retain(|c| !c.is_whitespace() && !"(),;".contains(c));
                    });
                    ui.horizontal(|ui| {
                        ui.label(tr("Insertar"));
                        for (label, mark) in [("Cursor", CURSOR), (tr("Fecha"), DATE), (tr("Hora"), TIME)] {
                            if ui.button(label).clicked() {
                                t.expansion.push_str(mark);
                            }
                        }
                    });
                    ui.add(
                        egui::TextEdit::multiline(&mut t.expansion)
                            .code_editor()
                            .desired_rows(10)
                            .desired_width(f32::INFINITY),
                    );
                });
            });
            ui.horizontal(|ui| {
                ui.label(tr("El texto se inserta"));
                ui.radio_value(&mut editor.draft.case, Case::AsIs, tr("tal cual"));
                ui.radio_value(&mut editor.draft.case, Case::Upper, tr("en MAYÚSCULAS"));
                ui.radio_value(&mut editor.draft.case, Case::Lower, tr("en minúsculas"));
            });
            ui.separator();
            ui.horizontal(|ui| {
                save = ui.button(tr("Guardar")).clicked();
                close = ui.button(tr("Cancelar")).clicked();
                if ui.button(tr("Restaurar las iniciales")).on_hover_text(tr("Se aplica al guardar")).clicked() {
                    editor.draft = Templates::default();
                    editor.chosen = 0;
                }
            });
        });
        if save {
            self.templates = editor.draft.clone();
            let saved = self.store.set_setting("templates", &self.templates.to_json());
            self.report(saved);
        }
        if save || close || !open {
            self.template_editor = None;
        }
    }
}
