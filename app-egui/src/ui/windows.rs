//! Ventanas internas: una de consultas por base de datos, con sus pestañas, y
//! una por cada objeto abierto. La barra inferior cambia entre ellas.
use crate::core::i18n::{fill, tr};
use super::{colors, icons::{self, Glyph}};
use super::{tree::server_heading, App};
use crate::core::store;
use eframe::egui::{self, Key, Modifiers};

/// Órdenes sobre las pestañas de consulta.
pub enum QueryCommand {
    New,
    Show(u64),
    Rename(u64),
    Delete(u64),
    DeleteAll,
}

/// Pestaña con su «×» dentro; el botón central también la cierra.
/// Devuelve (mostrar, cerrar).
fn closable_tab(
    ui: &mut egui::Ui,
    selected: bool,
    tab: u64,
    glyph: Glyph,
    title: &str,
    hint: &str,
    tint: Option<egui::Color32>,
) -> (egui::Response, bool) {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text = ui.painter().layout_no_wrap(icons::padded(title), font.clone(), egui::Color32::PLACEHOLDER);
    let padding = ui.spacing().button_padding;
    let height = (text.size().y + 2.0 * padding.y).max(ui.spacing().interact_size.y);
    let cross = height - 4.0;
    let size = egui::vec2(text.size().x + cross + 2.0 * padding.x + 4.0, height);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let response = response.on_hover_text(hint);
    let cross_rect = egui::Rect::from_center_size(
        egui::pos2(rect.right() - 2.0 - cross / 2.0, rect.center().y),
        egui::Vec2::splat(cross),
    );
    // Se registra después para que quede por encima de la pestaña.
    let button = ui.interact(cross_rect, ui.id().with(("close-tab", tab)), egui::Sense::click());

    let style = ui.style().interact_selectable(&response, selected);
    let painter = ui.painter();
    let fill = if selected { style.bg_fill } else { style.weak_bg_fill };
    painter.rect_filled(rect, style.corner_radius, fill);
    let at = egui::pos2(rect.left() + padding.x, rect.center().y - text.size().y / 2.0);
    painter.galley(at, text, style.text_color());
    let icon = egui::Rect::from_center_size(egui::pos2(at.x + 6.0, rect.center().y), egui::Vec2::splat(13.0));
    icons::glyph(painter, icon, glyph, tint.unwrap_or(style.text_color()));
    if button.hovered() {
        painter.rect_filled(cross_rect, style.corner_radius, ui.visuals().widgets.hovered.bg_fill);
    }
    let color = if button.hovered() { ui.visuals().strong_text_color() } else { style.text_color() };
    painter.text(cross_rect.center(), egui::Align2::CENTER_CENTER, "×", font, color);
    let button = button.on_hover_text(tr("Cerrar"));

    let close = button.clicked() || button.middle_clicked() || response.middle_clicked();
    (response, close)
}

impl App {
    /// Atajos de las pestañas de consulta.
    pub(super) fn query_shortcuts(&mut self, ctx: &egui::Context) {
        let pressed = ctx.input_mut(|i| {
            let mut remove = |m| i.consume_key(m, Key::Delete) || i.consume_key(m, Key::Backspace);
            if remove(Modifiers::CTRL | Modifiers::SHIFT) {
                Some(QueryCommand::DeleteAll)
            } else if remove(Modifiers::ALT | Modifiers::SHIFT) {
                self.editor.current_query().map(QueryCommand::Delete)
            } else if i.consume_key(Modifiers::COMMAND, Key::N) {
                Some(QueryCommand::New)
            } else if i.consume_key(Modifiers::CTRL, Key::F2) {
                self.editor.current_query().map(QueryCommand::Rename)
            } else {
                None
            }
        });
        if let Some(command) = pressed {
            self.query_command(command);
        }
    }

    pub(super) fn query_command(&mut self, command: QueryCommand) {
        let conn = self.editor.current_conn().or(self.active);
        match command {
            QueryCommand::New => self.editor.new_query(conn),
            QueryCommand::Show(tab) => self.editor.activate(tab),
            QueryCommand::Rename(tab) => self.editor.start_rename(tab),
            QueryCommand::Delete(tab) => self.ask_delete(vec![tab]),
            QueryCommand::DeleteAll if self.editor.current_query().is_none() => {}
            QueryCommand::DeleteAll => {
                let all = self.editor.queries(self.editor.current_conn()).iter().map(|t| t.0).collect();
                self.ask_delete(all);
            }
        }
    }

    /// Borrar texto escrito se confirma; las pestañas vacías, no.
    fn ask_delete(&mut self, tabs: Vec<u64>) {
        if self.editor.has_text(&tabs) {
            self.deleting = Some(tabs);
        } else {
            self.editor.delete(&tabs);
        }
    }

    pub(super) fn delete_ui(&mut self, ctx: &egui::Context) {
        let Some(tabs) = &self.deleting else { return };
        let (mut confirm, mut cancel) = (false, false);
        egui::Window::new(tr("Borrar consultas"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let what = match tabs.len() {
                    1 => tr("esta consulta").to_string(),
                    n => fill(tr("las {} consultas de esta ventana"), &[&n]),
                };
                ui.label(fill(tr("¿Borrar {}? El SQL escrito se pierde."), &[&what]));
                ui.weak(tr("Lo ya ejecutado sigue en el historial. Lo no confirmado se revierte."));
                ui.horizontal(|ui| {
                    confirm = ui.button(tr("Borrar")).clicked();
                    cancel = ui.button(tr("Cancelar")).clicked();
                });
            });
        if confirm {
            let tabs = self.deleting.take().unwrap_or_default();
            self.editor.delete(&tabs);
        } else if cancel {
            self.deleting = None;
        }
    }

    pub(super) fn close_ui(&mut self, ctx: &egui::Context) {
        let Some(tab) = self.closing else { return };
        let (mut confirm, mut cancel) = (false, false);
        egui::Window::new(tr("Cerrar ventana"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.label(tr("Esta ventana tiene cambios sin guardar ni compilar. Si cierra, se pierden."));
                ui.horizontal(|ui| {
                    confirm = ui.button(tr("Cerrar y descartar")).clicked();
                    cancel = ui.button(tr("Seguir editando")).clicked();
                });
            });
        if confirm {
            self.editor.close(tab);
        }
        if confirm || cancel {
            self.closing = None;
        }
    }

    /// Al pedir el cierre de la aplicación se pregunta antes de salir.
    pub(super) fn quit_ui(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit_confirmed {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.quitting = true;
        }
        if !self.quitting {
            return;
        }
        let (mut confirm, mut cancel) = (false, ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)));
        egui::Window::new(tr("Cerrar SQLManager"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.label(tr("¿Cerrar SQLManager?"));
                let lines = self.editor.quit_warnings();
                if lines.is_empty() {
                    ui.weak(tr("Las consultas escritas se conservan."));
                }
                for line in lines {
                    ui.weak(line);
                }
                ui.horizontal(|ui| {
                    confirm = ui.button(tr("Cerrar")).clicked();
                    cancel |= ui.button(tr("Cancelar")).clicked();
                });
            });
        if confirm {
            self.quit_confirmed = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if cancel {
            self.relaunch = None;
        }
        if confirm || cancel {
            self.quitting = false;
        }
    }

    /// Lista de ventanas abiertas.
    pub(super) fn window_bar_ui(&mut self, ui: &mut egui::Ui) {
        let current = self.editor.current_window();
        let (mut queries, mut object, mut close) = (None, None, None);
        let mut panel = None;
        let (mut close_queries, mut disconnect) = (None, None);
        ui.horizontal_wrapped(|ui| {
            for conn in self.editor.query_windows() {
                let name = conn.and_then(|c| self.profile(c)).map(|p| {
                    let key = p.server_key();
                    let server = store::by_server(&self.profiles).into_iter().find(|s| s.0 == key);
                    let server = server.map_or_else(|| p.host.clone(), |(k, list)| server_heading(&k, &list));
                    fill(tr(" · {} en {}"), &[&p.database, &server])
                });
                let Some(id) = conn else { continue };
                let title = format!("{}{}", tr("Consultas"), name.unwrap_or_default());
                let color = self.profile(id).and_then(|p| colors::of(&self.colors, p));
                let selected = current == Some((conn, None)) && !self.editor.idle();
                // Un identificador que no choque con el de ninguna pestaña.
                let key = u64::MAX - id as u64;
                let (response, closed) = closable_tab(ui, selected, key, Glyph::Query, &title, tr("Consultas"), color);
                response.context_menu(|ui| {
                    if ui.button(tr("Cerrar ventana")).clicked() {
                        close_queries = Some(id);
                        ui.close_menu();
                    }
                    if ui.button(tr("Desconectar")).clicked() {
                        disconnect = Some(id);
                        ui.close_menu();
                    }
                });
                if closed {
                    close_queries = Some(id);
                } else if response.clicked() {
                    queries = Some(conn);
                }
            }
            for (tab, conn, title, database) in self.editor.object_windows() {
                ui.separator();
                let database = self.profile(conn).map_or(database, |p| p.database.clone());
                let selected = current == Some((Some(conn), Some(tab)));
                let (response, closed) = closable_tab(ui, selected, tab, Glyph::Object, &title, &database, None);
                let shown = response.clicked();
                if closed {
                    close = Some(tab);
                } else if shown {
                    object = Some((tab, conn));
                }
            }
            for (tab, title, glyph) in self.editor.panel_windows() {
                ui.separator();
                let selected = self.editor.active_panel() == Some(tab);
                let (response, closed) = closable_tab(ui, selected, tab, glyph, &title, tr("Administración"), None);
                let shown = response.clicked();
                if closed {
                    close = Some(tab);
                } else if shown {
                    panel = Some(tab);
                }
            }
        });
        if let Some(tab) = panel {
            self.editor.activate(tab);
        }
        if let Some(conn) = queries {
            self.active = conn.or(self.active);
            self.editor.show_queries(conn);
        }
        if let Some((tab, conn)) = object {
            self.active = Some(conn);
            self.editor.activate(tab);
        }
        if let Some(tab) = close {
            self.close_window(tab);
        }
        if let Some(id) = close_queries {
            self.editor.close_queries(id);
        }
        if let Some(id) = disconnect {
            self.disconnect(id);
        }
    }

    /// Cierra una ventana; si perdería cambios, pregunta antes.
    pub(super) fn close_window(&mut self, tab: u64) {
        if self.editor.unsaved(tab) {
            self.closing = Some(tab);
        } else {
            self.editor.close(tab);
        }
    }

    /// Pestañas de la ventana de consultas actual.
    pub(super) fn query_tabs_ui(&mut self, ui: &mut egui::Ui) {
        let conn = self.editor.current_conn();
        let current = self.editor.current_query();
        let mut command = None;
        let mut renamed = None;
        ui.horizontal_wrapped(|ui| {
            for (tab, title) in self.editor.queries(conn) {
                if let Some((_, text, focus)) = self.editor.renaming.as_mut().filter(|r| r.0 == tab) {
                    let field = ui.add(egui::TextEdit::singleline(text).desired_width(120.0));
                    if std::mem::take(focus) {
                        field.request_focus();
                    } else if field.lost_focus() {
                        // Escape descarta el cambio.
                        renamed = Some(!ui.input(|i| i.key_pressed(Key::Escape)));
                    }
                    continue;
                }
                let selected = current == Some(tab);
                let hint = tr("Doble clic para cambiar el nombre");
                let (response, closed) = closable_tab(ui, selected, tab, Glyph::Query, &title, hint, None);
                if closed {
                    // Como «Borrar esta consulta»: si tiene texto, se pregunta.
                    command = Some(QueryCommand::Delete(tab));
                } else if response.clicked() {
                    command = Some(QueryCommand::Show(tab));
                }
                if response.double_clicked() {
                    command = Some(QueryCommand::Rename(tab));
                }
                response.context_menu(|ui| {
                    for (label, shortcut, action) in [
                        (tr("Nueva consulta"), "⌘/Ctrl+N", QueryCommand::New),
                        (tr("Borrar esta consulta"), "Shift+Alt+Supr", QueryCommand::Delete(tab)),
                        (tr("Borrar todas las consultas"), "Shift+Ctrl+Supr", QueryCommand::DeleteAll),
                        (tr("Cambiar nombre"), "Ctrl+F2", QueryCommand::Rename(tab)),
                    ] {
                        if ui.add(egui::Button::new(label).shortcut_text(shortcut)).clicked() {
                            command = Some(action);
                            ui.close_menu();
                        }
                    }
                });
            }
            if icons::button(ui, Glyph::Plus, "").on_hover_text(tr("Nueva consulta (⌘/Ctrl+N)")).clicked() {
                command = Some(QueryCommand::New);
            }
        });
        if let Some(keep) = renamed {
            self.editor.finish_rename(keep);
        }
        if let Some(command) = command {
            self.query_command(command);
        }
    }
}
