//! Todo cambio hecho con formularios se revisa aquí antes de ejecutarse.
use crate::core::i18n::{fill, tr};
use crate::core::store::address;
use super::App;
use crate::core::{edit, sql, store::HistoryEntry};
use eframe::egui;

/// Qué ventana debe actualizarse cuando el SQL termina bien.
#[derive(Clone, Copy, PartialEq)]
pub enum After {
    Schema,
    Data,
    Designer,
    Roles,
    /// La ventana de un rol, que se cierra al guardarlo.
    Role(u64),
    Grants,
    Activity,
    Extensions,
}

pub struct Script {
    pub conn: i64,
    pub title: String,
    pub statements: Vec<String>,
    /// Todo o nada; VACUUM no lo admite.
    pub transactional: bool,
    /// Cada sentencia debe afectar exactamente una fila.
    pub one_row: bool,
    pub warning: Option<String>,
    pub after: After,
    pub running: bool,
    pub error: Option<String>,
}

impl Script {
    pub fn new(conn: i64, title: &str, statements: Vec<String>, after: After) -> Self {
        Self {
            conn,
            title: title.into(),
            statements,
            transactional: true,
            one_row: false,
            warning: None,
            after,
            running: false,
            error: None,
        }
    }
}

impl App {
    /// Abre la revisión; si no hay nada que ejecutar, lo dice.
    pub(super) fn review(&mut self, script: Script) {
        if script.statements.is_empty() {
            self.status = tr("No hay cambios").into();
        } else if self.script.as_ref().is_some_and(|s| s.running) {
            self.status = tr("Espere a que termine la operación en curso").into();
        } else {
            self.script = Some(script);
        }
    }

    fn run_script(&mut self) {
        let Some(script) = &mut self.script else { return };
        let conn = script.conn;
        let (statements, transactional, one_row) = (script.statements.clone(), script.transactional, script.one_row);
        let after = script.after;
        script.running = true;
        script.error = None;
        let Some(session) = self.session(conn) else {
            self.script = None;
            self.status = tr("La conexión está cerrada").into();
            return;
        };
        let (connection, database) = (session.profile.name.clone(), session.profile.database.clone());
        let text = statements.join(";\n") + ";";
        // `spawn`: el resultado debe llegar aunque se cierre la conexión.
        self.spawn(
            async move { edit::apply(&session, &statements, transactional, one_row).await },
            move |app, result| {
                let error = result.as_ref().err().map(|e| format!("{e:#}"));
                let logged = app.store.add_history(&HistoryEntry {
                    at: String::new(),
                    connection,
                    database,
                    sql: text,
                    millis: 0,
                    rows: 0,
                    error: error.clone(),
                });
                app.report(logged);
                match error {
                    None => {
                        app.script = None;
                        app.status = tr("Cambios aplicados").into();
                        app.after_script(conn, after);
                    }
                    Some(e) => {
                        if let Some(s) = &mut app.script {
                            s.running = false;
                            s.error = Some(e);
                        }
                    }
                }
            },
        );
    }

    fn after_script(&mut self, conn: i64, after: After) {
        match after {
            After::Schema => self.load_schemas(conn),
            After::Designer => {
                self.designer = None;
                self.load_schemas(conn);
            }
            After::Data => self.data_applied(),
            After::Roles => self.reload_users(conn),
            After::Role(tab) => {
                self.editor.close(tab);
                self.reload_users(conn);
            }
            After::Grants => self.load_grants(),
            After::Activity => self.load_activity(),
            After::Extensions => self.load_report(),
        }
    }

    pub(super) fn script_ui(&mut self, ctx: &egui::Context) {
        let Some(s) = &self.script else { return };
        let target = self.profile(s.conn).map_or_else(String::new, |p| fill(tr("{} en {}"), &[&p.database, &address(&p.host, p.port)]));
        let (mut run, mut close) = (false, false);
        egui::Window::new(&s.title)
            .id(egui::Id::new("script-review"))
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .order(egui::Order::Foreground)
            .default_width(560.0)
            .show(ctx, |ui| {
                ui.label(fill(tr("Se ejecutará en {}:"), &[&target]));
                egui::ScrollArea::both().max_height(260.0).show(ui, |ui| {
                    for statement in &s.statements {
                        ui.monospace(format!("{};", sql::redact(statement)));
                    }
                });
                if let Some(w) = &s.warning {
                    ui.colored_label(ui.visuals().warn_fg_color, w);
                }
                if let Some(e) = &s.error {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    run = ui.add_enabled(!s.running, egui::Button::new(tr("Ejecutar"))).clicked();
                    close = ui.add_enabled(!s.running, egui::Button::new(tr("Cancelar"))).clicked();
                    if s.running {
                        ui.spinner();
                    }
                });
            });
        if close {
            self.script = None;
        } else if run {
            self.run_script();
        }
    }
}
