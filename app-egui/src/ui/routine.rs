//! Sección «Código» de una función: se edita, se compila para comprobarla y se
//! guarda al confirmar.
use crate::core::i18n::{fill, tr};
use super::icons::{self, Glyph};
use super::{code, App};
use crate::core::{
    catalog::Details,
    routine::{self, Compiled, Loaded},
    store::HistoryEntry,
};
use eframe::egui::{self, Key, Modifiers};

#[derive(Default)]
pub struct CodeEdit {
    pub text: String,
    /// Definición del servidor sobre la que se trabaja.
    pub original: String,
    selection: (usize, usize),
    popup: code::Popup,
    busy: bool,
    error: String,
    notice: String,
    /// Comprobada y pendiente de confirmar: el texto probado y lo que pasó.
    checked: Option<(String, Compiled)>,
}

impl CodeEdit {
    pub fn dirty(&self) -> bool {
        !self.original.is_empty() && self.text != self.original
    }

    /// Toma la definición del servidor si no hay cambios que perder.
    fn follow(&mut self, definition: &str) {
        if !self.dirty() && self.original != definition {
            self.original = definition.to_string();
            self.text = definition.to_string();
        }
    }
}

/// Caracteres que ocupa la línea (empezando en 1).
fn line_range(text: &str, line: usize) -> (usize, usize) {
    let start: usize = text.split_inclusive('\n').take(line - 1).map(|l| l.chars().count()).sum();
    let length = text.split('\n').nth(line - 1).map_or(0, |l| l.chars().count());
    (start, start + length)
}

impl App {
    fn code_edit(&mut self, tab: u64) -> Option<&mut CodeEdit> {
        self.editor.view_mut(tab).map(|v| &mut *v.1.code)
    }

    fn compile(&mut self, tab: u64, conn: i64, oid: u32, commit: bool) {
        let Some(session) = self.session(conn) else { return };
        let Some(edit) = self.code_edit(tab).filter(|e| !e.busy) else { return };
        let text = match (commit, &edit.checked) {
            // Se guarda exactamente lo que se comprobó.
            (true, Some((text, _))) => text.clone(),
            (true, None) => return,
            (false, _) => edit.text.clone(),
        };
        edit.busy = true;
        edit.checked = None;
        edit.error.clear();
        edit.notice.clear();
        let loaded = Loaded { oid, definition: edit.original.clone() };
        let entry = HistoryEntry {
            at: String::new(),
            connection: session.profile.name.clone(),
            database: session.profile.database.clone(),
            sql: text.clone(),
            millis: 0,
            rows: 0,
            error: None,
        };
        let sent = text.clone();
        let task = async move { routine::compile(session, &sent, &loaded, commit).await };
        self.spawn(task, move |app, result| {
            if commit {
                let error = result.as_ref().err().map(|e| e.message.clone());
                let saved = app.store.add_history(&HistoryEntry { error, ..entry });
                app.report(saved);
            }
            let Some(edit) = app.code_edit(tab) else { return };
            edit.busy = false;
            match result {
                Err(failure) => {
                    edit.error = match failure.line {
                        Some(line) => fill(tr("Línea {}: {}"), &[&line, &failure.message]),
                        None => failure.message,
                    };
                    if let Some(line) = failure.line.filter(|_| edit.text == text) {
                        let (from, to) = line_range(&edit.text, line);
                        edit.popup.show_selection(from, to);
                        edit.selection = (from, to);
                    }
                    app.status = tr("No compiló").into();
                }
                Ok(done) if !commit => edit.checked = Some((text, done)),
                Ok(done) => {
                    edit.notice = if done.another {
                        tr("Compilada. Como cambió el nombre o los argumentos, se creó otra función; esta sigue igual.").into()
                    } else {
                        tr("Compilada y guardada.").into()
                    };
                    // Se vuelve a leer como la dejó el servidor.
                    edit.original = edit.text.clone();
                    app.status = tr("Función compilada").into();
                    app.load_object(tab);
                    if done.another {
                        app.load_schemas(conn);
                    } else {
                        app.load_symbols(conn);
                    }
                }
            }
        });
    }

    pub(super) fn code_ui(&mut self, ui: &mut egui::Ui, tab: u64, conn: i64, d: &Details) {
        let ready = self.session(conn).is_some();
        let symbols = self.links.get(&conn).map(|l| l.symbols.clone()).unwrap_or_default();
        let shortcut = ui.input_mut(|i| {
            i.consume_key(Modifiers::COMMAND, Key::F9) || i.consume_key(Modifiers::NONE, Key::F9)
        });
        // Se busca en `self.editor` directamente para poder usar a la vez las plantillas.
        let (templates, store) = (&self.templates, &self.store);
        let Some((_, view)) = self.editor.view_mut(tab) else { return };
        let edit = &mut *view.code;
        edit.follow(&d.ddl);
        let (mut compile, mut confirm, mut open) = (shortcut, false, None);
        ui.horizontal_wrapped(|ui| {
            compile |= icons::enabled(ui, ready && !edit.busy, Glyph::Bolt, tr("Compilar"))
                .on_hover_text(tr("Comprueba la sintaxis sin guardar (F9 o ⌘/Ctrl+F9)"))
                .clicked();
            if ui.add_enabled(edit.dirty() && !edit.busy, egui::Button::new(tr("Descartar cambios"))).clicked() {
                edit.original.clear();
                edit.follow(&d.ddl);
                edit.error.clear();
            }
            if ui.button(tr("Copiar")).clicked() {
                ui.ctx().copy_text(edit.text.clone());
            }
            if edit.busy {
                ui.spinner();
            }
            if edit.dirty() {
                ui.colored_label(ui.visuals().warn_fg_color, tr("Cambios sin compilar"));
            }
        });
        if edit.dirty() && edit.original != d.ddl {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                tr("La función cambió en el servidor. Copie sus cambios, descártelos y vuelva a aplicarlos."),
            );
        }
        if !edit.notice.is_empty() {
            ui.label(&edit.notice);
        }
        if !edit.error.is_empty() {
            egui::ScrollArea::vertical().id_salt("compile-error").max_height(110.0).show(ui, |ui| {
                ui.colored_label(ui.visuals().error_fg_color, &edit.error);
            });
        }
        egui::ScrollArea::vertical().id_salt("code").auto_shrink(false).show(ui, |ui| {
            open = code::show(ui, tab, &mut edit.text, &mut edit.selection, &mut edit.popup, &symbols, templates, &|| store.now());
        });

        let mut close = false;
        if let Some((text, done)) = &edit.checked {
            egui::Window::new(tr("Compilar función"))
                .id(egui::Id::new("compile-review"))
                .collapsible(false)
                .default_size([640.0, 420.0])
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ui.ctx(), |ui| {
                    ui.strong(tr("✔ La sintaxis es correcta. Todavía no se ha guardado nada."));
                    if done.another {
                        ui.colored_label(
                            ui.visuals().warn_fg_color,
                            tr("Cambió el nombre o los argumentos: se creará otra función y la original se conserva."),
                        );
                    }
                    for notice in &done.notices {
                        ui.label(notice);
                    }
                    egui::ScrollArea::both().max_height(320.0).show(ui, |ui| {
                        let dark = ui.visuals().dark_mode;
                        ui.add(egui::Label::new(code::highlight(text, &symbols, dark, f32::INFINITY, false)));
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        confirm = ui.button(tr("Confirmar y guardar")).clicked();
                        close = ui.button(tr("Cancelar")).clicked();
                    });
                });
        }
        if close {
            edit.checked = None;
        }
        if let Some(object) = open {
            self.open_object(conn, object);
        }
        if compile {
            self.compile(tab, conn, d.object.oid, false);
        }
        if confirm {
            self.compile(tab, conn, d.object.oid, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_unsaved_code_and_finds_lines() {
        let mut edit = CodeEdit::default();
        edit.follow("a");
        assert!(!edit.dirty() && edit.text == "a");
        edit.text = "mío".into();
        edit.follow("b");
        assert!(edit.dirty() && edit.text == "mío" && edit.original == "a");
        assert_eq!(line_range("uno\nñandú\ntres", 2), (4, 9));
    }
}
