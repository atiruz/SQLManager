use crate::core::i18n::{fill, tr};
use super::{colors, icons::Glyph};
use crate::core::store::address;
use super::{icons, App};
use crate::core::{
    catalog::{self, Flavor, Object, ObjectKind},
    symbols,
    store::{self, Profile, ServerKey},
};
use eframe::egui::{self, collapsing_header::CollapsingState};
use std::collections::HashMap;

#[derive(Default)]
pub struct Tree {
    search: Search,
    pub(super) selected: Option<i64>,
    /// Servidor que se muestra abierto al iniciar; `None` los abre todos.
    first_server: Option<ServerKey>,
}

impl Tree {
    /// Al iniciar: solo el último servidor usado queda abierto, con la última
    /// base a la que se conectó seleccionada y a la vista.
    pub(super) fn starting_at(last: Option<&Profile>) -> Self {
        let Some(p) = last else { return Self::default() };
        Self {
            search: Search { current: Some(Hit::Base(p.id)), jump: JUMP_FRAMES, ..Default::default() },
            selected: Some(p.id),
            first_server: Some(p.server_key()),
        }
    }
}

impl Tree {
    /// Abre el servidor de la base, la selecciona y la deja a la vista.
    pub(super) fn reveal_base(&mut self, id: i64) {
        self.selected = Some(id);
        self.search = Search { current: Some(Hit::Base(id)), jump: JUMP_FRAMES, ..Default::default() };
    }
}

/// Una fila del árbol que coincide con lo buscado.
#[derive(Clone, PartialEq)]
enum Hit {
    Server(ServerKey),
    Base(i64),
    /// (conexión, esquema, tipo, oid)
    Object(i64, String, ObjectKind, u32),
}

#[derive(Default)]
struct Search {
    text: String,
    current: Option<Hit>,
    /// Cuadros que faltan para dejar a la vista la coincidencia: las ramas
    /// se abren con animación y la fila tarda en aparecer.
    jump: u8,
}

const JUMP_FRAMES: u8 = 12;

impl Search {
    fn jumping_to(&self, test: impl Fn(&Hit) -> bool) -> Option<bool> {
        (self.jump > 0 && self.current.as_ref().is_some_and(test)).then_some(true)
    }

    /// Marca la fila si es la coincidencia actual y la trae a la vista.
    fn reveal(&mut self, ui: &egui::Ui, hit: &Hit, row: &egui::Response) {
        if self.jump == 0 || self.current.as_ref() != Some(hit) {
            return;
        }
        // Solo en vertical, para no desplazar el árbol hacia los lados.
        let target = egui::Rect::from_x_y_ranges(ui.clip_rect().x_range(), row.rect.y_range());
        ui.scroll_to_rect(target, Some(egui::Align::Center));
        self.jump -= 1;
        ui.ctx().request_repaint();
    }

    fn step(&mut self, hits: &[Hit], back: bool) {
        if hits.is_empty() {
            return;
        }
        let at = self.current.as_ref().and_then(|c| hits.iter().position(|h| h == c)).unwrap_or(0);
        let next = if back { at + hits.len() - 1 } else { at + 1 };
        self.current = Some(hits[next % hits.len()].clone());
        self.jump = JUMP_FRAMES;
    }
}

/// Bytes de `text` donde aparece `query`, sin distinguir mayúsculas.
fn find(text: &str, query: &str) -> Option<std::ops::Range<usize>> {
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    let query: Vec<char> = query.chars().map(lower).collect();
    if query.is_empty() {
        return None;
    }
    text.char_indices().find_map(|(start, _)| {
        let mut rest = text[start..].char_indices();
        let mut end = start;
        for &wanted in &query {
            let (i, c) = rest.next()?;
            if lower(c) != wanted {
                return None;
            }
            end = start + i + c.len_utf8();
        }
        Some(start..end)
    })
}

/// El texto con el tramo buscado resaltado.
fn marked(ui: &egui::Ui, text: &str, query: &str, strong: bool) -> egui::text::LayoutJob {
    let visuals = ui.visuals();
    let color = if strong { visuals.strong_text_color() } else { visuals.text_color() };
    let font = egui::TextStyle::Button.resolve(ui.style());
    let plain = egui::TextFormat { font_id: font, color, ..Default::default() };
    let mut mark = plain.clone();
    mark.background = egui::Color32::from_rgb(255, 213, 79);
    mark.color = egui::Color32::BLACK;
    let mut job = egui::text::LayoutJob::default();
    let Some(found) = find(text, query) else {
        job.append(text, 0.0, plain);
        return job;
    };
    job.append(&text[..found.start], 0.0, plain.clone());
    job.append(&text[found.clone()], 0.0, mark);
    job.append(&text[found.end..], 0.0, plain);
    job
}

/// Coloca el icono delante del título de una rama, que debe empezar con `GAP`.
fn icon_at(ui: &egui::Ui, header: &egui::Response) -> egui::Rect {
    let left = header.rect.left() + ui.spacing().indent;
    egui::Rect::from_center_size(
        egui::pos2(left + icons::SIZE / 2.0, header.rect.center().y),
        egui::Vec2::splat(icons::SIZE),
    )
}

/// Hueco que deja el título para el icono.
const GAP: &str = "     ";

/// Fila de un objeto: icono y nombre recortado al ancho disponible. El nombre
/// completo aparece al pasar el cursor solo si no cabe.
fn object_row(ui: &mut egui::Ui, o: &Object, query: &str, selected: bool) -> egui::Response {
    let padding = ui.spacing().button_padding;
    let width = ui.available_width();
    let lead = padding.x + icons::SIZE + 4.0;
    let mut job = marked(ui, &o.name, query, false);
    job.wrap = egui::text::TextWrapping::truncate_at_width((width - lead - padding.x).max(0.0));
    let galley = ui.fonts(|f| f.layout_job(job));
    let height = (galley.size().y + 2.0 * padding.y).max(ui.spacing().interact_size.y);
    let size = egui::vec2((lead + galley.size().x + padding.x).min(width), height);
    let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let style = ui.style().interact_selectable(&response, selected);
        if selected || response.hovered() {
            let fill = if selected { style.bg_fill } else { style.weak_bg_fill };
            ui.painter().rect_filled(rect, style.corner_radius, fill);
        }
        let icon = egui::Rect::from_center_size(
            egui::pos2(rect.left() + padding.x + icons::SIZE / 2.0, rect.center().y),
            egui::Vec2::splat(icons::SIZE),
        );
        icons::object(ui.painter(), icon, o.kind, o.flavor);
        let at = egui::pos2(rect.left() + lead, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley.clone(), style.text_color());
    }
    let note = match (o.kind, o.flavor) {
        (ObjectKind::Function, Flavor::Value) => Some(tr("Función que devuelve un valor")),
        (ObjectKind::Function, Flavor::Set) => Some(tr("Función que devuelve un conjunto (SETOF / TABLE)")),
        (ObjectKind::Function, Flavor::Procedure) => Some(tr("Procedimiento")),
        _ => None,
    };
    if galley.elided || note.is_some() {
        response = response.on_hover_ui(|ui| {
            if galley.elided {
                ui.label(&o.name);
            }
            if let Some(note) = note {
                ui.weak(note);
            }
        });
    }
    response
}

pub(super) fn visible_schemas<'a>(p: &'a Profile, objects: &'a Objects) -> impl Iterator<Item = &'a String> {
    let system = |s: &str| s == "pg_catalog" || s == "information_schema";
    objects.schemas.iter().filter(move |s| p.show_system || !system(s))
}

/// Objetos cargados de una conexión abierta.
#[derive(Default)]
pub struct Objects {
    schemas: Vec<String>,
    /// `None` mientras se están cargando.
    by_schema: HashMap<String, Option<Vec<Object>>>,
}

enum Action {
    Connect(i64),
    Disconnect(i64),
    Refresh(i64),
    Edit(Profile),
    Register(Profile),
    Activate(i64),
    Manage(ServerKey),
    Roles(ServerKey),
    Password(ServerKey),
    Color(String, Option<usize>),
    Load(i64, String),
    Details(i64, Object),
    Diagram(i64, String),
}

fn objects_ui(ui: &mut egui::Ui, p: &Profile, objects: &Objects, search: &mut Search, actions: &mut Vec<Action>) {
    let id = p.id;
    for schema in visible_schemas(p, objects) {
        let open = search.jumping_to(|h| matches!(h, Hit::Object(c, s, ..) if *c == id && s == schema));
        let header = egui::CollapsingHeader::new(format!("{GAP}{schema}")).id_salt(("schema", id, schema));
        // Al abrir una base, `public` aparece ya desplegado.
        let node = header.default_open(schema == "public").open(open).show(ui, |ui| {
            let Some(state) = objects.by_schema.get(schema) else {
                actions.push(Action::Load(id, schema.clone()));
                return;
            };
            let Some(list) = state else {
                ui.spinner();
                return;
            };
            for kind in ObjectKind::ALL {
                let found: Vec<&Object> = list.iter().filter(|o| o.kind == kind).collect();
                if found.is_empty() {
                    continue;
                }
                let open = search.jumping_to(
                    |h| matches!(h, Hit::Object(c, s, k, _) if *c == id && s == schema && *k == kind),
                );
                let node = egui::CollapsingHeader::new(format!("{GAP}{} ({})", kind.label(), found.len()))
                    .id_salt((id, schema, kind))
                    .open(open)
                    .show(ui, |ui| {
                        for o in found {
                            // Un clic solo marca; la ficha se abre con doble clic.
                            let key = egui::Id::new("tree-object");
                            let selected = ui.data(|d| d.get_temp(key)) == Some((id, o.kind, o.oid));
                            let hit = Hit::Object(id, schema.clone(), kind, o.oid);
                            let current = search.current.as_ref() == Some(&hit);
                            let r = object_row(ui, o, &search.text, selected || current);
                            search.reveal(ui, &hit, &r);
                            if r.clicked() {
                                ui.data_mut(|d| d.insert_temp(key, (id, o.kind, o.oid)));
                            }
                            if r.double_clicked() {
                                actions.push(Action::Details(id, o.clone()));
                            }
                        }
                    });
                let icon = icon_at(ui, &node.header_response);
                icons::object(ui.painter(), icon, kind, Flavor::Value);
            }
        });
        node.header_response.context_menu(|ui| {
            if ui.button(tr("Diagrama del esquema")).clicked() {
                actions.push(Action::Diagram(id, schema.clone()));
                ui.close_menu();
            }
        });
        let icon = icon_at(ui, &node.header_response);
        icons::schema(ui.painter(), icon);
    }
}

fn server_address((via, host, port): &ServerKey) -> String {
    let via = if via.is_empty() { String::new() } else { fill(tr(" vía {}"), &[&via]) };
    format!("{}{via}", address(host, *port))
}

/// Nombre del servidor tal como se muestra: alias, si tiene, y dirección.
pub(super) fn server_heading(key: &ServerKey, list: &[Profile]) -> String {
    match list.iter().find(|p| !p.host_alias.trim().is_empty()) {
        Some(p) => format!("{} ({})", p.host_alias.trim(), server_address(key)),
        None => server_address(key),
    }
}

impl App {
    /// Acciones sobre la base seleccionada en el árbol.
    fn connection_buttons(&mut self, ui: &mut egui::Ui) {
        let selected = self.tree.selected.and_then(|id| self.profile(id)).cloned();
        let id = selected.as_ref().map(|p| p.id);
        let linked = id.is_some_and(|id| self.links.contains_key(&id));
        let (mut connect, mut disconnect, mut edit, mut manage) = (false, false, false, false);
        ui.horizontal_wrapped(|ui| {
            let hint = tr("Seleccione una base de datos");
            let button = ui
                .add_enabled(id.is_some() && !linked, egui::Button::new(icons::padded(tr("Conectar"))))
                .on_disabled_hover_text(hint);
            icons::decorate(ui, &button, Glyph::Play);
            connect = button.clicked();
            let button = ui
                .add_enabled(linked, egui::Button::new(icons::padded(tr("Desconectar"))))
                .on_disabled_hover_text(hint);
            icons::decorate(ui, &button, Glyph::Stop);
            disconnect = button.clicked();
            let button = icons::enabled(ui, id.is_some(), Glyph::Pencil, tr("Editar"));
            edit = button.on_disabled_hover_text(hint).clicked();
            manage = ui
                .add_enabled(!self.profiles.is_empty(), egui::Button::new(tr("Administrar…")))
                .on_hover_text(tr("Registrar o quitar bases y servidores"))
                .clicked();
        });
        if let Some(id) = id {
            if connect {
                self.connect(id);
            }
            if disconnect {
                self.disconnect(id);
            }
        }
        if manage {
            self.open_manager(selected.as_ref().map(Profile::server_key));
        }
        if let Some(p) = selected.filter(|_| edit) {
            self.edit_connection(p);
        }
    }

    pub(super) fn load_schemas(&mut self, id: i64) {
        let Some(session) = self.session(id) else { return };
        if let Some(link) = self.links.get_mut(&id) {
            link.objects = Objects::default();
        }
        self.load_symbols(id);
        self.reload_objects(id);
        self.spawn_for(id, async move { catalog::schemas(&session.meta).await }, move |app, result| {
            if let Some(schemas) = app.report(result) {
                if let Some(link) = app.links.get_mut(&id) {
                    link.objects.schemas = schemas;
                }
            }
        });
    }

    pub(super) fn load_symbols(&mut self, id: i64) {
        let Some(session) = self.session(id) else { return };
        self.spawn_for(
            id,
            async move {
                // Conexión aparte: conserva el search_path con el que se ejecutan las consultas.
                let client = session.extra_connection().await?;
                symbols::load(&client, session.version).await
            },
            move |app, result| {
                if let Some(index) = app.report(result) {
                    if let Some(link) = app.links.get_mut(&id) {
                        link.symbols = std::sync::Arc::new(index);
                    }
                }
            },
        );
    }

    fn load_objects(&mut self, id: i64, schema: String) {
        let Some(session) = self.session(id) else { return };
        let Some(link) = self.links.get_mut(&id) else { return };
        link.objects.by_schema.insert(schema.clone(), None);
        let name = schema.clone();
        self.spawn_for(
            id,
            async move { catalog::objects(&session.meta, &name, session.version).await },
            move |app, result| {
                let list = app.report(result).unwrap_or_default();
                if let Some(link) = app.links.get_mut(&id) {
                    link.objects.by_schema.insert(schema, Some(list));
                }
            },
        );
    }

    /// Coincidencias en el orden en que aparecen en el árbol.
    fn hits(&self) -> Vec<Hit> {
        let query = self.tree.search.text.as_str();
        let mut hits = Vec::new();
        if query.is_empty() {
            return hits;
        }
        for (key, list) in store::by_server(&self.profiles) {
            if find(&server_heading(&key, &list), query).is_some() {
                hits.push(Hit::Server(key.clone()));
            }
            for p in &list {
                if find(&p.name, query).is_some() {
                    hits.push(Hit::Base(p.id));
                }
                let Some(link) = self.links.get(&p.id).filter(|l| l.session.is_some()) else { continue };
                for schema in visible_schemas(p, &link.objects) {
                    let Some(Some(objects)) = link.objects.by_schema.get(schema) else { continue };
                    for kind in ObjectKind::ALL {
                        hits.extend(
                            objects
                                .iter()
                                .filter(|o| o.kind == kind && find(&o.name, query).is_some())
                                .map(|o| Hit::Object(p.id, schema.clone(), kind, o.oid)),
                        );
                    }
                }
            }
        }
        hits
    }

    /// Cuadro de búsqueda: salta a la coincidencia a medida que se escribe.
    fn tree_search_ui(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let (mut back, mut forward) = (false, false);
        let field = egui::TextEdit::singleline(&mut self.tree.search.text)
            .hint_text(tr("Buscar base u objeto"))
            .desired_width(f32::INFINITY);
        let field = ui.add(field);
        if field.changed() {
            self.tree.search.current = None;
        }
        // Enter pasa a la siguiente y Shift+Enter a la anterior, sin salir del cuadro.
        if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            back = ui.input(|i| i.modifiers.shift);
            forward = !back;
            field.request_focus();
        } else if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.tree.search = Search::default();
        }
        if self.tree.search.text.is_empty() {
            return;
        }
        // Para encontrar objetos se cargan los esquemas que no se habían abierto.
        for p in &self.profiles {
            let Some(link) = self.links.get(&p.id).filter(|l| l.session.is_some()) else { continue };
            let pending = visible_schemas(p, &link.objects).filter(|s| !link.objects.by_schema.contains_key(*s));
            actions.extend(pending.map(|s| Action::Load(p.id, s.clone())));
        }
        let hits = self.hits();
        ui.horizontal(|ui| {
            let some = !hits.is_empty();
            back |= ui.add_enabled(some, egui::Button::new("◀")).on_hover_text(tr("Anterior (Shift+Enter)")).clicked();
            forward |= ui.add_enabled(some, egui::Button::new("▶")).on_hover_text(tr("Siguiente (Enter)")).clicked();
            let at = self.tree.search.current.as_ref().and_then(|c| hits.iter().position(|h| h == c));
            if some {
                ui.weak(fill(tr("{} de {}"), &[&(at.unwrap_or(0) + 1), &hits.len()]));
            } else {
                ui.weak(tr("Sin coincidencias"));
            }
        });
        let search = &mut self.tree.search;
        if back || forward {
            search.step(&hits, back);
        } else if !search.current.as_ref().is_some_and(|c| hits.contains(c)) {
            search.current = hits.first().cloned();
            search.jump = if search.current.is_some() { JUMP_FRAMES } else { 0 };
        }
        // La coincidencia queda seleccionada, lista para «Conectar».
        if search.jump == JUMP_FRAMES {
            match &search.current {
                Some(Hit::Base(id)) => self.tree.selected = Some(*id),
                Some(Hit::Object(id, _, kind, oid)) => {
                    self.tree.selected = Some(*id);
                    let mark = (*id, *kind, *oid);
                    ui.data_mut(|d| d.insert_temp(egui::Id::new("tree-object"), mark));
                }
                _ => {}
            }
        }
    }

    /// Todas las conexiones registradas, agrupadas por servidor.
    pub(super) fn tree_ui(&mut self, ui: &mut egui::Ui) {
        ui.strong(tr("Conexiones"));
        self.connection_buttons(ui);
        let mut actions = Vec::new();
        self.tree_search_ui(ui, &mut actions);
        if self.profiles.is_empty() {
            icons::empty_state(ui, Glyph::Server, tr("Sin conexiones"), tr("Registre una o importe su configuración."));
            return;
        }
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            // Los nombres se recortan al ancho de la sección.
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
            for (key, list) in store::by_server(&self.profiles) {
                let server = server_address(&key);
                let heading = server_heading(&key, &list);
                let open = list.iter().filter(|p| self.links.get(&p.id).is_some_and(|l| l.session.is_some())).count();
                let mut title = egui::RichText::new(icons::padded(&heading));
                if open > 0 {
                    title = egui::RichText::new(icons::padded(&format!("{heading} [{open}]"))).strong();
                }
                let hit = Hit::Server(key.clone());
                if self.tree.search.current.as_ref() == Some(&hit) {
                    title = title.background_color(ui.visuals().selection.bg_fill);
                }
                let ids: Vec<i64> = list.iter().map(|p| p.id).collect();
                let force = self.tree.search.jumping_to(|h| match h {
                    Hit::Server(_) => false,
                    Hit::Base(c) | Hit::Object(c, ..) => ids.contains(c),
                });
                let first = self.tree.first_server.as_ref().is_none_or(|k| *k == key);
                let header = egui::CollapsingHeader::new(title).id_salt(("server", &server)).default_open(first);
                let node = header.open(force).show(ui, |ui| {
                    for p in &list {
                        self.connection_node(ui, p, &server, &mut actions);
                    }
                });
                self.tree.search.reveal(ui, &hit, &node.header_response);
                let color = colors::of_id(&self.colors, &colors::server_id(&key));
                let color = color.unwrap_or(ui.visuals().weak_text_color());
                let inset = ui.spacing().indent;
                icons::paint_at(ui, &node.header_response, Glyph::Server, inset, color);
                node.header_response.context_menu(|ui| {
                    if let Some(choice) = colors::menu(ui) {
                        actions.push(Action::Color(colors::server_id(&key), choice));
                    }
                    if ui.button(tr("Contraseña para sus bases…")).clicked() {
                        actions.push(Action::Password(key.clone()));
                        ui.close_menu();
                    }
                    if ui.button(tr("Usuarios y grupos…")).clicked() {
                        actions.push(Action::Roles(key.clone()));
                        ui.close_menu();
                    }
                    if ui.button(tr("Administrar registros…")).clicked() {
                        actions.push(Action::Manage(key.clone()));
                        ui.close_menu();
                    }
                    if ui.button(tr("Registrar más bases de este servidor…")).clicked() {
                        actions.push(Action::Register(list[0].clone()));
                        ui.close_menu();
                    }
                });
            }
        });
        // Enter conecta la conexión seleccionada si no se está escribiendo.
        if ui.ctx().memory(|m| m.focused().is_none()) && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            actions.extend(self.tree.selected.map(Action::Connect));
        }
        for action in actions {
            match action {
                Action::Connect(id) => self.connect(id),
                Action::Disconnect(id) => self.disconnect(id),
                Action::Refresh(id) => self.load_schemas(id),
                Action::Edit(p) => self.edit_connection(p),
                Action::Register(p) => self.open_wizard(Some(p)),
                Action::Activate(id) => {
                    self.active = Some(id);
                    self.editor.show_queries(Some(id));
                }
                Action::Manage(key) => self.open_manager(Some(key)),
                Action::Roles(key) => self.open_server_roles(key),
                Action::Password(key) => self.ask_passwords(Some(key), None),
                Action::Color(id, choice) => self.set_color(id, choice),
                Action::Load(id, schema) => self.load_objects(id, schema),
                Action::Diagram(id, schema) => self.open_diagram(id, schema),
                Action::Details(id, object) => {
                    self.open_object(id, object);
                }
            }
        }
    }

    fn connection_node(&mut self, ui: &mut egui::Ui, p: &Profile, server: &str, actions: &mut Vec<Action>) {
        // El servidor ya es el nodo superior; el usuario solo si hace falta.
        let repeated = self.profiles.iter().any(|o| o.id != p.id && o.database == p.database && o.server_key() == p.server_key());
        let text = if repeated { format!("{} · {}", p.database, p.user) } else { p.database.clone() };
        let hit = Hit::Base(p.id);
        let selected = self.tree.selected == Some(p.id);
        let search = &mut self.tree.search;
        let color = colors::of(&self.colors, p);
        let link = self.links.get(&p.id);
        let connected = link.is_some_and(|l| l.session.is_some());
        let mut clicked = false;
        let mut label = |ui: &mut egui::Ui, search: &mut Search, strong: bool| {
            let shown = marked(ui, &icons::padded(&text), &search.text, strong);
            let r = ui.selectable_label(selected, shown).on_hover_text(fill(tr("{} en {} · usuario {}"), &[&p.database, &server, &p.user]));
            search.reveal(ui, &hit, &r);
            let tint = color.unwrap_or(ui.style().interact(&r).text_color());
            icons::paint_at(ui, &r, Glyph::Database, ui.spacing().button_padding.x, tint);
            if r.clicked() {
                clicked = true;
                if connected {
                    actions.push(Action::Activate(p.id));
                }
            }
            if r.double_clicked() && !connected {
                actions.push(Action::Connect(p.id));
            }
            r.context_menu(|ui| {
                if let Some(choice) = colors::menu(ui) {
                    actions.push(Action::Color(colors::database_id(p), choice));
                }
                let mut item = |ui: &mut egui::Ui, name: &str, action: Action| {
                    if ui.button(name).clicked() {
                        actions.push(action);
                        ui.close_menu();
                    }
                };
                if connected {
                    item(ui, tr("Desconectar"), Action::Disconnect(p.id));
                    item(ui, tr("Abrir ventana de consultas"), Action::Activate(p.id));
                    item(ui, tr("Actualizar objetos"), Action::Refresh(p.id));
                } else {
                    item(ui, tr("Conectar"), Action::Connect(p.id));
                }
                item(ui, tr("Editar registro…"), Action::Edit(p.clone()));
            });
        };
        match link {
            Some(link) if connected => {
                let id = ui.make_persistent_id(("db", p.id));
                let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, true);
                if search.jumping_to(|h| matches!(h, Hit::Object(c, ..) if *c == p.id)).is_some() {
                    state.set_open(true);
                }
                let header = state.show_header(ui, |ui| label(ui, search, true));
                // `body` recibe además las acciones; la búsqueda ya no la usa `label`.
                header.body(|ui| objects_ui(ui, p, &link.objects, search, actions));
            }
            _ => {
                ui.horizontal(|ui| {
                    ui.add_space(ui.spacing().indent);
                    if link.is_some() {
                        ui.spinner();
                    }
                    label(ui, search, false);
                });
            }
        }
        if clicked {
            self.tree.selected = Some(p.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_finds_and_cycles() {
        assert_eq!(find("🗄 py_Summum en smith", "summum"), Some(8..14));
        assert_eq!(find("ÑANDÚ", "ndú"), Some(3..7));
        assert_eq!(find("py_demo", "x"), None);
        assert_eq!(find("py_demo", ""), None);
        let hits = [Hit::Base(1), Hit::Base(2)];
        let mut search = Search { current: Some(Hit::Base(2)), ..Default::default() };
        search.step(&hits, false);
        assert!(search.current == Some(Hit::Base(1)));
        search.step(&hits, true);
        assert!(search.current == Some(Hit::Base(2)));
    }

    #[test]
    fn starts_at_the_last_base_used() {
        let p = Profile { id: 7, host: "smith".into(), ..Default::default() };
        let tree = Tree::starting_at(Some(&p));
        assert_eq!(tree.selected, Some(7));
        assert_eq!(tree.first_server, Some(p.server_key()));
        assert!(Tree::starting_at(None).first_server.is_none());
    }
}
