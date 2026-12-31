//! Menú «Herramientas»: buscar en la base, comparar, ejecutar archivos, copiar
//! tablas, tamaños, extensiones y parámetros del servidor.
use crate::core::i18n::{fill, tr};
use super::{icons::{self, Glyph}, palette::Command};
use crate::core::store::address;
use super::{
    grid,
    script::{After, Script},
    App,
};
use crate::core::{
    catalog::{Object, ObjectKind},
    compare, db,
    db::ResultSet,
    migrate::{self, Progress},
    reports, sql,
};
use eframe::egui::{self, Key};
use std::sync::atomic::Ordering;
use std::sync::Arc;

struct Search {
    conn: i64,
    text: String,
    rows: Vec<Vec<Option<String>>>,
    busy: bool,
    message: String,
}

struct Report {
    conn: i64,
    kind: ReportKind,
    results: Vec<ResultSet>,
    shown: usize,
    grid: Box<grid::State>,
    filter: String,
    busy: bool,
    error: String,
}

#[derive(Clone, Copy, PartialEq)]
pub enum ReportKind {
    Sizes,
    Settings,
    Extensions,
}

#[derive(Default)]
struct Compare {
    source: Option<i64>,
    target: Option<i64>,
    changes: Vec<String>,
    script: String,
    busy: bool,
    message: String,
}

struct FileRun {
    conn: i64,
    file: String,
    statements: Vec<String>,
    atomic: bool,
    stop_on_error: bool,
    progress: Option<Arc<Progress>>,
    log: Vec<String>,
}

struct CopyTable {
    conn: i64,
    schema: String,
    name: String,
    target: Option<i64>,
    append: bool,
    busy: bool,
    message: String,
}

#[derive(Default)]
pub struct Extras {
    search: Option<Search>,
    report: Option<Report>,
    compare: Option<Compare>,
    file: Option<FileRun>,
    copy: Option<CopyTable>,
}

impl Extras {
    /// Las ventanas de una conexión se cierran con ella.
    pub fn close(&mut self, conn: i64) {
        if self.search.as_ref().is_some_and(|s| s.conn == conn) {
            self.search = None;
        }
        if self.report.as_ref().is_some_and(|r| r.conn == conn) {
            self.report = None;
        }
        if self.copy.as_ref().is_some_and(|c| c.conn == conn && !c.busy) {
            self.copy = None;
        }
        if self.file.as_ref().is_some_and(|f| f.conn == conn && f.progress.is_none()) {
            self.file = None;
        }
        if let Some(c) = &mut self.compare {
            if c.source == Some(conn) || c.target == Some(conn) {
                self.compare = None;
            }
        }
    }
}

impl App {
    fn open_connections(&self) -> Vec<(i64, String)> {
        self.profiles
            .iter()
            .filter(|p| self.session(p.id).is_some())
            .map(|p| (p.id, fill(tr("{} en {}"), &[&p.database, &address(&p.host, p.port)])))
            .collect()
    }

    pub(super) fn extras_menu(&mut self, ui: &mut egui::Ui) {
        let conn = self.active.filter(|&c| self.session(c).is_some());
        let mut chosen = None;
        let menu = ui.menu_button(icons::padded(tr("Herramientas")), |ui| {
            ui.set_min_width(260.0);
            let item = |ui: &mut egui::Ui, enabled: bool, text: &str| {
                let clicked = ui.add_enabled(enabled, egui::Button::new(text)).clicked();
                if clicked {
                    ui.close_menu();
                }
                clicked
            };
            use Command::{Compare, Diagram, Extensions, ScriptFile, SearchDatabase, ServerSettings, Sizes};
            for command in [SearchDatabase, Compare, ScriptFile, Diagram, Sizes, Extensions, ServerSettings] {
                if command == Diagram {
                    ui.separator();
                }
                if item(ui, conn.is_some(), command.label()) {
                    chosen = Some(command);
                }
            }
        });
        icons::decorate(ui, &menu.response, Glyph::Wrench);
        if let Some(command) = chosen {
            self.extra_command(command);
        }
    }

    /// Las órdenes del menú «Herramientas» sobre la base activa.
    pub(super) fn extra_command(&mut self, command: Command) {
        let Some(conn) = self.active.filter(|&c| self.session(c).is_some()) else { return };
        match command {
            Command::SearchDatabase => {
                self.extras.search =
                    Some(Search { conn, text: String::new(), rows: Vec::new(), busy: false, message: String::new() });
            }
            Command::Compare => self.extras.compare = Some(Compare { source: Some(conn), ..Default::default() }),
            Command::ScriptFile => self.pick_script(conn),
            Command::Diagram => self.open_diagram(conn, "public".into()),
            Command::Sizes => self.open_report(conn, ReportKind::Sizes),
            Command::Extensions => self.open_report(conn, ReportKind::Extensions),
            Command::ServerSettings => self.open_report(conn, ReportKind::Settings),
            _ => {}
        }
    }

    // Búsqueda en metadatos

    fn run_search(&mut self) {
        let Some(s) = &mut self.extras.search else { return };
        let (conn, text) = (s.conn, s.text.trim().to_string());
        if text.is_empty() || s.busy {
            return;
        }
        s.busy = true;
        let Some(session) = self.session(conn) else { return };
        self.spawn_for(
            conn,
            async move {
                let client = session.extra_connection().await?;
                db::run(&client, &reports::search(&text, session.version), 500).await
            },
            |app, result| {
                let Some(s) = &mut app.extras.search else { return };
                s.busy = false;
                match result {
                    Ok(mut sets) => {
                        s.rows = sets.pop().map_or_else(Vec::new, |r| r.rows);
                        s.message = fill(tr("{} resultados. Doble clic para abrir."), &[&s.rows.len()]);
                    }
                    Err(e) => (s.rows, s.message) = (Vec::new(), format!("{e:#}")),
                }
            },
        );
    }

    fn search_ui(&mut self, ctx: &egui::Context) {
        let Some(s) = &mut self.extras.search else { return };
        let (mut open, mut run, mut chosen) = (true, false, None);
        egui::Window::new(tr("Buscar en la base")).open(&mut open).default_size([620.0, 420.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                let field = egui::TextEdit::singleline(&mut s.text).hint_text(tr("Nombre o texto")).desired_width(320.0);
                run = ui.add(field).lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                run |= ui.add_enabled(!s.busy, egui::Button::new(tr("Buscar"))).clicked();
                if s.busy {
                    ui.spinner();
                }
            });
            ui.weak(tr("Nombres de objetos y columnas, comentarios, y el código de vistas y funciones."));
            ui.label(&s.message);
            egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                egui::Grid::new("found").num_columns(3).striped(true).show(ui, |ui| {
                    for row in &s.rows {
                        let cell = |i: usize| row.get(i).cloned().flatten().unwrap_or_default();
                        ui.label(cell(0));
                        let name = format!("{}.{}", cell(1), cell(2));
                        if ui.selectable_label(false, name).double_clicked() {
                            chosen = cell(4).parse().ok().map(|oid| Object {
                                schema: cell(1),
                                name: cell(2),
                                kind: ObjectKind::from_code(&cell(5)),
                                oid,
                                flavor: Default::default(),
                            });
                        }
                        ui.weak(cell(3));
                        ui.end_row();
                    }
                });
            });
        });
        let conn = s.conn;
        if run {
            self.run_search();
        }
        if let Some(object) = chosen {
            self.open_object(conn, object);
        }
        if !open {
            self.extras.search = None;
        }
    }

    // Tamaños, extensiones y parámetros

    fn open_report(&mut self, conn: i64, kind: ReportKind) {
        self.extras.report = Some(Report {
            conn,
            kind,
            results: Vec::new(),
            shown: 0,
            grid: Default::default(),
            filter: String::new(),
            busy: false,
            error: String::new(),
        });
        self.load_report();
    }

    pub(super) fn load_report(&mut self) {
        let Some(r) = &mut self.extras.report else { return };
        let (conn, kind) = (r.conn, r.kind);
        r.busy = true;
        r.error.clear();
        let Some(session) = self.session(conn) else { return };
        let query = match kind {
            ReportKind::Sizes => reports::SIZES,
            ReportKind::Settings => reports::SETTINGS,
            ReportKind::Extensions => reports::EXTENSIONS,
        };
        self.spawn_for(
            conn,
            async move {
                let client = session.extra_connection().await?;
                db::run(&client, query, usize::MAX).await
            },
            move |app, result| {
                let Some(r) = app.extras.report.as_mut().filter(|r| r.kind == kind) else { return };
                r.busy = false;
                (r.grid, r.shown) = (Default::default(), 0);
                match result {
                    Ok(sets) => r.results = sets,
                    Err(e) => r.error = format!("{e:#}"),
                }
            },
        );
    }

    fn report_ui(&mut self, ctx: &egui::Context) {
        let Some(r) = &mut self.extras.report else { return };
        let title = match r.kind {
            ReportKind::Sizes => tr("Tamaño de tablas e índices"),
            ReportKind::Settings => tr("Parámetros del servidor"),
            ReportKind::Extensions => tr("Extensiones"),
        };
        let (mut open, mut reload, mut change, mut message) = (true, false, None, None);
        egui::Window::new(title).id(egui::Id::new("report")).open(&mut open).default_size([760.0, 460.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                reload = ui.add_enabled(!r.busy, egui::Button::new(tr("Actualizar"))).clicked();
                if r.busy {
                    ui.spinner();
                }
            });
            if !r.error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &r.error);
            }
            if r.kind != ReportKind::Extensions {
                if !r.results.is_empty() {
                    message = grid::show(ui, u64::MAX, &r.results, &mut r.shown, &mut r.grid);
                }
                return;
            }
            ui.add(egui::TextEdit::singleline(&mut r.filter).hint_text(tr("Filtrar")).desired_width(240.0));
            let needle = r.filter.to_lowercase();
            egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                egui::Grid::new("extensions").num_columns(4).striped(true).show(ui, |ui| {
                    for row in r.results.first().map_or(&[][..], |s| &s.rows) {
                        let cell = |i: usize| row.get(i).cloned().flatten().unwrap_or_default();
                        if !format!("{} {}", cell(0), cell(3)).to_lowercase().contains(&needle) {
                            continue;
                        }
                        let installed = !cell(1).is_empty();
                        if ui.button(if installed { tr("Quitar") } else { tr("Instalar") }).clicked() {
                            change = Some((cell(0), installed));
                        }
                        ui.label(cell(0));
                        ui.label(if installed { fill(tr("instalada {}"), &[&cell(1)]) } else { cell(2) });
                        ui.weak(cell(3));
                        ui.end_row();
                    }
                });
            });
        });
        let conn = r.conn;
        if let Some(m) = message {
            self.status = m;
        }
        if reload {
            self.load_report();
        }
        if let Some((name, installed)) = change {
            let verb = if installed { "DROP" } else { "CREATE" };
            let statement = format!("{verb} EXTENSION {}", sql::ident(&name));
            self.review(Script::new(conn, tr("Extensiones"), vec![statement], After::Extensions));
        }
        if !open {
            self.extras.report = None;
        }
    }

    // Comparar bases

    fn run_compare(&mut self) {
        let Some(c) = &mut self.extras.compare else { return };
        let (Some(source), Some(target)) = (c.source, c.target) else { return };
        c.busy = true;
        c.message = tr("Leyendo la estructura de ambas bases…").into();
        let (Some(from), Some(to)) = (self.session(source), self.session(target)) else { return };
        self.spawn(
            async move {
                let a = compare::load(&from.extra_connection().await?, from.version).await?;
                let b = compare::load(&to.extra_connection().await?, to.version).await?;
                anyhow::Ok(compare::diff(&a, &b))
            },
            move |app, result| {
                let Some(c) = &mut app.extras.compare else { return };
                if (c.source, c.target) != (Some(source), Some(target)) {
                    return;
                }
                c.busy = false;
                match result {
                    Ok(d) => {
                        c.message = if d.changes.is_empty() {
                            tr("No se encontraron diferencias.").into()
                        } else {
                            fill(tr("{} diferencias"), &[&d.changes.len()])
                        };
                        (c.changes, c.script) = (d.changes, d.script);
                    }
                    Err(e) => c.message = format!("{e:#}"),
                }
            },
        );
    }

    fn compare_ui(&mut self, ctx: &egui::Context) {
        let open_list = self.open_connections();
        let Some(c) = &mut self.extras.compare else { return };
        let (mut open, mut run, mut script) = (true, false, false);
        egui::Window::new(tr("Comparar bases")).open(&mut open).default_size([640.0, 440.0]).show(ctx, |ui| {
            let pick = |ui: &mut egui::Ui, label: &str, value: &mut Option<i64>| {
                let text = open_list.iter().find(|o| Some(o.0) == *value).map_or(tr("elegir…"), |o| &o.1);
                let before = *value;
                egui::ComboBox::from_label(label).width(340.0).selected_text(text).show_ui(ui, |ui| {
                    for (id, name) in &open_list {
                        ui.selectable_value(value, Some(*id), name);
                    }
                });
                before != *value
            };
            let mut changed = pick(ui, tr("Modelo (como debe quedar)"), &mut c.source);
            changed |= pick(ui, tr("Destino (lo que se cambiaría)"), &mut c.target);
            if changed {
                c.changes.clear();
                c.script.clear();
                c.message.clear();
            }
            ui.horizontal(|ui| {
                let ready = !c.busy && c.source.is_some() && c.target.is_some() && c.source != c.target;
                run = ui.add_enabled(ready, egui::Button::new(tr("Comparar"))).clicked();
                script = ui
                    .add_enabled(!c.script.is_empty(), egui::Button::new(tr("Abrir script en el editor")))
                    .on_hover_text(tr("No se ejecuta solo: revíselo antes"))
                    .clicked();
                if c.busy {
                    ui.spinner();
                }
            });
            ui.weak(tr("Compara esquemas, tablas, columnas, restricciones, índices, secuencias, vistas y funciones."));
            ui.label(&c.message);
            egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                for change in &c.changes {
                    ui.label(change);
                }
            });
        });
        let target = c.target;
        let text = if script { c.script.clone() } else { String::new() };
        if run {
            self.run_compare();
        }
        if script {
            self.active = target;
            self.editor.open(tr("Comparación").into(), text, target);
        }
        if !open {
            self.extras.compare = None;
        }
    }

    // Archivo de script

    fn pick_script(&mut self, conn: i64) {
        if self.extras.file.as_ref().is_some_and(|f| f.progress.is_some()) {
            self.status = tr("Ya hay un script en ejecución").into();
            return;
        }
        let Some(path) = rfd::FileDialog::new().add_filter("SQL", &["sql", "txt"]).pick_file() else { return };
        let read = std::fs::read_to_string(&path)
            .map_err(anyhow::Error::from)
            .and_then(|text| migrate::script_statements(&text));
        let Some(statements) = self.report(read) else { return };
        self.extras.file = Some(FileRun {
            conn,
            file: path.display().to_string(),
            statements,
            atomic: true,
            stop_on_error: true,
            progress: None,
            log: Vec::new(),
        });
    }

    fn run_file(&mut self) {
        let Some(f) = &mut self.extras.file else { return };
        let conn = f.conn;
        let (statements, atomic, stop) = (f.statements.clone(), f.atomic, f.stop_on_error);
        let progress = Arc::new(Progress::default());
        f.progress = Some(progress.clone());
        f.log.clear();
        let Some(session) = self.session(conn) else { return };
        self.spawn(
            async move {
                let client = session.extra_connection().await?;
                migrate::run_statements(&client, &statements, atomic, stop, progress).await
            },
            move |app, result| {
                if let Some(f) = &mut app.extras.file {
                    f.progress = None;
                    match result {
                        Ok(r) => {
                            let end = if r.committed { "" } else { tr(". No se guardó ningún cambio") };
                            f.log = vec![fill(tr("Sentencias correctas: {}{}"), &[&r.done, &end])];
                            f.log.extend(r.errors);
                        }
                        Err(e) => f.log = vec![format!("{e:#}")],
                    }
                }
                app.load_schemas(conn);
            },
        );
    }

    fn file_ui(&mut self, ctx: &egui::Context) {
        let target = self.extras.file.as_ref().and_then(|f| self.profile(f.conn));
        let target = target.map_or_else(String::new, |p| fill(tr("{} en {}"), &[&p.database, &address(&p.host, p.port)]));
        let Some(f) = &mut self.extras.file else { return };
        let (mut open, mut run) = (true, false);
        egui::Window::new(tr("Ejecutar archivo de script")).open(&mut open).default_width(560.0).show(ctx, |ui| {
            ui.label(&f.file);
            ui.label(fill(tr("{} sentencias. Se ejecutarán en {}."), &[&f.statements.len(), &target]));
            let idle = f.progress.is_none();
            ui.add_enabled_ui(idle, |ui| {
                ui.checkbox(&mut f.atomic, tr("Todo o nada (una sola transacción)"));
                ui.add_enabled(!f.atomic, egui::Checkbox::new(&mut f.stop_on_error, tr("Detenerse en el primer error")));
            });
            ui.horizontal(|ui| {
                run = ui.add_enabled(idle && !f.statements.is_empty(), egui::Button::new(tr("Ejecutar"))).clicked();
                if let Some(p) = &f.progress {
                    let done = p.done.load(Ordering::Relaxed);
                    ui.spinner();
                    ui.label(fill(tr("{} de {}"), &[&done, &f.statements.len()]));
                    if ui.button(tr("Detener")).on_hover_text(tr("Al terminar la sentencia en curso")).clicked() {
                        p.stop.store(true, Ordering::Relaxed);
                    }
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                }
            });
            egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                for line in &f.log {
                    ui.label(line);
                }
            });
        });
        let busy = f.progress.is_some();
        if run {
            self.run_file();
        }
        // Mientras ejecuta no se cierra: se perdería el resultado.
        if !open && !busy {
            self.extras.file = None;
        }
    }

    // Copiar una tabla a otra conexión

    pub(super) fn open_copy_table(&mut self, conn: i64, schema: String, name: String) {
        if self.extras.copy.as_ref().is_some_and(|c| c.busy) {
            self.status = tr("Ya hay una copia en curso").into();
            return;
        }
        self.extras.copy =
            Some(CopyTable { conn, schema, name, target: None, append: false, busy: false, message: String::new() });
    }

    fn run_copy(&mut self) {
        let Some(c) = &mut self.extras.copy else { return };
        let (conn, Some(target)) = (c.conn, c.target) else { return };
        let (schema, name, append) = (c.schema.clone(), c.name.clone(), c.append);
        c.busy = true;
        c.message.clear();
        let (Some(from), Some(to)) = (self.session(conn), self.session(target)) else { return };
        self.spawn(
            async move { migrate::copy_table(&from, &to, &schema, &name, append).await },
            move |app, result| {
                if let Some(c) = &mut app.extras.copy {
                    c.busy = false;
                    c.message = match result {
                        Ok(m) => m,
                        Err(e) => fill(tr("No se copió nada: {}"), &[&format!("{:#}", e)]),
                    };
                }
                app.load_schemas(target);
            },
        );
    }

    fn copy_ui(&mut self, ctx: &egui::Context) {
        let open_list = self.open_connections();
        let Some(c) = &mut self.extras.copy else { return };
        let (mut open, mut run) = (true, false);
        egui::Window::new(tr("Copiar tabla a otra conexión")).open(&mut open).default_width(520.0).show(ctx, |ui| {
            ui.label(fill(tr("Tabla {}.{}"), &[&c.schema, &c.name]));
            let text = open_list.iter().find(|o| Some(o.0) == c.target).map_or(tr("elegir…"), |o| &o.1);
            egui::ComboBox::from_label(tr("Destino")).width(340.0).selected_text(text).show_ui(ui, |ui| {
                for (id, name) in open_list.iter().filter(|o| o.0 != c.conn) {
                    ui.selectable_value(&mut c.target, Some(*id), name);
                }
            });
            ui.checkbox(&mut c.append, tr("Añadir filas si la tabla ya existe"));
            ui.weak(tr("Copia columnas, claves, índices y filas. No copia claves foráneas, disparadores ni permisos."));
            ui.horizontal(|ui| {
                run = ui.add_enabled(!c.busy && c.target.is_some(), egui::Button::new(tr("Copiar"))).clicked();
                if c.busy {
                    ui.spinner();
                }
            });
            ui.label(&c.message);
        });
        let busy = c.busy;
        if run {
            self.run_copy();
        }
        if !open && !busy {
            self.extras.copy = None;
        }
    }

    pub(super) fn extras_ui(&mut self, ctx: &egui::Context) {
        self.search_ui(ctx);
        self.report_ui(ctx);
        self.compare_ui(ctx);
        self.file_ui(ctx);
        self.copy_ui(ctx);
    }
}
