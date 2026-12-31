//! Ficha de un objeto: ocupa una pestaña con su estructura y sus acciones.
use crate::core::i18n::{fill, tr};
use super::{
    code,
    data_view::DataPage,
    routine::CodeEdit,
    sequence::SequenceForm,
    script::{After, Script},
    App,
};
use crate::core::{
    catalog::{self, Details, Object, ObjectKind, SelectSpec, Template},
    db::describe,
    sql,
};
use eframe::egui::{self, Color32};
use egui_extras::{Column, TableBuilder};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Section {
    #[default]
    Fields,
    ForeignKeys,
    Constraints,
    Indexes,
    Triggers,
    Data,
    Dependencies,
    Ddl,
    Code,
    Sequence,
}

pub struct ObjectView {
    pub object: Object,
    pub details: Option<Arc<Details>>,
    pub section: Section,
    /// Identifica la última lectura pedida.
    pub request: u64,
    pub error: String,
    pub data: DataPage,
    pub code: Box<CodeEdit>,
    pub sequence: Box<SequenceForm>,
}

impl ObjectView {
    pub fn new(object: Object) -> Self {
        // Sin columnas que mostrar, se abre directamente el SQL.
        let section = match object.kind {
            ObjectKind::Function => Section::Code,
            ObjectKind::Sequence => Section::Sequence,
            kind if kind.has_rows() => Section::Fields,
            _ => Section::Ddl,
        };
        Self { object, details: None, section, request: 0, error: String::new(), data: Default::default(), code: Default::default(), sequence: Default::default() }
    }

    pub fn title(&self) -> String {
        self.object.name.split('(').next().unwrap_or(&self.object.name).to_string()
    }
}

impl App {
    /// Abre la ficha del objeto, o pasa a su pestaña si ya estaba abierta.
    pub(super) fn open_object(&mut self, conn: i64, object: Object) {
        self.active = Some(conn);
        let tab = self.editor.object_tab(conn, object);
        self.load_object(tab);
    }

    pub(super) fn load_object(&mut self, tab: u64) {
        self.next_epoch += 1;
        let request = self.next_epoch;
        let Some((conn, view)) = self.editor.view_mut(tab) else { return };
        view.request = request;
        let object = view.object.clone();
        let Some(session) = self.session(conn) else { return };
        self.spawn_for(
            conn,
            async move {
                // Sin search_path, pg_get_viewdef y similares califican los nombres.
                session.meta.batch_execute("SET search_path = pg_catalog").await.map_err(describe)?;
                catalog::details(&session.meta, object, session.version).await
            },
            move |app, result| {
                let Some((_, view)) = app.editor.view_mut(tab).filter(|v| v.1.request == request) else { return };
                match result {
                    Ok(d) => {
                        view.object = d.object.clone();
                        view.details = Some(Arc::new(d));
                        view.error.clear();
                    }
                    Err(e) => {
                        view.details = None;
                        view.error = format!("{e:#}");
                    }
                }
                app.editor.retitle(tab);
            },
        );
    }

    /// Vuelve a leer las fichas abiertas de una conexión.
    pub(super) fn reload_objects(&mut self, conn: i64) {
        for tab in self.editor.object_tabs(conn) {
            self.load_object(tab);
        }
    }

    pub(super) fn object_ui(&mut self, ctx: &egui::Context) {
        let Some((tab, conn, view)) = self.editor.active_view() else { return };
        let (object, details, mut section, error) =
            (view.object.clone(), view.details.clone(), view.section, view.error.clone());
        let row_limit = self.profile(conn).map_or(1000, |p| p.row_limit);
        let symbols = self.links.get(&conn).map(|l| l.symbols.clone()).unwrap_or_default();
        let (mut query, mut builder, mut load, mut export, mut reload) = (None, false, false, false, false);
        let (mut edit, mut design, mut grant, mut maintain, mut follow) = (false, false, false, None, None);
        let mut open = None;
        let mut copy = false;
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading(format!("{}.{}", object.schema, crate::core::engine::display_name(object.name.clone())));
            ui.weak(kind_name(object.kind));
            if !error.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &error);
            }
            let Some(d) = &details else {
                if error.is_empty() {
                    ui.spinner();
                }
                return;
            };
            ui.horizontal_wrapped(|ui| {
                if d.object.kind.has_rows() {
                    for (label, template) in [
                        ("SELECT", Template::Select),
                        ("INSERT", Template::Insert),
                        ("UPDATE", Template::Update),
                        ("DELETE", Template::Delete),
                    ] {
                        if ui.button(label).clicked() {
                            query = Some(match template {
                                Template::Select => d.select(&SelectSpec {
                                    limit: (row_limit > 0).then_some(row_limit),
                                    ..Default::default()
                                }),
                                other => d.template(other),
                            });
                        }
                    }
                    builder = ui.button(tr("Constructor…")).clicked();
                    load = ui.button(tr("Cargar datos…")).clicked();
                    export = ui.button(tr("Exportar…")).clicked();
                }
                if d.object.kind == ObjectKind::Table {
                    edit = ui.button(tr("Editar datos…")).clicked();
                    design = ui.button(tr("Modificar tabla…")).clicked();
                    copy = ui.button(tr("Copiar a…")).clicked();
                    ui.menu_button(tr("Mantenimiento"), |ui| {
                        let name = sql::qualified(&d.object.schema, &d.object.name);
                        for (label, command, warning) in [
                            (tr("Analizar estadísticas"), "ANALYZE", None),
                            (tr("Limpiar y analizar"), "VACUUM (ANALYZE)", None),
                            ("Compactar (VACUUM FULL)", "VACUUM (FULL, ANALYZE)", Some(tr("Bloquea la tabla mientras dura."))),
                            (tr("Reindexar"), "REINDEX TABLE", Some(tr("Bloquea las escrituras mientras dura."))),
                        ] {
                            if ui.button(label).clicked() {
                                maintain = Some((format!("{command} {name}"), warning));
                                ui.close_menu();
                            }
                        }
                    });
                }
                if d.object.kind.has_rows() {
                    grant = ui.button(tr("Permisos…")).clicked();
                }
                reload = ui.button(tr("Actualizar")).clicked();
            });
            ui.separator();

            let mut sections = Vec::new();
            if d.object.kind.has_rows() {
                sections.push((Section::Fields, fill(tr("Campos ({})"), &[&d.columns.len()])));
            }
            if d.object.kind == ObjectKind::Table {
                sections.push((Section::ForeignKeys, fill(tr("Claves foráneas ({})"), &[&d.foreign_keys.len()])));
                sections.push((Section::Constraints, fill(tr("Restricciones ({})"), &[&d.constraints.len()])));
            }
            if matches!(d.object.kind, ObjectKind::Table | ObjectKind::MaterializedView) {
                sections.push((Section::Indexes, fill(tr("Índices ({})"), &[&d.indexes.len()])));
            }
            if d.object.kind.has_rows() {
                sections.push((Section::Triggers, fill(tr("Disparadores ({})"), &[&d.triggers.len()])));
            }
            if d.object.kind.has_rows() {
                sections.push((Section::Data, tr("Datos").to_string()));
            }
            let total = d.dependencies.used_by.len() + d.dependencies.uses.len();
            if d.object.kind == ObjectKind::Function {
                sections.push((Section::Code, tr("Código").to_string()));
            }
            if d.object.kind == ObjectKind::Sequence {
                sections.push((Section::Sequence, tr("Secuencia").to_string()));
            }
            sections.push((Section::Dependencies, fill(tr("Dependencias ({})"), &[&total])));
            sections.push((Section::Ddl, "DDL".to_string()));
            ui.horizontal_wrapped(|ui| {
                for (value, label) in sections {
                    ui.selectable_value(&mut section, value, label);
                }
            });
            ui.separator();

            match section {
                Section::Fields => fields(ui, d),
                Section::ForeignKeys => foreign_keys(ui, d, &mut follow),
                Section::Constraints => definitions(ui, &d.constraints),
                Section::Indexes => indexes(ui, d),
                Section::Triggers => definitions(ui, &d.triggers),
                Section::Data => self.data_page_ui(ui, tab, conn, d),
                Section::Dependencies => dependencies(ui, d, &mut open),
                Section::Code => self.code_ui(ui, tab, conn, d),
                Section::Sequence => self.sequence_ui(ui, tab, conn, d),
                Section::Ddl => {
                    ui.horizontal(|ui| {
                        if ui.button(tr("Abrir en una consulta")).clicked() {
                            query = Some(d.ddl.clone());
                        }
                        if ui.button(tr("Copiar")).clicked() {
                            ui.ctx().copy_text(d.ddl.clone());
                        }
                    });
                    egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                        // Con los mismos colores que el editor de consultas.
                        let dark = ui.visuals().dark_mode;
                        let job = code::highlight(&d.ddl, &symbols, dark, f32::INFINITY, false);
                        ui.add(egui::Label::new(job).selectable(true));
                    });
                }
            }
        });
        if let Some((_, view)) = self.editor.view_mut(tab) {
            view.section = section;
        }
        if reload {
            self.load_object(tab);
        }
        let Some(d) = details else { return };
        if copy {
            self.open_copy_table(conn, d.object.schema.clone(), d.object.name.clone());
        }
        if let Some(target) = open {
            self.open_object(conn, target);
        }
        if let Some((schema, name)) = follow {
            let target = self.links.get(&conn).and_then(|l| l.symbols.table(&schema, &name).cloned());
            match target {
                Some(t) => self.open_object(conn, t),
                None => self.status = fill(tr("No se encontró {}.{}; actualice los objetos"), &[&schema, &name]),
            }
        }
        if let Some(q) = query {
            self.editor.open(d.object.name.clone(), q, Some(conn));
        }
        if builder {
            self.open_builder(conn, (*d).clone());
        }
        if load {
            self.open_load(conn, d.object.schema.clone(), d.object.name.clone());
        }
        if export {
            self.export_query(conn, d.select(&SelectSpec::default()));
        }
        if edit {
            self.open_data_editor(conn, &d);
        }
        if design {
            self.design_table(conn, &d);
        }
        if grant {
            self.open_grants(conn, d.object.schema.clone(), d.object.name.clone(), d.object.oid);
        }
        if let Some((statement, warning)) = maintain {
            let mut script = Script::new(conn, tr("Mantenimiento de la tabla"), vec![statement], After::Schema);
            script.transactional = false;
            script.warning = warning.map(str::to_string);
            self.review(script);
        }
    }
}

fn kind_name(kind: ObjectKind) -> &'static str {
    match kind {
        ObjectKind::Table => tr("Tabla"),
        ObjectKind::View => tr("Vista"),
        ObjectKind::MaterializedView => tr("Vista materializada"),
        ObjectKind::ForeignTable => tr("Tabla foránea"),
        ObjectKind::Sequence => tr("Secuencia"),
        ObjectKind::Function => tr("Función o procedimiento"),
        ObjectKind::Type => tr("Tipo o dominio"),
        ObjectKind::Index => tr("Índice"),
        ObjectKind::Trigger => tr("Disparador"),
    }
}

fn definitions(ui: &mut egui::Ui, list: &[(String, String)]) {
    if list.is_empty() {
        ui.weak(tr("No hay ninguno."));
    }
    egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
        for (name, definition) in list {
            ui.strong(name);
            ui.add(egui::Label::new(egui::RichText::new(definition).monospace()).selectable(true));
            ui.add_space(6.0);
        }
    });
}

fn dependencies(ui: &mut egui::Ui, d: &Details, open: &mut Option<Object>) {
    let name = format!("{}.{}", d.object.schema, d.object.name);
    if d.object.kind == ObjectKind::Function {
        ui.weak(tr("PostgreSQL no registra lo que se usa dentro del cuerpo de la mayoría de las funciones."));
    }
    ui.columns(2, |columns| {
        let sides = [
            (fill(tr("Objetos que dependen de {}"), &[&name]), &d.dependencies.used_by),
            (fill(tr("Objetos de los que depende {}"), &[&name]), &d.dependencies.uses),
        ];
        for (side, ((title, list), ui)) in sides.into_iter().zip(columns).enumerate() {
            ui.strong(title);
            if list.is_empty() {
                ui.weak(tr("No hay ninguno."));
            }
            egui::ScrollArea::both().id_salt(("depends", side)).auto_shrink(false).show(ui, |ui| {
                // La lista viene ordenada por esquema y tipo.
                for schema in list.chunk_by(|a, b| a.object.schema == b.object.schema) {
                    let title = &schema[0].object.schema;
                    egui::CollapsingHeader::new(title).id_salt((side, title)).default_open(true).show(ui, |ui| {
                        for group in schema.chunk_by(|a, b| a.object.kind == b.object.kind) {
                            let kind = group[0].object.kind;
                            egui::CollapsingHeader::new(format!("{} ({})", kind.label(), group.len()))
                                .id_salt((side, title, kind))
                                .default_open(true)
                                .show(ui, |ui| {
                                    for item in group {
                                        if ui.link(&item.object.name).clicked() {
                                            *open = Some(item.object.clone());
                                        }
                                        for via in &item.via {
                                            ui.indent(via, |ui| ui.weak(via));
                                        }
                                    }
                                });
                        }
                    });
                }
            });
        }
    });
}

enum Cell {
    Text(String),
    Check(bool),
    /// Texto que lleva a la tabla (esquema, nombre).
    Link(String, (String, String)),
}

/// Tabla de solo lectura; `widths` en el mismo orden que `titles`.
fn grid(ui: &mut egui::Ui, titles: &[&str], widths: &[f32], rows: &[Vec<Cell>]) -> Option<(String, String)> {
    let mut follow = None;
    if rows.is_empty() {
        ui.weak(tr("No hay ninguno."));
        return None;
    }
    egui::ScrollArea::horizontal().show(ui, |ui| {
        let mut table = TableBuilder::new(ui)
            .striped(true)
            .auto_shrink(false)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center));
        for &width in widths {
            table = table.column(Column::initial(width).at_least(40.0).resizable(true).clip(true));
        }
        table
            .header(22.0, |mut header| {
                for title in titles {
                    header.col(|ui| {
                        ui.strong(*title);
                    });
                }
            })
            .body(|body| {
                body.rows(22.0, rows.len(), |mut row| {
                    for cell in &rows[row.index()] {
                        row.col(|ui| match cell {
                            Cell::Text(value) => {
                                ui.add(egui::Label::new(value).truncate()).on_hover_text(value);
                            }
                            Cell::Check(value) => {
                                let mut on = *value;
                                ui.add_enabled(false, egui::Checkbox::without_text(&mut on));
                            }
                            Cell::Link(value, target) => {
                                if ui.link(value).clicked() {
                                    follow = Some(target.clone());
                                }
                            }
                        });
                    }
                });
            });
    });
    follow
}

fn check_time(deferrable: bool, initially_deferred: bool) -> String {
    match (deferrable, initially_deferred) {
        (false, _) => String::new(),
        (true, false) => tr("Inmediata").into(),
        (true, true) => tr("Al confirmar").into(),
    }
}

fn foreign_keys(ui: &mut egui::Ui, d: &Details, follow: &mut Option<(String, String)>) {
    let titles = [
        tr("Clave foránea"), tr("Campo"), tr("Tabla referida"), tr("Campo referido"), tr("Al actualizar"), tr("Al borrar"), tr("Diferible"),
        tr("Comprobación"), tr("Descripción"),
    ];
    let widths = [220.0, 140.0, 180.0, 140.0, 110.0, 110.0, 80.0, 110.0, 220.0];
    let rows: Vec<Vec<Cell>> = d
        .foreign_keys
        .iter()
        .map(|f| {
            vec![
                Cell::Text(f.name.clone()),
                Cell::Text(f.columns.join(", ")),
                Cell::Link(format!("{}.{}", f.ref_schema, f.ref_table), (f.ref_schema.clone(), f.ref_table.clone())),
                Cell::Text(f.ref_columns.join(", ")),
                Cell::Text(f.on_update.clone()),
                Cell::Text(f.on_delete.clone()),
                Cell::Check(f.deferrable),
                Cell::Text(check_time(f.deferrable, f.initially_deferred)),
                Cell::Text(f.comment.clone().unwrap_or_default()),
            ]
        })
        .collect();
    *follow = grid(ui, &titles, &widths, &rows);
}

fn indexes(ui: &mut egui::Ui, d: &Details) {
    let titles = [
        tr("Índice"), tr("Expresión"), tr("Campos"), tr("Tipo"), tr("Único"), tr("Clave primaria"), tr("Condición"), tr("Descripción"), tr("Diferible"),
        tr("Comprobación"),
    ];
    let widths = [220.0, 160.0, 180.0, 70.0, 60.0, 100.0, 180.0, 200.0, 70.0, 110.0];
    let rows: Vec<Vec<Cell>> = d
        .indexes
        .iter()
        .map(|i| {
            vec![
                Cell::Text(i.name.clone()),
                Cell::Text(i.expression.clone().unwrap_or_default()),
                Cell::Text(i.columns.join(", ")),
                Cell::Text(i.method.clone()),
                Cell::Check(i.unique),
                Cell::Check(i.primary),
                Cell::Text(i.predicate.clone().unwrap_or_default()),
                Cell::Text(i.comment.clone().unwrap_or_default()),
                Cell::Check(i.deferrable),
                Cell::Text(check_time(i.deferrable, i.initially_deferred)),
            ]
        })
        .collect();
    grid(ui, &titles, &widths, &rows);
    ui.add_space(6.0);
    ui.collapsing(tr("SQL de los índices"), |ui| {
        for i in &d.indexes {
            ui.add(egui::Label::new(egui::RichText::new(format!("{};", i.definition)).monospace()).selectable(true));
        }
    });
}

/// Llave para la clave primaria y rombo rojo para las foráneas.
fn markers(ui: &mut egui::Ui, primary: bool, foreign: bool) {
    if primary {
        ui.label("🔑");
    }
    if foreign {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
        let (c, r) = (rect.center(), 5.0);
        let points = vec![c + egui::vec2(0.0, -r), c + egui::vec2(r, 0.0), c + egui::vec2(0.0, r), c + egui::vec2(-r, 0.0)];
        ui.painter().add(egui::Shape::convex_polygon(points, Color32::from_rgb(210, 50, 50), egui::Stroke::NONE));
        response.on_hover_text(tr("Clave foránea"));
    }
}

fn fields(ui: &mut egui::Ui, d: &Details) {
    let text = |ui: &mut egui::Ui, value: &str| {
        ui.add(egui::Label::new(value).truncate()).on_hover_text(value);
    };
    egui::ScrollArea::horizontal().show(ui, |ui| {
        TableBuilder::new(ui)
            .striped(true)
            .auto_shrink(false)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::exact(44.0))
            .column(Column::initial(180.0).resizable(true).clip(true))
            .column(Column::initial(170.0).resizable(true).clip(true))
            .column(Column::initial(200.0).resizable(true).clip(true))
            .column(Column::exact(60.0))
            .column(Column::initial(240.0).resizable(true).clip(true))
            .column(Column::initial(240.0).resizable(true).clip(true))
            .header(22.0, |mut header| {
                for title in ["", tr("Campo"), tr("Tipo"), tr("Clave"), tr("No nulo"), tr("Por defecto"), tr("Descripción")] {
                    header.col(|ui| {
                        ui.strong(title);
                    });
                }
            })
            .body(|body| {
                body.rows(22.0, d.columns.len(), |mut row| {
                    let c = &d.columns[row.index()];
                    let foreign: Vec<_> = d.foreign_keys.iter().filter(|f| f.columns.contains(&c.name)).collect();
                    let mut keys = Vec::new();
                    if c.primary_key {
                        keys.push(tr("Primaria"));
                    }
                    if !foreign.is_empty() {
                        keys.push(tr("Foránea"));
                    }
                    if let Some(unique) = c.unique {
                        keys.push(if unique { tr("Única") } else { tr("Única (compuesta)") });
                    }
                    row.col(|ui| markers(ui, c.primary_key, !foreign.is_empty()));
                    row.col(|ui| text(ui, &c.name));
                    row.col(|ui| text(ui, &c.data_type));
                    row.col(|ui| {
                        let targets: Vec<String> = foreign
                            .iter()
                            .map(|f| format!("{}.{} ({})", f.ref_schema, f.ref_table, f.ref_columns.join(", ")))
                            .collect();
                        let label = ui.add(egui::Label::new(keys.join(", ")).truncate());
                        if !targets.is_empty() {
                            label.on_hover_text(fill(tr("Referencia a {}"), &[&targets.join("; ")]));
                        }
                    });
                    row.col(|ui| {
                        let mut on = c.not_null;
                        ui.add_enabled(false, egui::Checkbox::without_text(&mut on));
                    });
                    row.col(|ui| {
                        let value = match (&c.default, c.identity, c.generated) {
                            (Some(v), _, true) => fill(tr("calculada: {}"), &[&v]),
                            (Some(v), _, _) => v.clone(),
                            (None, true, _) => "identidad".into(),
                            _ => String::new(),
                        };
                        text(ui, &value);
                    });
                    row.col(|ui| text(ui, c.comment.as_deref().unwrap_or("")));
                });
            });
    });
}
