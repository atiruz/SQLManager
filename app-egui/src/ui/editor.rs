use crate::core::i18n::{fill, tr};
use super::diagram_view::DiagramView;
use super::icons::{self, Glyph};
use super::roles::{RoleTab, Users};
use super::{
    writing::Pending,
    code,
    object::ObjectView,grid, App};
use std::sync::Arc;
use crate::core::{
    result::{self, Edit},
    catalog::{Object, ObjectKind},
    analyze::{self, PlanLine},
    db::ResultSet,
    sql::{self, Kind},
    db::Session,
    store::{HistoryEntry, SavedTab},
};
use eframe::egui::{self, Key, Modifiers};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

enum Output {
    Empty,
    Results(Vec<ResultSet>, usize, Box<grid::State>),
    Plan(Vec<PlanLine>),
}

/// Contenido de una ventana de administración.
pub enum Panel {
    Users(Box<Users>),
    Role(Box<RoleTab>),
    Diagram(Box<DiagramView>),
}

struct Tab {
    id: u64,
    title: String,
    sql: String,
    /// Selección en caracteres.
    selection: (usize, usize),
    output: Output,
    running: bool,
    /// Conexión en la que se ejecuta; no cambia sola.
    conn: Option<i64>,
    /// Sesión propia de la pestaña, con la época de la conexión que la creó.
    own: Option<(i64, u64, Session)>,
    /// Sesión del plan o análisis en curso, para poder cancelarlo.
    analysis: Option<Session>,
    /// Puede haber una transacción sin confirmar (modo manual).
    pending: bool,
    /// La pestaña muestra la ficha de un objeto en vez de una consulta.
    view: Option<ObjectView>,
    /// La pestaña es una ventana de administración.
    panel: Option<Panel>,
    /// Desde qué pestaña se abrió la ventana, para volver al cerrarla.
    back: u64,
    popup: code::Popup,
    /// Con resultados en pestaña aparte: se están viendo.
    show_results: bool,
    /// Lo que respondió el servidor en la última ejecución.
    messages: String,
    failed: bool,
}

impl Tab {
    fn new(id: u64, title: String, sql: String, conn: Option<i64>) -> Self {
        let selection = (0, 0);
        Self { id, title, sql, selection, output: Output::Empty, running: false, conn, own: None, analysis: None, pending: false, view: None, panel: None, back: 0, popup: Default::default(), show_results: false, messages: String::new(), failed: false }
    }

    fn is_query_tab(&self) -> bool {
        self.view.is_none() && self.panel.is_none()
    }

    /// Su sesión, si sigue siendo de la conexión elegida y esta no se reabrió.
    fn session(&self, epoch: Option<u64>) -> Option<Session> {
        let (conn, e, session) = self.own.as_ref()?;
        (Some(*conn) == self.conn && Some(*e) == epoch).then(|| session.clone())
    }
}

pub struct Editor {
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    /// Última consulta vista en cada ventana.
    last: HashMap<Option<i64>, u64>,
    /// Conexiones abiertas: las ventanas de las demás están cerradas.
    open: HashSet<i64>,
    /// Conexiones cuya ventana de consultas se cerró con la base conectada.
    closed: HashSet<i64>,
    /// Ventana que se veía de cada conexión cerrada, para volver a ella.
    resume: HashMap<i64, u64>,
    /// (pestaña, nombre nuevo, pedir el foco)
    pub(super) renaming: Option<(u64, String, bool)>,
}

impl Default for Editor {
    fn default() -> Self {
        let mut e = Self { tabs: Vec::new(), active: 0, next_id: 0, last: HashMap::new(), open: HashSet::new(), closed: HashSet::new(), resume: HashMap::new(), renaming: None };
        e.new_query(None);
        e
    }
}

impl Editor {
    /// Abre el SQL en la pestaña actual si está vacía; si no, en una nueva.
    pub fn open(&mut self, title: String, sql: String, conn: Option<i64>) {
        if let Some(conn) = conn {
            self.closed.remove(&conn);
        }
        if let Some(tab) = self.tabs.get_mut(self.active).filter(|t| t.is_query_tab() && t.sql.trim().is_empty() && !t.running && !t.pending) {
            (tab.title, tab.sql, tab.selection, tab.conn) = (title, sql, (0, 0), conn);
            return;
        }
        self.next_id += 1;
        self.tabs.push(Tab::new(self.next_id, title, sql, conn));
        self.active = self.tabs.len() - 1;
    }

    fn is_query(&self, tab: &Tab, conn: Option<i64>) -> bool {
        tab.is_query_tab() && tab.conn == conn
    }

    /// (id, nombre) de las consultas de una ventana.
    pub fn queries(&self, conn: Option<i64>) -> Vec<(u64, String)> {
        self.tabs.iter().filter(|t| self.is_query(t, conn)).map(|t| (t.id, t.title.clone())).collect()
    }

    pub fn current_query(&self) -> Option<u64> {
        self.tabs.get(self.active).filter(|t| t.is_query_tab()).map(|t| t.id)
    }

    /// (conexión, pestaña del objeto si es su ventana)
    pub fn current_window(&self) -> Option<(Option<i64>, Option<u64>)> {
        let shown = self.tabs.get(self.active).filter(|t| t.panel.is_none());
        shown.map(|t| (t.conn, t.view.as_ref().map(|_| t.id)))
    }

    /// Abre una ventana de administración.
    pub fn add_panel(&mut self, title: String, panel: Panel) -> u64 {
        let back = self.tabs.get(self.active).map_or(0, |t| t.id);
        self.next_id += 1;
        let mut tab = Tab::new(self.next_id, title, String::new(), None);
        (tab.panel, tab.back) = (Some(panel), back);
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
        self.next_id
    }

    pub fn active_panel(&self) -> Option<u64> {
        self.tabs.get(self.active).filter(|t| t.panel.is_some()).map(|t| t.id)
    }

    pub fn panel_mut(&mut self, tab: u64) -> Option<&mut Panel> {
        self.tabs.iter_mut().find(|t| t.id == tab)?.panel.as_mut()
    }

    pub fn find_panels(&self, wanted: impl Fn(&Panel) -> bool) -> Vec<u64> {
        self.tabs.iter().filter(|t| t.panel.as_ref().is_some_and(&wanted)).map(|t| t.id).collect()
    }

    pub fn find_panel(&self, wanted: impl Fn(&Panel) -> bool) -> Option<u64> {
        self.find_panels(wanted).first().copied()
    }

    /// (pestaña, título, icono)
    pub fn panel_windows(&self) -> Vec<(u64, String, Glyph)> {
        let glyph = |p: &Panel| match p {
            Panel::Role(r) if !r.group() => Glyph::User,
            Panel::Diagram(_) => Glyph::Object,
            _ => Glyph::Users,
        };
        self.tabs.iter().filter_map(|t| Some((t.id, t.title.clone(), glyph(t.panel.as_ref()?)))).collect()
    }

    pub fn set_title(&mut self, tab: u64, title: String) {
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) {
            t.title = title;
        }
    }

    pub fn query_windows(&self) -> Vec<Option<i64>> {
        let mut out = Vec::new();
        // Las consultas sin conexión no tienen ventana.
        let wanted = |t: &&Tab| t.is_query_tab() && t.conn.is_some() && self.visible(t);
        for t in self.tabs.iter().filter(wanted) {
            if !out.contains(&t.conn) {
                out.push(t.conn);
            }
        }
        out
    }

    /// (pestaña, conexión, título, base)
    pub fn object_windows(&self) -> Vec<(u64, i64, String, String)> {
        self.tabs
            .iter()
            .filter(|t| self.visible(t))
            .filter_map(|t| Some((t.id, t.conn?, t.title.clone(), t.view.as_ref()?.object.schema.clone())))
            .collect()
    }

    pub fn activate(&mut self, tab: u64) {
        if let Some(i) = self.tabs.iter().position(|t| t.id == tab) {
            if let (true, Some(conn)) = (self.tabs[i].is_query_tab(), self.tabs[i].conn) {
                self.closed.remove(&conn);
            }
            self.active = i;
        }
    }

    /// Consulta nueva, numerada a continuación de las de su ventana.
    pub fn new_query(&mut self, conn: Option<i64>) {
        if let Some(conn) = conn {
            self.closed.remove(&conn);
        }
        let last = self.queries(conn).iter().filter_map(|t| t.1.parse::<u32>().ok()).max();
        self.next_id += 1;
        let title = (last.unwrap_or(0) + 1).to_string();
        self.tabs.push(Tab::new(self.next_id, title, String::new(), conn));
        self.active = self.tabs.len() - 1;
    }

    /// Pasa a la ventana de consultas de una conexión.
    pub fn show_queries(&mut self, conn: Option<i64>) {
        if let Some(conn) = conn {
            self.closed.remove(&conn);
        }
        if self.tabs.get(self.active).is_some_and(|t| self.is_query(t, conn)) {
            return;
        }
        let found = self
            .last
            .get(&conn)
            .and_then(|&id| self.tabs.iter().position(|t| t.id == id && self.is_query(t, conn)))
            .or_else(|| self.tabs.iter().position(|t| self.is_query(t, conn)));
        // Una consulta vacía sin conexión pasa a ser de esta.
        let spare = || self.tabs.iter().position(|t| t.is_query_tab() && t.conn.is_none() && t.sql.trim().is_empty());
        match found.or_else(spare) {
            Some(i) => {
                self.active = i;
                self.tabs[i].conn = conn;
            }
            None => self.new_query(conn),
        }
    }

    /// Recuerda dónde se estaba en cada ventana.
    pub fn remember(&mut self) {
        if let Some(t) = self.tabs.get(self.active).filter(|t| t.is_query_tab()) {
            self.last.insert(t.conn, t.id);
        }
    }

    pub fn has_text(&self, tabs: &[u64]) -> bool {
        self.tabs.iter().any(|t| tabs.contains(&t.id) && (!t.sql.trim().is_empty() || t.pending))
    }

    /// Borra consultas que no estén ejecutando; la ventana no queda vacía.
    pub fn delete(&mut self, tabs: &[u64]) {
        let Some(conn) = self.tabs.iter().find(|t| tabs.contains(&t.id)).map(|t| t.conn) else { return };
        let before = self.queries(conn);
        let position = before.iter().position(|t| tabs.contains(&t.0)).unwrap_or(0);
        let shown = self.current_query();
        for i in (0..self.tabs.len()).rev() {
            if tabs.contains(&self.tabs[i].id) && !self.tabs[i].running {
                self.remove(i);
            }
        }
        let left = self.queries(conn);
        match shown.filter(|id| left.iter().any(|t| t.0 == *id)).or_else(|| left.get(position).or(left.last()).map(|t| t.0)) {
            Some(id) => self.activate(id),
            None => self.new_query(conn),
        }
    }

    /// Cierra la ventana de un objeto y vuelve a las consultas de su conexión.
    pub fn close(&mut self, tab: u64) {
        let Some(i) = self.tabs.iter().position(|t| t.id == tab) else { return };
        let (conn, back, panel) = (self.tabs[i].conn, self.tabs[i].back, self.tabs[i].panel.is_some());
        let shown = i == self.active;
        self.remove(i);
        if !shown {
            return;
        }
        if !panel && conn.is_some_and(|c| self.closed.contains(&c)) {
            self.leave();
        } else if !panel {
            self.show_queries(conn);
        } else if let Some(i) = self.tabs.iter().position(|t| t.id == back && self.visible(t)) {
            self.active = i;
        } else {
            self.leave();
        }
    }

    pub fn start_rename(&mut self, tab: u64) {
        self.activate(tab);
        if let Some(t) = self.tabs.iter().find(|t| t.id == tab) {
            self.renaming = Some((tab, t.title.clone(), true));
        }
    }

    pub fn finish_rename(&mut self, keep: bool) {
        let Some((tab, name, _)) = self.renaming.take() else { return };
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) {
            if keep && !name.trim().is_empty() {
                t.title = name.trim().to_string();
            }
        }
    }

    /// Pestaña con la ficha del objeto; la crea si no está abierta.
    pub fn object_tab(&mut self, conn: i64, object: Object) -> u64 {
        let found = self.tabs.iter().position(|t| {
            t.conn == Some(conn) && t.view.as_ref().is_some_and(|v| v.object.oid == object.oid && v.object.kind == object.kind)
        });
        self.active = found.unwrap_or_else(|| {
            self.next_id += 1;
            let view = ObjectView::new(object);
            let mut tab = Tab::new(self.next_id, view.title(), String::new(), Some(conn));
            tab.view = Some(view);
            self.tabs.push(tab);
            self.tabs.len() - 1
        });
        self.tabs[self.active].id
    }

    pub fn object_tabs(&self, conn: i64) -> Vec<u64> {
        self.tabs.iter().filter(|t| t.conn == Some(conn) && t.view.is_some()).map(|t| t.id).collect()
    }

    pub fn view_mut(&mut self, tab: u64) -> Option<(i64, &mut ObjectView)> {
        let tab = self.tabs.iter_mut().find(|t| t.id == tab)?;
        Some((tab.conn?, tab.view.as_mut()?))
    }

    pub fn active_view(&self) -> Option<(u64, i64, &ObjectView)> {
        let tab = self.tabs.get(self.active)?;
        Some((tab.id, tab.conn?, tab.view.as_ref()?))
    }

    /// La ventana tiene cambios sin compilar o sin guardar.
    pub fn unsaved(&self, tab: u64) -> bool {
        self.tabs.iter().filter(|t| t.id == tab).any(|t| {
            t.view.as_ref().is_some_and(|v| v.code.dirty())
                || matches!(&t.panel, Some(Panel::Role(r)) if r.dirty())
        })
    }

    pub fn retitle(&mut self, tab: u64) {
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) {
            if let Some(v) = &t.view {
                t.title = v.title();
            }
        }
    }

    fn remove(&mut self, i: usize) {
        self.tabs.remove(i);
        if self.active >= i {
            self.active = self.active.saturating_sub(1);
        }
    }

    pub fn running(&self) -> bool {
        self.tabs.iter().any(|t| t.running)
    }

    fn visible(&self, tab: &Tab) -> bool {
        tab.conn.is_none_or(|c| self.open.contains(&c) && !(tab.is_query_tab() && self.closed.contains(&c)))
    }

    /// La pestaña actual es de una ventana cerrada: no hay nada que mostrar.
    pub fn idle(&self) -> bool {
        let shown = self.tabs.get(self.active).filter(|t| t.is_query_tab());
        shown.and_then(|t| t.conn).is_some_and(|c| self.closed.contains(&c))
    }

    /// Pasa a una base las consultas escritas que no son de ninguna.
    pub fn adopt_orphans(&mut self, conn: i64) -> usize {
        let mut found = Vec::new();
        for t in &mut self.tabs {
            if t.is_query_tab() && t.conn.is_none() && !t.sql.trim().is_empty() {
                t.conn = Some(conn);
                found.push(t.id);
            }
        }
        if let Some(&first) = found.first() {
            self.activate(first);
        }
        found.len()
    }

    /// Cierra la ventana de consultas de una base; las pestañas se conservan.
    pub fn close_queries(&mut self, conn: i64) {
        let shown = self.tabs.get(self.active).is_some_and(|t| self.is_query(t, Some(conn)));
        self.closed.insert(conn);
        self.renaming = None;
        if let Some(i) = shown.then(|| self.tabs.iter().position(|t| t.conn.is_some() && self.visible(t))).flatten() {
            self.active = i;
        }
    }

    /// Cierra las ventanas de la conexión sin perder su contenido, cierra sus
    /// sesiones y devuelve las que estaban ejecutando, para cancelarlas.
    pub fn close_sessions(&mut self, conn: i64) -> Vec<Session> {
        self.open.remove(&conn);
        self.closed.remove(&conn);
        // El diagrama no tiene sentido sin la conexión.
        for tab in self.find_panels(|p| matches!(p, Panel::Diagram(d) if d.conn == conn)) {
            self.close(tab);
        }
        self.renaming = None;
        let mut running = Vec::new();
        for t in &mut self.tabs {
            if t.own.as_ref().is_some_and(|o| o.0 == conn) {
                if let Some((_, _, session)) = t.own.take() {
                    if t.running {
                        running.push(session);
                    }
                }
                t.pending = false;
            }
            if t.conn == Some(conn) {
                (t.output, t.messages, t.show_results) = (Output::Empty, String::new(), false);
                // La ficha se vuelve a leer al reconectar.
                if let Some(v) = &mut t.view {
                    (v.details, v.data) = (None, Default::default());
                    v.error.clear();
                }
            }
        }
        if let Some(t) = self.tabs.get(self.active).filter(|t| t.conn == Some(conn)) {
            self.resume.insert(conn, t.id);
            self.leave();
        }
        running
    }

    /// Pasa a una ventana abierta; si no hay, a una consulta sin conexión.
    fn leave(&mut self) {
        let other = self.tabs.iter().position(|t| t.conn.is_some() && self.visible(t));
        if other.is_none() && self.idle() {
            return;
        }
        let spare = || self.tabs.iter().position(|t| t.is_query_tab() && t.conn.is_none());
        match other.or_else(spare) {
            Some(i) => self.active = i,
            None => self.new_query(None),
        }
    }

    /// Vuelve a abrir las ventanas de la conexión y pasa a la que se veía.
    pub fn connected(&mut self, conn: i64) {
        self.open.insert(conn);
        match self.resume.remove(&conn).filter(|id| self.tabs.iter().any(|t| t.id == *id)) {
            Some(id) => self.activate(id),
            None => self.show_queries(Some(conn)),
        }
    }

    /// Al iniciar no hay nada conectado: si la ventana que se veía es de una
    /// conexión, se recuerda para cuando se conecte y se deja de mostrar.
    pub fn park(&mut self) {
        if let Some((id, Some(conn))) = self.tabs.get(self.active).map(|t| (t.id, t.conn)) {
            if !self.open.contains(&conn) {
                self.resume.insert(conn, id);
                self.leave();
            }
        }
    }

    /// Fichas abiertas, para recuperarlas en la próxima ejecución.
    pub fn objects_json(&self) -> String {
        let list: Vec<serde_json::Value> = self
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let o = &t.view.as_ref()?.object;
                let active = i == self.active || t.conn.is_some_and(|c| self.resume.get(&c) == Some(&t.id));
                Some(serde_json::json!({
                    "conn": t.conn?, "schema": o.schema, "name": o.name,
                    "kind": kind_code(o.kind), "oid": o.oid, "active": active,
                    "code": t.view.as_ref().filter(|v| v.code.dirty()).map(|v| (&v.code.text, &v.code.original)),
                }))
            })
            .collect();
        serde_json::Value::from(list).to_string()
    }

    pub fn restore_objects(&mut self, json: &str) {
        let list: Vec<serde_json::Value> = serde_json::from_str(json).unwrap_or_default();
        let shown = self.active;
        for v in list {
            let (Some(conn), Some(schema), Some(name), Some(kind), Some(oid)) =
                (v["conn"].as_i64(), v["schema"].as_str(), v["name"].as_str(), v["kind"].as_str(), v["oid"].as_u64())
            else {
                continue;
            };
            let kind = ObjectKind::from_code(kind);
            let object = Object { schema: schema.into(), name: name.into(), kind, oid: oid as u32, flavor: Default::default() };
            let tab = self.object_tab(conn, object);
            if let (Some((_, view)), Some(text), Some(original)) =
                (self.view_mut(tab), v["code"][0].as_str(), v["code"][1].as_str())
            {
                (view.code.text, view.code.original) = (text.into(), original.into());
            }
            if v["active"].as_bool() == Some(true) {
                self.resume.insert(conn, tab);
            }
        }
        self.active = shown.min(self.tabs.len().saturating_sub(1));
    }

    /// Avisos para la confirmación de salida.
    pub fn quit_warnings(&self) -> Vec<&'static str> {
        let mut lines = Vec::new();
        if self.running() {
            lines.push(tr("Hay una consulta en ejecución."));
        }
        if self.tabs.iter().any(|t| self.unsaved(t.id)) {
            lines.push(tr("Hay cambios sin guardar en una ventana abierta: se perderán."));
        }
        if self.tabs.iter().any(|t| t.pending) {
            lines.push(tr("Lo que no haya confirmado en las transacciones se revertirá."));
        }
        lines
    }

    pub fn has_pending(&self, conn: i64) -> bool {
        self.tabs.iter().any(|t| t.pending && t.own.as_ref().is_some_and(|o| o.0 == conn))
    }

    /// Desvincula las pestañas de una conexión eliminada.
    pub fn forget(&mut self, conn: i64) {
        for i in (0..self.tabs.len()).rev() {
            let role = matches!(&self.tabs[i].panel, Some(Panel::Role(r)) if r.conn() == conn);
            if role || (self.tabs[i].view.is_some() && self.tabs[i].conn == Some(conn)) {
                self.remove(i);
            }
        }
        self.resume.remove(&conn);
        self.tabs.iter_mut().filter(|t| t.conn == Some(conn)).for_each(|t| t.conn = None);
    }

    pub fn snapshot(&self) -> Vec<SavedTab> {
        self.tabs
            .iter()
            .enumerate()
            .filter(|(_, t)| t.is_query_tab())
            .map(|(i, t)| SavedTab { title: t.title.clone(), sql: t.sql.clone(), conn: t.conn, active: i == self.active })
            .collect()
    }

    /// Añade fichas importadas; las que ya están abiertas no se tocan.
    pub fn import_objects(&mut self, list: Vec<serde_json::Value>) -> usize {
        let new: Vec<serde_json::Value> = list
            .into_iter()
            .filter(|v| {
                !self.tabs.iter().any(|t| {
                    t.view.as_ref().is_some_and(|view| {
                        t.conn == v["conn"].as_i64()
                            && Some(view.object.schema.as_str()) == v["schema"].as_str()
                            && Some(view.object.name.as_str()) == v["name"].as_str()
                            && Some(kind_code(view.object.kind)) == v["kind"].as_str()
                    })
                })
            })
            .collect();
        let before = self.tabs.len();
        self.restore_objects(&serde_json::Value::from(new).to_string());
        self.tabs.len() - before
    }

    /// Añade pestañas importadas sin cambiar la que se ve; las que ya están no
    /// se repiten. Devuelve cuántas se añadieron.
    pub fn import(&mut self, queries: Vec<(String, String, Option<i64>)>) -> usize {
        let mut seen: HashSet<(Option<i64>, String)> = self.tabs.iter().map(|t| (t.conn, t.sql.clone())).collect();
        let before = self.tabs.len();
        for (title, sql, conn) in queries {
            if seen.insert((conn, sql.clone())) {
                let title = crate::core::config::free_name(&title, |name| {
                    self.tabs.iter().any(|t| t.is_query_tab() && t.conn == conn && t.title == name)
                });
                self.next_id += 1;
                self.tabs.push(Tab::new(self.next_id, title, sql, conn));
            }
        }
        self.tabs.len() - before
    }

    pub fn restore(&mut self, saved: Vec<SavedTab>) {
        if saved.is_empty() {
            return;
        }
        self.active = saved.iter().position(|t| t.active).unwrap_or(0);
        self.tabs = saved
            .into_iter()
            .map(|t| {
                self.next_id += 1;
                Tab::new(self.next_id, t.title, t.sql, t.conn)
            })
            .collect();
        if let Some(t) = self.tabs.get(self.active) {
            if let Some(conn) = t.conn {
                self.resume.insert(conn, t.id);
                self.leave();
            }
        }
    }

    pub(super) fn current_conn(&self) -> Option<i64> {
        self.tabs.get(self.active)?.conn
    }

    pub fn text_and_selection(&self) -> Option<(String, (usize, usize))> {
        let t = self.tabs.get(self.active).filter(|t| t.is_query_tab())?;
        let length = t.sql.chars().count();
        let (a, b) = t.selection;
        Some((t.sql.clone(), (a.min(length), b.min(length))))
    }

    /// Selecciona y deja a la vista ese tramo de la consulta actual.
    pub fn select(&mut self, from: usize, to: usize) {
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.selection = (from, to);
            t.popup.show_selection(from, to);
        }
    }

    pub fn set_text(&mut self, text: String, selection: (usize, usize)) {
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.sql = text;
        }
        self.select(selection.0, selection.1);
    }

    /// Hay texto seleccionado: al ejecutar solo se envía eso.
    pub fn has_selection(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|t| {
            let (a, b) = t.selection;
            t.sql.chars().skip(a).take(b.saturating_sub(a)).any(|c| !c.is_whitespace())
        })
    }

    /// El texto seleccionado o, si no hay selección, todo.
    pub fn current_sql(&self) -> String {
        let Some(t) = self.tabs.get(self.active) else { return String::new() };
        let (a, b) = t.selection;
        let selected: String = t.sql.chars().skip(a).take(b.saturating_sub(a)).collect();
        if selected.trim().is_empty() { t.sql.clone() } else { selected }
    }
}

fn kind_code(kind: ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Table => "r",
        ObjectKind::View => "v",
        ObjectKind::MaterializedView => "m",
        ObjectKind::ForeignTable => "f",
        ObjectKind::Sequence => "S",
        ObjectKind::Function => "F",
        ObjectKind::Type => "T",
        ObjectKind::Index => "i",
        ObjectKind::Trigger => "G",
    }
}

/// Lo pedido desde los botones, que se atiende al terminar de dibujar.
#[derive(Default)]
struct Actions {
    run: bool,
    plan: Option<bool>,
    cancel: bool,
    export: bool,
    finish: Option<bool>,
    open: Option<(i64, Object)>,
    keep: bool,
}

/// Una línea por sentencia ejecutada.
fn summary(r: &ResultSet) -> String {
    if r.columns.is_empty() {
        match r.count {
            0 => tr("Sentencia ejecutada").to_string(),
            n => fill(tr("Filas afectadas: {}"), &[&n]),
        }
    } else if r.truncated() {
        fill(tr("Filas devueltas: {} (se muestran {})"), &[&r.count, &r.rows.len()])
    } else {
        fill(tr("Filas devueltas: {}"), &[&r.count])
    }
}

/// Resultados que se ven tras ejecutar. Solo cuentan los que traen filas; lo
/// demás queda en los mensajes. Con `keep` se suman a los anteriores.
fn collect(previous: Output, mut new: Vec<ResultSet>, keep: bool) -> Output {
    new.retain(|r| !r.columns.is_empty() && !r.rows.is_empty());
    let (mut all, shown, state) = match previous {
        Output::Results(all, shown, state) if keep => (all, shown, state),
        // Un plan no se borra por una sentencia que no muestra nada.
        other if keep && new.is_empty() => return other,
        _ => (Vec::new(), 0, Default::default()),
    };
    if new.is_empty() {
        return if all.is_empty() { Output::Empty } else { Output::Results(all, shown, state) };
    }
    let first = all.len();
    all.append(&mut new);
    // Tope para no acumular memoria sin fin.
    let excess = all.len().saturating_sub(MAX_KEPT).min(first);
    all.drain(..excess);
    Output::Results(all, first - excess, Default::default())
}

const MAX_KEPT: usize = 20;

impl App {
    fn connection_picker(&mut self, ui: &mut egui::Ui) {
        let open: Vec<(i64, String)> = self
            .profiles
            .iter()
            .filter(|p| self.session(p.id).is_some())
            .map(|p| (p.id, p.name.clone()))
            .collect();
        let Some(tab) = self.editor.tabs.get_mut(self.editor.active) else { return };
        let current = match tab.conn {
            Some(c) => open.iter().find(|o| o.0 == c).map_or_else(|| tr("conexión cerrada").into(), |o| o.1.clone()),
            None => tr("ninguna").into(),
        };
        ui.horizontal(|ui| {
            ui.label(tr("Ejecutar en"));
            ui.add_enabled_ui(!tab.running, |ui| {
                egui::ComboBox::from_id_salt("tab-conn").width(360.0).selected_text(current).show_ui(ui, |ui| {
                    for (id, name) in &open {
                        ui.selectable_value(&mut tab.conn, Some(*id), name);
                    }
                });
            });
        });
    }

    pub(super) fn execute(&mut self, statement: String) {
        let Some(conn) = self.editor.current_conn() else {
            self.status = tr("Primero conéctese a una base de datos").into();
            return;
        };
        let Some(base) = self.session(conn) else {
            self.status = tr("La conexión de esta pestaña está cerrada").into();
            return;
        };
        let Some(epoch) = self.links.get(&conn).map(|l| l.epoch) else { return };
        let Some(tab) = self.editor.tabs.get(self.editor.active) else { return };
        // Una sola ejecución a la vez por pestaña.
        if sql::statements(&statement).is_empty() || tab.running {
            return;
        }
        let existing = tab.session(Some(epoch));
        // Se lee el registro actual: los cambios valen sin reconectar.
        let profile = self.profile(conn);
        let manual = profile.is_some_and(|p| p.manual_commit);
        let max_rows = profile.map_or(3000, |p| if p.load_limit == 0 { usize::MAX } else { p.load_limit as usize });
        let tab = &mut self.editor.tabs[self.editor.active];
        tab.running = true;
        tab.pending |= manual;
        let id = tab.id;
        let mut entry = HistoryEntry {
            at: String::new(),
            connection: base.profile.name.clone(),
            database: base.profile.database.clone(),
            sql: statement.clone(),
            millis: 0,
            rows: 0,
            error: None,
        };
        if self.editing_row() {
            return;
        }
        self.status = tr("Ejecutando…").into();
        let start = Instant::now();
        let changes_objects = sql::statements(&statement).iter().any(|s| {
            let first = sql::tokens(s).into_iter().find(|t| !matches!(t.0, Kind::Space | Kind::Comment));
            first.is_some_and(|t| ["create", "alter", "drop"].iter().any(|k| t.1.eq_ignore_ascii_case(k)))
        });
        let task = async move {
            let session = match existing {
                Some(s) => s,
                None => match base.with_own_editor().await {
                    Ok(s) => s,
                    Err(e) => return (None, Err(e)),
                },
            };
            // Se envía siempre: si ya hay una transacción solo avisa, y así
            // ninguna ejecución queda en autocommit por un COMMIT escrito a mano.
            if manual {
                if let Err(e) = session.run("BEGIN", 0).await {
                    return (Some(session), Err(e));
                }
            }
            // Fuera los avisos anteriores, incluido el del BEGIN repetido.
            session.take_notices();
            let mut result = session.run(&statement, max_rows).await;
            if let Ok(sets) = &mut result {
                // Tipos y tabla de origen, para alinear y editar en la rejilla.
                let parts = sql::statements(&statement);
                if parts.len() == sets.len() {
                    for (set, part) in sets.iter_mut().zip(&parts).filter(|(s, _)| !s.columns.is_empty()) {
                        // Sin estos datos el resultado se muestra igual, sin edición.
                        set.meta = result::describe(&session, part)
                            .await
                            .ok()
                            .filter(|m| m.kinds.len() == set.columns.len())
                            .map(Arc::new);
                    }
                }
            }
            (Some(session), result)
        };
        self.spawn(task, move |app, (session, result)| {
            // Si la conexión se cerró mientras tanto, la sesión se descarta.
            let open = app.links.get(&conn).is_some_and(|l| l.epoch == epoch);
            let notices = session.as_ref().map(Session::take_notices).unwrap_or_default();
            if let (true, Some(session)) = (open, session) {
                if let Some(tab) = app.editor.tabs.iter_mut().find(|t| t.id == id) {
                    tab.own = Some((conn, epoch, session));
                }
            }
            if open && changes_objects {
                app.load_symbols(conn);
            }
            entry.millis = start.elapsed().as_millis() as i64;
            let mut lines = notices;
            let (results, failed) = match result {
                Ok(results) => {
                    entry.rows = results.iter().map(|r| r.count).sum::<u64>() as i64;
                    app.status = fill(tr("Correcto: {} filas en {} ms"), &[&entry.rows, &entry.millis]);
                    lines.extend(results.iter().map(summary));
                    lines.push(fill(tr("Tiempo total: {} ms"), &[&entry.millis]));
                    (results, false)
                }
                Err(e) => {
                    let text = format!("{e:#}");
                    app.status = tr("La consulta terminó con error").into();
                    entry.error = Some(text.clone());
                    lines.push(text);
                    (Vec::new(), true)
                }
            };
            // El historial se guarda aunque la pestaña ya no exista.
            let saved = app.store.add_history(&entry);
            app.report(saved);
            if let Some(tab) = app.editor.tabs.iter_mut().find(|t| t.id == id) {
                // Sin filas que mostrar se sigue en la consulta, junto al mensaje.
                tab.show_results = results.iter().any(|r| !r.columns.is_empty() && !r.rows.is_empty());
                let previous = std::mem::replace(&mut tab.output, Output::Empty);
                tab.output = collect(previous, results, app.keep_results);
                tab.running = false;
                (tab.messages, tab.failed) = (lines.join("\n"), failed);
            }
        });
    }

    pub(super) fn explain(&mut self, statement: String, run_it: bool) {
        let Some(conn) = self.editor.current_conn() else { return };
        let Some(mut session) = self.session(conn) else { return };
        if self.editing_row() {
            return;
        }
        let Some(tab) = self.editor.tabs.get_mut(self.editor.active).filter(|t| !t.running) else { return };
        tab.running = true;
        // Cada pestaña cancela solo su análisis.
        session.analysis = Default::default();
        tab.analysis = Some(session.clone());
        let id = tab.id;
        self.spawn(async move { analyze::explain(&session, &statement, run_it).await }, move |app, result| {
            let (output, message, failed) = match result {
                Ok(plan) => {
                    app.status = tr("Plan obtenido").into();
                    (Output::Plan(plan), tr("Plan obtenido").to_string(), false)
                }
                Err(e) => (Output::Empty, format!("{e:#}"), true),
            };
            if let Some(tab) = app.editor.tabs.iter_mut().find(|t| t.id == id) {
                tab.show_results = !failed;
                tab.analysis = None;
                (tab.running, tab.output, tab.messages, tab.failed) = (false, output, message, failed);
            }
        });
    }

    /// Una fila sin confirmar en la rejilla no se descarta sin querer.
    fn editing_row(&mut self) -> bool {
        let tab = self.editor.tabs.get(self.editor.active);
        let editing = tab.is_some_and(|t| matches!(&t.output, Output::Results(_, _, state) if state.edit.pending()));
        if editing {
            self.status = tr("Confirme o cancele la fila en edición antes de ejecutar otra consulta").into();
        }
        editing
    }

    /// Guarda en la sesión de la pestaña lo editado en la rejilla.
    fn apply_edit(&mut self, change: Edit) {
        let index = self.editor.active;
        let Some(conn) = self.editor.current_conn() else { return };
        let manual = self.profile(conn).is_some_and(|p| p.manual_commit);
        let session = self.tab_session();
        let Some(tab) = self.editor.tabs.get_mut(index) else { return };
        let id = tab.id;
        let Output::Results(results, shown, state) = &mut tab.output else { return };
        let Some(r) = results.get_mut(*shown) else { return };
        let meta = r.meta.clone();
        let source = meta.as_ref().and_then(|m| m.source.as_ref());
        let prepared = match (session, source) {
            (Some(session), Some(source)) => result::statement(source, &r.rows, &change).map(|sql| (session, sql)),
            _ => Err(anyhow::anyhow!(tr("La conexión se cerró; vuelva a ejecutar la consulta"))),
        };
        let (session, sql) = match prepared {
            Ok(p) => p,
            Err(e) => {
                let _ = state.finish(r, change, Err(e));
                return;
            }
        };
        let writes = !matches!(change, Edit::Reload(_));
        tab.running = true;
        tab.pending |= manual && writes;
        let entry = HistoryEntry {
            at: String::new(),
            connection: session.profile.name.clone(),
            database: session.profile.database.clone(),
            sql: sql.clone(),
            millis: 0,
            rows: 0,
            error: None,
        };
        let task = async move {
            if manual && writes {
                session.run("BEGIN", 0).await?;
            }
            let outcome = result::apply(&session, &sql).await;
            session.take_notices();
            outcome
        };
        self.spawn(task, move |app, outcome| {
            if writes {
                let error = outcome.as_ref().err().map(|e| format!("{e:#}"));
                let rows = i64::from(error.is_none());
                let saved = app.store.add_history(&HistoryEntry { rows, error, ..entry });
                app.report(saved);
            }
            let Some(tab) = app.editor.tabs.iter_mut().find(|t| t.id == id) else { return };
            tab.running = false;
            let Output::Results(results, shown, state) = &mut tab.output else { return };
            let Some(r) = results.get_mut(*shown) else { return };
            let message = state.finish(r, change, outcome);
            tab.failed = message.is_err();
            tab.messages = message.unwrap_or_else(|e| e);
            app.status = tab.messages.lines().next().unwrap_or_default().to_string();
        });
    }

    /// Sesión propia de la pestaña actual, si ya tiene.
    fn tab_session(&self) -> Option<Session> {
        let tab = self.editor.tabs.get(self.editor.active)?;
        tab.session(tab.conn.and_then(|c| self.links.get(&c)).map(|l| l.epoch))
    }

    fn cancel(&mut self) {
        let analysis = self.editor.tabs.get(self.editor.active).and_then(|t| t.analysis.clone());
        if let Some(session) = analysis {
            self.spawn(async move { session.cancel_analysis().await }, |app, result| {
                app.report(result);
            });
            return;
        }
        let Some(session) = self.tab_session() else { return };
        self.spawn(async move { session.cancel().await }, |app, result| {
            app.report(result);
        });
    }

    /// Confirma o revierte la transacción de la pestaña actual.
    fn finish_transaction(&mut self, commit: bool) {
        let Some(session) = self.tab_session() else { return };
        let Some(tab) = self.editor.tabs.get_mut(self.editor.active).filter(|t| !t.running) else { return };
        tab.running = true;
        let id = tab.id;
        let task = async move {
            if commit {
                session.commit().await
            } else {
                session.run("ROLLBACK", 0).await.map(drop)
            }
        };
        self.spawn(task, move |app, result| {
            let error = result.as_ref().err().map(|e| format!("{e:#}"));
            let done = app.report(result).is_some();
            if done {
                app.status = if commit { tr("Transacción confirmada") } else { tr("Transacción revertida") }.into();
            }
            if let Some(tab) = app.editor.tabs.iter_mut().find(|t| t.id == id) {
                tab.running = false;
                tab.pending &= !done;
                tab.failed = error.is_some();
                let ok = if commit { tr("Transacción confirmada") } else { tr("Transacción revertida") };
                tab.messages = error.unwrap_or_else(|| ok.to_string());
            }
        });
    }

    pub(super) fn editor_ui(&mut self, ctx: &egui::Context) {
        if self.editor.active_panel().is_some() {
            self.query_shortcuts(ctx);
            if let Some(tab) = self.editor.active_panel() {
                self.panel_ui(ctx, tab);
                return;
            }
        }
        // La ficha de un objeto atiende sus propias teclas (F9 compila).
        if self.editor.active_view().is_some() {
            self.query_shortcuts(ctx);
            self.editor.remember();
            if self.editor.active_view().is_some() {
                self.object_ui(ctx);
                return;
            }
        }
        if self.editor.idle() {
            self.query_shortcuts(ctx);
            if self.editor.idle() {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let hint = tr("Doble clic en la base o «Nueva consulta» para volver a abrirla.");
                    icons::empty_state(ui, Glyph::Query, tr("Ventana cerrada"), hint);
                });
                return;
            }
        }
        let mut actions = Actions {
            keep: self.keep_results,
            run: ctx.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::F9)
                    || i.consume_key(Modifiers::COMMAND, Key::Enter)
                    || i.consume_key(Modifiers::NONE, Key::F5)
            }),
            ..Default::default()
        };
        self.query_shortcuts(ctx);
        self.editor.remember();
        // Una pestaña sin conexión toma la activa; después solo cambia a mano.
        if let Some(tab) = self.editor.tabs.get_mut(self.editor.active) {
            tab.conn = tab.conn.or(self.active);
        }
        let mut in_tab = self.results_in_tab;
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::D)) {
            in_tab = !in_tab;
        }
        if in_tab {
            egui::TopBottomPanel::bottom("messages").resizable(true).default_height(64.0).min_height(36.0).show(ctx, |ui| self.messages_ui(ui));
            egui::TopBottomPanel::bottom("query-tabs").show(ctx, |ui| self.query_tabs_ui(ui));
            egui::TopBottomPanel::top("query-views").show(ctx, |ui| {
                let Some(tab) = self.editor.tabs.get_mut(self.editor.active) else { return };
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut tab.show_results, false, tr("Consulta"));
                    ui.selectable_value(&mut tab.show_results, true, tr("Resultados"));
                    if tab.show_results && tab.running {
                        ui.spinner();
                        actions.cancel |= icons::button(ui, Glyph::Stop, tr("Cancelar")).clicked();
                    }
                    ui.separator();
                    ui.checkbox(&mut in_tab, tr("Resultados en pestaña")).on_hover_text("⌘/Ctrl+D");
                });
            });
            if self.editor.tabs.get(self.editor.active).is_some_and(|t| t.show_results) {
                egui::CentralPanel::default().show(ctx, |ui| self.results_ui(ui));
            } else {
                egui::CentralPanel::default().show(ctx, |ui| self.query_ui(ui, &mut in_tab, &mut actions));
            }
        } else if self.editor.tabs.get(self.editor.active).is_none_or(|t| matches!(t.output, Output::Empty)) {
            // Sin resultados no se reserva sitio para ellos.
            egui::TopBottomPanel::bottom("messages").resizable(true).default_height(64.0).min_height(36.0).show(ctx, |ui| self.messages_ui(ui));
            egui::TopBottomPanel::bottom("query-tabs").show(ctx, |ui| self.query_tabs_ui(ui));
            egui::CentralPanel::default().show(ctx, |ui| self.query_ui(ui, &mut in_tab, &mut actions));
        } else {
            egui::TopBottomPanel::top("editor").resizable(true).default_height(300.0).min_height(120.0).show(ctx, |ui| {
                egui::TopBottomPanel::bottom("messages").resizable(true).default_height(64.0).min_height(36.0).show_inside(ui, |ui| self.messages_ui(ui));
                egui::TopBottomPanel::bottom("query-tabs").show_inside(ui, |ui| self.query_tabs_ui(ui));
                self.query_ui(ui, &mut in_tab, &mut actions);
            });
            egui::CentralPanel::default().show(ctx, |ui| self.results_ui(ui));
        }
        if actions.keep != self.keep_results {
            self.keep_results = actions.keep;
            let saved = self.store.set_setting("keep_results", if actions.keep { "1" } else { "0" });
            self.report(saved);
        }
        if in_tab != self.results_in_tab {
            self.results_in_tab = in_tab;
            let saved = self.store.set_setting("results_in_tab", if in_tab { "1" } else { "0" });
            self.report(saved);
        }
        if let Some((conn, object)) = actions.open {
            self.open_object(conn, object);
        }
        if actions.run {
            self.launch(Pending::Run);
        }
        if let Some(run_it) = actions.plan {
            self.launch(Pending::Plan(run_it));
        }
        if actions.cancel {
            self.cancel();
        }
        if let Some(commit) = actions.finish {
            self.finish_transaction(commit);
        }
        if actions.export {
            self.launch(Pending::Export);
        }
    }

    /// Conexión, botones y cuadro de SQL.
    fn query_ui(&mut self, ui: &mut egui::Ui, in_tab: &mut bool, actions: &mut Actions) {
            let conn = self.editor.current_conn();
            let busy = self.editor.tabs.get(self.editor.active).is_some_and(|t| t.running);
            let ready = conn.is_some_and(|c| self.session(c).is_some()) && !busy;
            self.connection_picker(ui);
            ui.horizontal_wrapped(|ui| {
                let selected = self.editor.has_selection();
                let label = if selected { tr("Ejecutar selección") } else { tr("Ejecutar") };
                actions.run |= icons::enabled(ui, ready, Glyph::Play, label).on_hover_text(tr("F9 (también ⌘/Ctrl+Enter o F5)")).clicked();
                if icons::enabled(ui, busy, Glyph::Stop, tr("Cancelar")).clicked() {
                    actions.cancel = true;
                }
                if ui.add_enabled(ready, egui::Button::new("Plan")).on_hover_text(tr("EXPLAIN sin ejecutar")).clicked() {
                    actions.plan = Some(false);
                }
                if ui
                    .add_enabled(ready, egui::Button::new(tr("Analizar")))
                    .on_hover_text(tr("EXPLAIN ANALYZE: ejecuta la sentencia y revierte la transacción (las secuencias sí avanzan)"))
                    .clicked()
                {
                    actions.plan = Some(true);
                }
                actions.export |= ui.add_enabled(ready, egui::Button::new(tr("Exportar todo…"))).clicked();
                // En modo pestaña el botón ya está arriba, junto a «Resultados».
                if !*in_tab {
                    ui.checkbox(in_tab, tr("Resultados en pestaña")).on_hover_text("⌘/Ctrl+D");
                }
                ui.toggle_value(&mut actions.keep, tr("Conservar resultados"))
                    .on_hover_text(tr("Desactivado: solo se ve el resultado de la última ejecución.\nActivado: se van sumando los de todas."));
                if ui.button(tr("Formatear")).on_hover_text(tr("⇧⌘/Ctrl+F. La selección o toda la consulta")).clicked() {
                    self.format_current();
                }
                if ui.button(tr("Buscar")).on_hover_text(tr("Buscar y reemplazar (⌘/Ctrl+F)")).clicked() {
                    self.toggle_find();
                }
                if ui.button(tr("Favoritas…")).clicked() {
                    self.open_favorites();
                }
                if ui.button(tr("Plantillas…")).on_hover_text(tr("Combinaciones que se expanden con un espacio")).clicked() {
                    self.open_templates();
                }
                if let Some(p) = conn.and_then(|c| self.profile(c)) {
                    let rows = if p.load_limit == 0 { "todas".to_string() } else { p.load_limit.to_string() };
                    ui.weak(fill(tr("Máx. filas: {}"), &[&rows])).on_hover_text(tr("Se cambia en Editar registro > Datos"));
                }
            });
            let manual = conn.and_then(|c| self.profile(c)).is_some_and(|p| p.manual_commit);
            let pending = self.editor.tabs.get(self.editor.active).is_some_and(|t| t.pending);
            if manual || pending {
                ui.horizontal(|ui| {
                    if icons::enabled(ui, ready && pending, Glyph::Check, tr("Confirmar")).clicked() {
                        actions.finish = Some(true);
                    }
                    if icons::enabled(ui, ready && pending, Glyph::Undo, tr("Revertir")).clicked() {
                        actions.finish = Some(false);
                    }
                    if pending {
                        ui.colored_label(ui.visuals().warn_fg_color, tr("Transacción sin confirmar en esta pestaña"));
                    } else {
                        ui.weak(tr("Modo transacción"));
                    }
                });
            }
            let symbols = conn.and_then(|c| self.links.get(&c)).map(|l| l.symbols.clone()).unwrap_or_default();
            self.find_ui(ui);
            let (templates, store) = (&self.templates, &self.store);
            let Some(tab) = self.editor.tabs.get_mut(self.editor.active) else { return };
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let found = code::show(ui, tab.id, &mut tab.sql, &mut tab.selection, &mut tab.popup, &symbols, templates, &|| store.now());
                actions.open = conn.zip(found);
            });
    }

    /// Filas, avisos y errores de la última ejecución.
    fn messages_ui(&self, ui: &mut egui::Ui) {
        let tab = self.editor.tabs.get(self.editor.active);
        egui::ScrollArea::vertical().id_salt(tab.map(|t| t.id)).auto_shrink(false).show(ui, |ui| {
            let Some(tab) = tab else { return };
            if tab.running {
                ui.weak(tr("Ejecutando…"));
            } else if tab.failed {
                ui.colored_label(ui.visuals().error_fg_color, &tab.messages);
            } else {
                ui.label(&tab.messages);
            }
        });
    }

    fn results_ui(&mut self, ui: &mut egui::Ui) {
            let mut change = None;
            let Some(tab) = self.editor.tabs.get_mut(self.editor.active) else {
                icons::empty_state(ui, Glyph::Query, tr("No hay ninguna consulta abierta"), tr("Cree una con «Nueva consulta» o ⌘N."));
                return;
            };
            match &mut tab.output {
                Output::Empty => {
                    let hint = tr("F9 ejecuta la consulta, o solo lo que tenga seleccionado.");
                    icons::empty_state(ui, Glyph::Play, tr("Aún no hay resultados"), hint);
                }
                Output::Plan(lines) => {
                    egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                        for line in lines {
                            ui.monospace(format!("{}{}", "    ".repeat(line.depth), line.text));
                            for w in &line.warnings {
                                let w = format!("{}⚠ {w}", "    ".repeat(line.depth + 1));
                                ui.colored_label(ui.visuals().warn_fg_color, w);
                            }
                        }
                    });
                }
                Output::Results(results, shown, state) => {
                    if self.keep_results && ui.small_button(tr("Limpiar resultados")).clicked() {
                        tab.output = Output::Empty;
                        return;
                    }
                    state.can_edit = true;
                    if let Some(message) = grid::show(ui, tab.id, results, shown, state) {
                        self.status = message;
                    }
                    change = state.edit.take_request();
                }
            }
            if let Some(change) = change {
                self.apply_edit(change);
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_close_on_disconnect_and_come_back() {
        let object = || Object { schema: "s".into(), name: "t".into(), kind: ObjectKind::View, oid: 7, flavor: Default::default() };
        let mut e = Editor::default();
        e.connected(1);
        e.connected(2);
        e.show_queries(Some(1));
        e.tabs[e.active].sql = "select 1".into();
        let card = e.object_tab(1, object());
        e.close_sessions(1);
        assert!(e.object_windows().is_empty());
        assert_eq!(e.query_windows(), [Some(2)]);
        assert_eq!(e.current_conn(), Some(2));
        e.connected(1);
        assert_eq!((e.object_windows().len(), e.active_view().map(|v| v.0)), (1, Some(card)));
        assert!(e.queries(Some(1)).len() == 1 && e.query_windows().contains(&Some(1)));

        // Otra ejecución: todo cerrado hasta conectar, y se vuelve a la ficha.
        let mut again = Editor::default();
        again.restore(e.snapshot());
        again.restore_objects(&e.objects_json());
        again.park();
        assert!(again.tabs.get(again.active).is_some_and(|t| again.visible(t)));
        assert!(again.object_windows().is_empty() && again.current_conn().is_none());
        again.connected(1);
        assert_eq!(again.active_view().map(|v| v.2.object.oid), Some(7));
        again.close_sessions(1);
        assert!(again.current_conn().is_none() && again.query_windows().is_empty());
    }

    #[test]
    fn query_windows_can_be_closed_and_reopened() {
        let mut e = Editor::default();
        e.connected(1);
        e.connected(2);
        e.tabs[e.active].sql = "select 2".into();
        e.close_queries(2);
        assert_eq!((e.query_windows(), e.current_conn()), (vec![Some(1)], Some(1)));
        e.close_queries(1);
        assert!(e.query_windows().is_empty() && e.idle());
        e.show_queries(Some(2));
        assert_eq!((e.query_windows(), e.text_and_selection().map(|t| t.0)), (vec![Some(2)], Some("select 2".to_string())));
        e.open("suelta".into(), "select 3".into(), None);
        assert_eq!((e.adopt_orphans(2), e.adopt_orphans(2)), (1, 0));
        e.close_queries(2);
        e.close_sessions(2);
        e.connected(2);
        assert!(e.query_windows().contains(&Some(2)));
    }

    #[test]
    fn only_rows_are_shown_and_history_is_optional() {
        let rows = |n: usize| ResultSet { columns: vec!["a".into()], rows: vec![vec![None]; n], count: n as u64, meta: None };
        let count = |o: &Output| match o {
            Output::Results(all, shown, _) => (all.len(), *shown),
            _ => (0, 0),
        };
        let update = ResultSet { count: 3, ..Default::default() };
        let first = collect(Output::Empty, vec![update.clone(), rows(0), rows(1)], false);
        assert_eq!(count(&first), (1, 0));
        assert_eq!(count(&collect(first, vec![update.clone()], false)), (0, 0));
        let kept = collect(collect(Output::Empty, vec![rows(1)], true), vec![rows(2)], true);
        assert_eq!(count(&kept), (2, 1));
        let kept = collect(kept, vec![update], true);
        assert_eq!(count(&kept), (2, 1));
        let full = (0..30).fold(kept, |o, _| collect(o, vec![rows(1)], true));
        assert_eq!(count(&full), (MAX_KEPT, MAX_KEPT - 1));
    }

    #[test]
    fn admin_windows_return_to_where_they_were_opened() {
        let mut e = Editor::default();
        e.show_queries(Some(1));
        e.new_query(Some(1));
        e.connected(1);
        let second = e.queries(Some(1))[1].0;
        e.activate(second);
        let server = (String::new(), "h".to_string(), 5432);
        let users = e.add_panel("usuarios".into(), Panel::Users(Box::new(Users::new(server))));
        assert_eq!((e.active_panel(), e.current_query(), e.current_window()), (Some(users), None, None));
        // No cuenta como consulta ni se guarda como tal.
        assert_eq!((e.queries(None).len(), e.snapshot().len()), (0, 2));
        e.open("x".into(), "SELECT 1".into(), None);
        assert_eq!(e.panel_windows(), [(users, "usuarios".to_string(), Glyph::Users)]);
        e.activate(users);
        e.close(users);
        assert!(e.panel_windows().is_empty());
    }

    #[test]
    fn queries_are_numbered_and_kept_per_connection() {
        let titles = |e: &Editor, c| e.queries(c).into_iter().map(|t| t.1).collect::<Vec<_>>();
        let mut e = Editor::default();
        e.show_queries(Some(1));
        assert_eq!(titles(&e, Some(1)), ["1"]);
        e.new_query(Some(1));
        e.new_query(Some(1));
        e.new_query(Some(2));
        assert_eq!((titles(&e, Some(1)), titles(&e, Some(2))), (vec!["1".into(), "2".into(), "3".to_string()], vec!["1".to_string()]));

        // Al volver a una ventana se ve la consulta que se dejó.
        let second = e.queries(Some(1))[1].0;
        e.activate(second);
        e.remember();
        e.show_queries(Some(2));
        e.show_queries(Some(1));
        assert_eq!(e.current_query(), Some(second));

        e.start_rename(second);
        if let Some(r) = &mut e.renaming {
            r.1 = " ventas ".into();
        }
        e.finish_rename(true);
        assert_eq!(titles(&e, Some(1)), ["1", "ventas", "3"]);

        e.delete(&[second]);
        assert_eq!(titles(&e, Some(1)), ["1", "3"]);
        e.new_query(Some(1));
        assert_eq!(titles(&e, Some(1)), ["1", "3", "4"]);
        let all: Vec<u64> = e.queries(Some(1)).iter().map(|t| t.0).collect();
        assert!(!e.has_text(&all));
        e.delete(&all);
        assert_eq!((titles(&e, Some(1)), titles(&e, Some(2))), (vec!["1".to_string()], vec!["1".to_string()]));
    }
}
