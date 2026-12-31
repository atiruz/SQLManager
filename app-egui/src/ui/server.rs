//! Actividad del servidor: sesiones, bloqueos y cómo detenerlas.
use crate::core::i18n::{fill, tr};
use super::{
    script::{After, Script},
    App,
};
use crate::core::db::{self, ResultSet};
use eframe::egui;
use egui_extras::{Column, TableBuilder};

const SESSIONS: &str = "SELECT pid, usename AS usuario, datname AS base, application_name AS aplicacion, state AS estado,
       wait_event AS espera, array_to_string(pg_catalog.pg_blocking_pids(pid), ', ') AS bloqueada_por,
       date_trunc('second', now() - query_start)::text AS duracion, left(query, 500) AS consulta
  FROM pg_catalog.pg_stat_activity
 WHERE pid <> pg_catalog.pg_backend_pid() AND datname IS NOT NULL
 ORDER BY (state = 'active') DESC, query_start";

pub struct Activity {
    conn: i64,
    result: ResultSet,
    selected: Option<String>,
    only_blocked: bool,
    message: String,
}

impl App {
    pub(super) fn open_activity(&mut self, conn: i64) {
        self.activity =
            Some(Activity { conn, result: ResultSet::default(), selected: None, only_blocked: false, message: String::new() });
        self.load_activity();
    }

    pub(super) fn load_activity(&mut self) {
        let Some(conn) = self.activity.as_ref().map(|a| a.conn) else { return };
        let Some(session) = self.session(conn) else { return };
        self.spawn_for(conn, async move { db::run(&session.meta, SESSIONS, 2000).await }, move |app, result| {
            let Some(a) = app.activity.as_mut().filter(|a| a.conn == conn) else { return };
            match result {
                Ok(mut sets) => {
                    a.result = sets.pop().unwrap_or_default();
                    a.message.clear();
                }
                Err(e) => a.message = format!("{e:#}"),
            }
        });
    }

    pub(super) fn activity_ui(&mut self, ctx: &egui::Context) {
        let Some(conn) = self.activity.as_ref().map(|a| a.conn) else { return };
        if self.session(conn).is_none() {
            self.activity = None;
            return;
        }
        let Some(a) = &mut self.activity else { return };
        let (mut open, mut refresh, mut stop) = (true, false, None);
        egui::Window::new(tr("Actividad del servidor")).open(&mut open).default_size([900.0, 400.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                refresh = ui.button(tr("Actualizar")).clicked();
                ui.checkbox(&mut a.only_blocked, tr("Solo bloqueadas"));
                let chosen = a.selected.is_some();
                if ui.add_enabled(chosen, egui::Button::new(tr("Cancelar consulta…"))).clicked() {
                    stop = a.selected.clone().map(|pid| ("pg_cancel_backend", pid));
                }
                if ui.add_enabled(chosen, egui::Button::new(tr("Terminar sesión…"))).clicked() {
                    stop = a.selected.clone().map(|pid| ("pg_terminate_backend", pid));
                }
            });
            if !a.message.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &a.message);
            }
            let blocked = a.result.columns.iter().position(|c| c == "bloqueada_por");
            let rows: Vec<&Vec<Option<String>>> = a
                .result
                .rows
                .iter()
                .filter(|r| !a.only_blocked || blocked.is_some_and(|i| r[i].as_deref().is_some_and(|v| !v.is_empty())))
                .collect();
            ui.weak(fill(tr("{} sesiones"), &[&rows.len()]));
            if a.result.columns.is_empty() {
                return;
            }
            egui::ScrollArea::horizontal().show(ui, |ui| {
                TableBuilder::new(ui)
                    .striped(true)
                    .auto_shrink(false)
                    .sense(egui::Sense::click())
                    .columns(Column::initial(100.0).at_least(40.0).resizable(true).clip(true), a.result.columns.len() - 1)
                    .column(Column::initial(420.0).resizable(true).clip(true))
                    .header(22.0, |mut header| {
                        for name in &a.result.columns {
                            header.col(|ui| {
                                ui.strong(name);
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(20.0, rows.len(), |mut table_row| {
                            let row = rows[table_row.index()];
                            table_row.set_selected(a.selected.is_some() && a.selected == row[0]);
                            for value in row {
                                table_row.col(|ui| {
                                    let text = value.as_deref().unwrap_or("").replace('\n', " ");
                                    let response = ui.add(egui::Label::new(&text).truncate().selectable(false));
                                    response.on_hover_text(text);
                                });
                            }
                            if table_row.response().clicked() {
                                a.selected = row[0].clone();
                            }
                        });
                    });
            });
        });
        if let Some((function, pid)) = stop {
            // El pid viene del servidor, pero solo se admite como número.
            if let Ok(pid) = pid.parse::<i32>() {
                let statement = format!("SELECT pg_catalog.{function}({pid})");
                let mut script = Script::new(conn, tr("Detener sesión"), vec![statement], After::Activity);
                script.warning = Some(if function == "pg_terminate_backend" {
                    tr("Se cerrará esa sesión y se revertirá su transacción.").into()
                } else {
                    tr("Se cancelará la consulta que está ejecutando.").into()
                });
                self.review(script);
            }
        }
        if !open {
            self.activity = None;
        } else if refresh {
            self.load_activity();
        }
    }
}
