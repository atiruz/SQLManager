//! Sección «Datos» de la ficha de una tabla o vista: lectura por páginas en la
//! rejilla, con orden, agrupación y totales.
use crate::core::i18n::{fill, tr};
use super::{grid, App};
use crate::core::{
    catalog::Details,
    db::{self, ResultSet},
    edit, result,
};
use eframe::egui;

#[derive(Default)]
pub struct DataPage {
    results: Vec<ResultSet>,
    shown: usize,
    grid: Box<grid::State>,
    filter: String,
    offset: u64,
    /// 0 hasta la primera lectura.
    page: u32,
    request: u64,
    loading: bool,
    error: String,
}

impl App {
    fn load_page(&mut self, tab: u64, conn: i64, d: &Details) {
        let Some(session) = self.session(conn) else { return };
        let limit = self.profile(conn).map_or(0, |p| p.row_limit);
        self.next_epoch += 1;
        let request = self.next_epoch;
        let Some((_, view)) = self.editor.view_mut(tab) else { return };
        let data = &mut view.data;
        data.page = if limit == 0 { 1000 } else { limit.min(5000) };
        data.request = request;
        let query =
            edit::page_query(&d.object.schema, &d.object.name, &d.columns, &data.filter, data.page, data.offset);
        let query = match query {
            Ok(q) => q,
            Err(e) => {
                data.error = format!("{e:#}");
                return;
            }
        };
        data.loading = true;
        data.error.clear();
        let max = data.page as usize;
        self.spawn(
            async move {
                let client = session.extra_connection().await?;
                // El filtro lo escribe el usuario: leer nunca debe modificar.
                db::run(&client, "BEGIN READ ONLY", 0).await?;
                let mut sets = db::run(&client, &query, max).await?;
                // Tipos de columna, para alinear números y marcar booleanos.
                if let Some(set) = sets.last_mut() {
                    set.meta = result::describe(&session, &query).await.ok().map(std::sync::Arc::new);
                }
                Ok::<_, anyhow::Error>(sets)
            },
            move |app, result| {
                let Some((_, view)) = app.editor.view_mut(tab).filter(|v| v.1.data.request == request) else { return };
                view.data.loading = false;
                *view.data.grid = Default::default();
                view.data.shown = 0;
                match result {
                    Ok(sets) => view.data.results = sets,
                    Err(e) => {
                        view.data.results.clear();
                        view.data.error = format!("{e:#}");
                    }
                }
            },
        );
    }

    /// `data` se saca de la ficha mientras se dibuja.
    pub(super) fn data_page_ui(&mut self, ui: &mut egui::Ui, tab: u64, conn: i64, d: &Details) {
        let Some((_, view)) = self.editor.view_mut(tab) else { return };
        let mut data = std::mem::take(&mut view.data);
        let mut reload = data.page == 0;
        ui.horizontal_wrapped(|ui| {
            let field = egui::TextEdit::singleline(&mut data.filter).hint_text(tr("Condición WHERE")).desired_width(260.0);
            let enter = ui.add(field).lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if enter || ui.add_enabled(!data.loading, egui::Button::new(tr("Cargar"))).clicked() {
                data.offset = 0;
                reload = true;
            }
            if ui.add_enabled(data.offset > 0, egui::Button::new(tr("< Anteriores"))).clicked() {
                data.offset = data.offset.saturating_sub(data.page.into());
                reload = true;
            }
            let loaded = data.results.first().map_or(0, |r| r.rows.len());
            if ui.add_enabled(loaded > 0 && loaded == data.page as usize, egui::Button::new(tr("Siguientes >"))).clicked() {
                data.offset += u64::from(data.page);
                reload = true;
            }
            ui.weak(fill(tr("desde la fila {} · páginas de {}"), &[&(data.offset + 1), &data.page]));
            if data.loading {
                ui.spinner();
            }
        });
        if !data.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &data.error);
        }
        if !data.results.is_empty() {
            if let Some(message) = grid::show(ui, tab, &data.results, &mut data.shown, &mut data.grid) {
                self.status = message;
            }
        }
        if let Some((_, view)) = self.editor.view_mut(tab) {
            view.data = data;
        }
        if reload {
            self.load_page(tab, conn, d);
        }
    }
}
