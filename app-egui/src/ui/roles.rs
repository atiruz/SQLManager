//! Usuarios, grupos y permisos sobre tablas.
use crate::core::i18n::{fill, tr};
use super::icons::{self, Glyph};
use super::{
    editor::Panel,
    grid,
    script::{After, Script},
    tree::server_heading,
    App,
};
use crate::core::{
    admin::{self, databases, roles, Database, Role, PRIVILEGES},
    excel, sql,
    store::{self, ServerKey},
};
use eframe::egui;
use egui_extras::{Column, TableBuilder};

/// Rol que se está creando o modificando.
#[derive(Clone, PartialEq)]
pub struct Form {
    /// `None` al crear uno nuevo.
    original: Option<Role>,
    role: Role,
    password: String,
    /// Bases con `CONNECT` concedido al rol.
    access: Vec<String>,
}

/// Ventana con los usuarios y grupos de un servidor.
pub struct Users {
    server: ServerKey,
    /// Conexión abierta de ese servidor por la que se trabaja.
    conn: Option<i64>,
    list: Vec<Role>,
    databases: Vec<Database>,
    selected: Option<u32>,
    filter: String,
    /// Solo usuarios, sin los roles que no inician sesión.
    hide_groups: bool,
    loading: bool,
    message: String,
}

impl Users {
    pub(super) fn new(server: ServerKey) -> Self {
        Self {
            server,
            conn: None,
            list: Vec::new(),
            databases: Vec::new(),
            selected: None,
            filter: String::new(),
            hide_groups: false,
            loading: false,
            message: String::new(),
        }
    }
}

/// Ventana de un usuario o grupo.
pub struct RoleTab {
    server: ServerKey,
    conn: i64,
    form: Form,
    /// Como se abrió, para saber si hay cambios.
    opened: Form,
    groups: Vec<String>,
    databases: Vec<Database>,
}

impl RoleTab {
    fn new(server: ServerKey, conn: i64, form: Form, users: &Users) -> Self {
        let groups = users.list.iter().map(|r| r.name.clone()).collect();
        Self { server, conn, opened: form.clone(), form, groups, databases: users.databases.clone() }
    }

    pub fn conn(&self) -> i64 {
        self.conn
    }

    pub fn dirty(&self) -> bool {
        self.form != self.opened
    }

    /// El mismo rol existente en el mismo servidor.
    pub fn same(&self, other: &Self) -> bool {
        let oid = |r: &Self| r.form.original.as_ref().map(|o| o.oid);
        self.server == other.server && oid(self).is_some() && oid(self) == oid(other)
    }

    pub fn group(&self) -> bool {
        !self.form.original.as_ref().map_or(self.form.role.login, |o| o.login)
    }

    fn title(&self) -> String {
        match &self.form.original {
            Some(o) => o.name.clone(),
            None if self.form.role.login => tr("Usuario nuevo").into(),
            None => tr("Grupo nuevo").into(),
        }
    }
}

pub struct Grants {
    conn: i64,
    schema: String,
    table: String,
    oid: u32,
    roles: Vec<String>,
    /// (rol, privilegio) concedidos directamente.
    current: Vec<(String, String)>,
    role: String,
    wanted: Vec<String>,
    message: String,
}

impl Grants {
    fn of(&self, role: &str) -> Vec<String> {
        self.current.iter().filter(|g| g.0 == role).map(|g| g.1.clone()).collect()
    }
}

impl App {
    pub(super) fn open_roles(&mut self, conn: i64) {
        if let Some(server) = self.profile(conn).map(|p| p.server_key()) {
            self.open_server_roles(server);
        }
    }

    /// Usuarios y grupos de un servidor; no depende de la base que se use.
    pub(super) fn open_server_roles(&mut self, server: ServerKey) {
        let same = |p: &Panel| matches!(p, Panel::Users(u) if u.server == server);
        match self.editor.find_panel(same) {
            Some(tab) => self.editor.activate(tab),
            None => {
                let title = fill(tr("Usuarios · {}"), &[&self.server_name(&server)]);
                self.editor.add_panel(title, Panel::Users(Box::new(Users::new(server))));
            }
        }
    }

    pub(super) fn server_name(&self, server: &ServerKey) -> String {
        let found = store::by_server(&self.profiles).into_iter().find(|s| s.0 == *server);
        found.map_or_else(|| server.1.clone(), |(key, list)| server_heading(&key, &list))
    }

    /// Vuelve a leer las ventanas de usuarios que usan la conexión.
    pub(super) fn reload_users(&mut self, conn: i64) {
        for tab in self.editor.find_panels(|p| matches!(p, Panel::Users(u) if u.conn == Some(conn))) {
            self.load_users(tab);
        }
    }

    fn users(&mut self, tab: u64) -> Option<&mut Users> {
        match self.editor.panel_mut(tab) {
            Some(Panel::Users(u)) => Some(u),
            _ => None,
        }
    }

    fn load_users(&mut self, tab: u64) {
        let Some(users) = self.users(tab) else { return };
        let Some(conn) = users.conn else { return };
        users.loading = true;
        let Some(session) = self.session(conn) else { return };
        let task = async move { anyhow::Ok((roles(&session).await?, databases(&session).await?)) };
        self.spawn_for(conn, task, move |app, result| {
            let Some(u) = app.users(tab).filter(|u| u.conn == Some(conn)) else { return };
            u.loading = false;
            match result {
                Ok((list, databases)) => {
                    (u.list, u.databases) = (list, databases);
                    u.message.clear();
                }
                Err(e) => u.message = format!("{e:#}"),
            }
        });
    }

    pub(super) fn open_grants(&mut self, conn: i64, schema: String, table: String, oid: u32) {
        self.grants = Some(Grants {
            conn,
            schema,
            table,
            oid,
            roles: Vec::new(),
            current: Vec::new(),
            role: "PUBLIC".into(),
            wanted: Vec::new(),
            message: String::new(),
        });
        self.load_grants();
    }

    pub(super) fn load_grants(&mut self) {
        let Some((conn, oid)) = self.grants.as_ref().map(|g| (g.conn, g.oid)) else { return };
        let Some(session) = self.session(conn) else { return };
        self.spawn_for(
            conn,
            async move {
                let names: Vec<String> = roles(&session).await?.into_iter().map(|r| r.name).collect();
                let current = admin::table_grants(&session, oid).await?;
                anyhow::Ok((names, current))
            },
            move |app, result| {
                let Some(g) = app.grants.as_mut().filter(|g| g.conn == conn && g.oid == oid) else { return };
                match result {
                    Ok((names, current)) => {
                        g.roles = std::iter::once("PUBLIC".to_string()).chain(names).collect();
                        g.current = current.into_iter().map(|g| (g.role, g.privilege)).collect();
                        g.wanted = g.of(&g.role);
                        g.message.clear();
                    }
                    Err(e) => g.message = format!("{e:#}"),
                }
            },
        );
    }

    /// Contenido de la ventana interna activa.
    pub(super) fn panel_ui(&mut self, ctx: &egui::Context, tab: u64) {
        match self.editor.panel_mut(tab) {
            Some(Panel::Users(_)) => self.users_ui(ctx, tab),
            Some(Panel::Role(_)) => self.role_ui(ctx, tab),
            Some(Panel::Diagram(_)) => self.diagram_ui(ctx, tab),
            None => {}
        }
    }

    fn users_ui(&mut self, ctx: &egui::Context, tab: u64) {
        let servers: Vec<(ServerKey, String, Vec<i64>)> = store::by_server(&self.profiles)
            .into_iter()
            .map(|(key, list)| {
                let name = server_heading(&key, &list);
                // Para conectar se prefiere la base «postgres».
                let mut ids: Vec<i64> = list.iter().map(|p| p.id).collect();
                ids.sort_by_key(|&id| list.iter().any(|p| p.id == id && p.database != "postgres"));
                (key, name, ids)
            })
            .collect();
        let Some(server) = self.users(tab).map(|u| u.server.clone()) else { return };
        let Some(current) = servers.iter().find(|s| s.0 == server) else {
            self.editor.close(tab);
            return;
        };
        let open = current.2.iter().copied().find(|&id| self.session(id).is_some());
        let connecting = current.2.iter().any(|id| self.links.contains_key(id));
        let first = current.2.first().copied();
        let Some(u) = self.users(tab) else { return };
        if u.conn != open {
            u.conn = open;
            (u.list, u.databases, u.selected) = (Vec::new(), Vec::new(), None);
            u.message.clear();
            self.load_users(tab);
        }
        let Some(u) = self.users(tab) else { return };

        let (mut connect, mut reload, mut menu, mut chosen) = (false, false, None, u.server.clone());
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("Servidor"));
                egui::ComboBox::from_id_salt("roles-server").width(260.0).selected_text(&current.1).show_ui(ui, |ui| {
                    for (key, name, _) in &servers {
                        ui.selectable_value(&mut chosen, key.clone(), name);
                    }
                });
                let ready = u.conn.is_some() && !u.loading;
                let found = u.selected.and_then(|oid| u.list.iter().find(|x| x.oid == oid));
                let found = found.map(|x| (x.oid, x.name.clone()));
                if icons::enabled(ui, ready, Glyph::Plus, tr("Usuario")).clicked() {
                    menu = Some(Menu::Add(true));
                }
                if icons::enabled(ui, ready, Glyph::Plus, tr("Grupo")).clicked() {
                    menu = Some(Menu::Add(false));
                }
                if icons::enabled(ui, ready && found.is_some(), Glyph::Pencil, tr("Editar")).clicked() {
                    menu = found.as_ref().map(|x| Menu::Edit(x.0));
                }
                if icons::enabled(ui, ready && found.is_some(), Glyph::Minus, tr("Eliminar")).clicked() {
                    menu = found.map(|x| Menu::Remove(x.1));
                }
                ui.checkbox(&mut u.hide_groups, tr("Ocultar grupos"));
                reload = icons::enabled(ui, ready, Glyph::Refresh, "").on_hover_text(tr("Volver a leer")).clicked();
                ui.add(egui::TextEdit::singleline(&mut u.filter).hint_text(tr("Buscar")).desired_width(140.0));
                if u.loading {
                    ui.spinner();
                }
            });
            if !u.message.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &u.message);
            }
            if u.conn.is_none() {
                if connecting {
                    ui.spinner();
                } else {
                    let hint = tr("Los usuarios se leen y modifican a través de una base conectada.");
                    icons::empty_state(ui, Glyph::Users, tr("Servidor sin conexión"), hint);
                    ui.vertical_centered(|ui| connect = icons::button(ui, Glyph::Play, tr("Conectar")).clicked());
                }
                return;
            }
            ui.separator();
            if let Some(chosen) = roles_table(ui, u) {
                menu = Some(chosen);
            }
        });

        if chosen != u.server {
            *u = Users::new(chosen.clone());
            let title = fill(tr("Usuarios · {}"), &[&self.server_name(&chosen)]);
            self.editor.set_title(tab, title);
            return;
        }
        let conn = u.conn;
        let mut form = None;
        let (mut remove, mut reassign) = (None, None);
        match menu {
            Some(Menu::Add(login)) => {
                let role = Role { login, ..Role::default() };
                form = Some(Form { original: None, role, password: String::new(), access: Vec::new() });
            }
            Some(Menu::Edit(oid)) => {
                form = u.list.iter().find(|x| x.oid == oid).map(|x| edit_form(x, &u.databases));
            }
            Some(Menu::Remove(name)) => remove = Some(name),
            Some(Menu::Reassign(from, to)) => reassign = Some((from, to)),
            Some(Menu::Export) => ctx.copy_text(to_csv(&u.list)),
            None => {}
        }
        if let (Some(form), Some(conn)) = (form, conn) {
            let role = RoleTab::new(u.server.clone(), conn, form, u);
            let found = self.editor.find_panel(|p| matches!(p, Panel::Role(r) if r.same(&role)));
            match found {
                Some(tab) => self.editor.activate(tab),
                None => {
                    self.editor.add_panel(role.title(), Panel::Role(Box::new(role)));
                }
            }
        }
        if let (Some((from, to)), Some(conn)) = (reassign, conn) {
            let database = self.profile(conn).map_or_else(String::new, |p| p.database.clone());
            let statement = format!("REASSIGN OWNED BY {} TO {}", sql::ident(&from), sql::ident(&to));
            let mut script = Script::new(conn, tr("Cambiar propietario de objetos"), vec![statement], After::Roles);
            script.warning = Some(fill(tr("Todo lo que «{}» posee en la base «{}» pasará a «{}». Las demás bases no cambian."), &[&from, &database, &to]));
            self.review(script);
        }
        if let (Some(name), Some(conn)) = (remove, conn) {
            let statement = format!("DROP ROLE {}", sql::ident(&name));
            let mut script = Script::new(conn, tr("Eliminar rol"), vec![statement], After::Roles);
            script.warning = Some(fill(tr("Se eliminará el rol «{}». No se puede deshacer."), &[&name]));
            self.review(script);
        }
        if let (true, Some(id)) = (connect, first) {
            self.connect(id);
        }
        if reload {
            self.load_users(tab);
        }
    }

    fn role_ui(&mut self, ctx: &egui::Context, tab: u64) {
        let Some(Panel::Role(r)) = self.editor.panel_mut(tab) else { return };
        let conn = r.conn;
        let ready = self.session(conn).is_some();
        let Some(Panel::Role(r)) = self.editor.panel_mut(tab) else { return };
        let (mut save, mut close) = (false, false);
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                let named = !r.form.role.name.trim().is_empty();
                save = ui.add_enabled(ready && named, egui::Button::new(tr("Revisar y guardar…"))).clicked();
                close = ui.button(tr("Cerrar")).clicked();
                if r.dirty() {
                    ui.colored_label(ui.visuals().warn_fg_color, tr("Cambios sin guardar"));
                }
                if !ready {
                    ui.weak(tr("La conexión está cerrada: conéctela para guardar."));
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let form = &mut r.form;
                let f = &mut form.role;
                egui::Grid::new(("role-fields", tab)).num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
                    ui.label(tr("Nombre"));
                    ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(260.0));
                    ui.end_row();
                    ui.label(tr("Contraseña nueva"));
                    let field = egui::TextEdit::singleline(&mut form.password).password(true);
                    ui.add(field.hint_text(tr("vacía: no cambia")).desired_width(260.0));
                    ui.end_row();
                    ui.label(tr("Límite de conexiones"));
                    ui.add(egui::DragValue::new(&mut f.connection_limit).range(-1..=10_000)).on_hover_text(tr("-1: sin límite"));
                    ui.end_row();
                    ui.label(tr("Válido hasta"));
                    let field = egui::TextEdit::singleline(&mut f.valid_until).hint_text(tr("AAAA-MM-DD (vacío: siempre)"));
                    ui.add(field.desired_width(260.0));
                    ui.end_row();
                });
                ui.add_space(6.0);
                ui.checkbox(&mut f.login, tr("Puede iniciar sesión"));
                ui.checkbox(&mut f.superuser, tr("Superusuario"));
                ui.checkbox(&mut f.create_db, tr("Puede crear bases de datos"));
                ui.checkbox(&mut f.create_role, tr("Puede crear roles"));
                ui.checkbox(&mut f.inherit, tr("Hereda los permisos de sus grupos"));
                ui.separator();
                ui.columns(2, |columns| {
                    columns[0].strong(tr("Miembro de"));
                    for group in r.groups.iter().filter(|g| **g != f.name) {
                        check(&mut columns[0], &mut f.member_of, group, group);
                    }
                    columns[1].strong(tr("Acceso a bases del servidor"));
                    for d in &r.databases {
                        let note = if d.public { tr("  (abierta a todos)") } else { "" };
                        check(&mut columns[1], &mut form.access, &d.name, &format!("{}{note}", d.name));
                    }
                });
                ui.weak(tr("La casilla concede CONNECT al rol. En las bases abiertas a todos se accede aunque no esté marcada."));
            });
        });
        if save {
            let form = &r.form;
            let old_name = form.original.as_ref().map_or("", |o| o.name.as_str());
            let mut statements = admin::save_role(form.original.as_ref(), &form.role, &form.password);
            statements.extend(admin::database_access(&r.databases, form.role.name.trim(), old_name, &form.access));
            let mut script = Script::new(conn, tr("Guardar rol"), statements, After::Role(tab));
            if form.original.as_ref().is_some_and(|o| o.name != form.role.name.trim()) && form.password.is_empty() {
                script.warning = Some(tr("Al renombrar, PostgreSQL borra las contraseñas guardadas como MD5.").into());
            } else if form.role.superuser && !form.original.as_ref().is_some_and(|o| o.superuser) {
                script.warning = Some(tr("Un superusuario tiene control total del servidor.").into());
            } else if !form.password.is_empty() {
                script.warning = Some(tr("La contraseña se envía al servidor dentro del SQL y podría quedar en su log.").into());
            }
            self.review(script);
        } else if close {
            self.close_window(tab);
        }
    }

    pub(super) fn grants_ui(&mut self, ctx: &egui::Context) {
        let Some(conn) = self.grants.as_ref().map(|g| g.conn) else { return };
        if self.session(conn).is_none() {
            self.grants = None;
            return;
        }
        let Some(g) = &mut self.grants else { return };
        let (mut open, mut save) = (true, false);
        let title = fill(tr("Permisos de {}.{}"), &[&g.schema, &g.table]);
        egui::Window::new(title).id(egui::Id::new("grants")).open(&mut open).collapsible(false).show(ctx, |ui| {
            if !g.message.is_empty() {
                ui.colored_label(ui.visuals().error_fg_color, &g.message);
            }
            let previous = g.role.clone();
            ui.horizontal(|ui| {
                ui.label(tr("Rol"));
                egui::ComboBox::from_id_salt("grant-role").selected_text(&g.role).width(220.0).show_ui(ui, |ui| {
                    for name in &g.roles {
                        ui.selectable_value(&mut g.role, name.clone(), name);
                    }
                });
            });
            if previous != g.role {
                g.wanted = g.of(&g.role);
            }
            for privilege in PRIVILEGES {
                let mut on = g.wanted.iter().any(|p| p == privilege);
                if ui.checkbox(&mut on, privilege).changed() {
                    if on {
                        g.wanted.push(privilege.to_string());
                    } else {
                        g.wanted.retain(|p| p != privilege);
                    }
                }
            }
            ui.weak(tr("Solo permisos concedidos directamente; no los heredados ni los del propietario."));
            save = ui.button(tr("Revisar y aplicar…")).clicked();
        });
        if save {
            let statements = admin::grants(&g.schema, &g.table, &g.role, &g.of(&g.role), &g.wanted);
            let script = Script::new(conn, tr("Cambiar permisos"), statements, After::Grants);
            self.review(script);
        }
        if !open {
            self.grants = None;
        }
    }
}

fn edit_form(role: &Role, databases: &[Database]) -> Form {
    let access = databases.iter().filter(|d| d.granted.contains(&role.name)).map(|d| d.name.clone()).collect();
    Form { original: Some(role.clone()), role: role.clone(), password: String::new(), access }
}

/// Lo elegido en el menú de clic derecho.
enum Menu {
    Add(bool),
    Edit(u32),
    Remove(String),
    Reassign(String, String),
    Export,
}

/// Casilla que añade o quita `value` de la lista.
fn check(ui: &mut egui::Ui, list: &mut Vec<String>, value: &str, label: &str) {
    let mut on = list.iter().any(|v| v == value);
    if ui.checkbox(&mut on, label).changed() {
        if on {
            list.push(value.to_string());
        } else {
            list.retain(|v| v != value);
        }
    }
}

/// La lista de roles; doble clic edita y el clic derecho abre el menú.
fn roles_table(ui: &mut egui::Ui, r: &mut Users) -> Option<Menu> {
    let filter = r.filter.to_lowercase();
    let shown: Vec<&Role> = r
        .list
        .iter()
        .filter(|x| x.name.to_lowercase().contains(&filter) && (x.login || !r.hide_groups))
        .collect();
    let mut hide_groups = r.hide_groups;
    let (mut selected, mut menu) = (None, None);
    let yes = |ui: &mut egui::Ui, value: bool| {
        let centered = egui::Layout::centered_and_justified(egui::Direction::LeftToRight);
        ui.with_layout(centered, |ui| grid::checkbox(ui, Some(Some(if value { "t" } else { "f" })), false, false));
    };
    let titles = [tr("Nombre"), "ID", tr("Inicia sesión"), tr("Superusuario"), tr("Crea bases"), tr("Crea roles"), tr("Hereda"), tr("Conexiones"), tr("Válido hasta"), tr("Miembro de")];
    let widths = [170.0, 60.0, 90.0, 90.0, 80.0, 80.0, 60.0, 80.0, 100.0, 160.0];
    egui::ScrollArea::horizontal().show(ui, |ui| {
        let mut table = TableBuilder::new(ui).striped(true).sense(egui::Sense::click());
        for w in widths {
            table = table.column(Column::initial(w).at_least(30.0).resizable(true).clip(true));
        }
        table
            .header(22.0, |mut header| {
                for title in titles {
                    header.col(|ui| {
                        ui.strong(title);
                    });
                }
            })
            .body(|body| {
                body.rows(20.0, shown.len(), |mut row| {
                    let x = shown[row.index()];
                    row.set_selected(r.selected == Some(x.oid));
                    let text = |ui: &mut egui::Ui, value: String| {
                        ui.add(egui::Label::new(value).truncate().selectable(false));
                    };
                    row.col(|ui| {
                        let shown = ui.add(egui::Label::new(icons::padded(&x.name)).truncate().selectable(false));
                        let glyph = if x.login { Glyph::User } else { Glyph::Users };
                        icons::paint_at(ui, &shown, glyph, 2.0, ui.visuals().text_color());
                    });
                    row.col(|ui| text(ui, x.oid.to_string()));
                    for value in [x.login, x.superuser, x.create_db, x.create_role, x.inherit] {
                        row.col(|ui| yes(ui, value));
                    }
                    row.col(|ui| text(ui, x.connection_limit.to_string()));
                    let until = if x.valid_until.is_empty() { tr("Siempre").to_string() } else { x.valid_until.clone() };
                    row.col(|ui| text(ui, until));
                    row.col(|ui| text(ui, x.member_of.join(", ")));
                    let response = row.response();
                    if response.clicked() || response.secondary_clicked() {
                        selected = Some(x.oid);
                    }
                    if response.double_clicked() {
                        menu = Some(Menu::Edit(x.oid));
                    }
                    response.context_menu(|ui| {
                        let mut item = |ui: &mut egui::Ui, text: &str, action: Menu| {
                            if ui.button(text).clicked() {
                                menu = Some(action);
                                ui.close_menu();
                            }
                        };
                        item(ui, tr("Añadir usuario…"), Menu::Add(true));
                        item(ui, tr("Añadir grupo…"), Menu::Add(false));
                        // El nombre se cambia en la misma ficha.
                        item(ui, tr("Editar o renombrar…"), Menu::Edit(x.oid));
                        item(ui, tr("Eliminar…"), Menu::Remove(x.name.clone()));
                        ui.separator();
                        ui.menu_button(tr("Pasar sus objetos a"), |ui| {
                            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                                for other in r.list.iter().filter(|o| o.oid != x.oid) {
                                    if ui.button(&other.name).clicked() {
                                        menu = Some(Menu::Reassign(x.name.clone(), other.name.clone()));
                                        ui.close_menu();
                                    }
                                }
                            });
                        });
                        ui.separator();
                        if ui.checkbox(&mut hide_groups, tr("Ocultar grupos")).changed() {
                            ui.close_menu();
                        }
                        if ui.button(tr("Copiar la lista como CSV")).clicked() {
                            menu = Some(Menu::Export);
                            ui.close_menu();
                        }
                    });
                });
            });
    });
    r.selected = selected.or(r.selected);
    r.hide_groups = hide_groups;
    menu
}

fn to_csv(list: &[Role]) -> String {
    let headers = ["nombre", "id", "inicia_sesion", "superusuario", "crea_bases", "crea_roles", "hereda", "conexiones", "valido_hasta", "miembro_de"];
    let rows: Vec<excel::Row> = list
        .iter()
        .map(|x| {
            let flags = [x.login, x.superuser, x.create_db, x.create_role, x.inherit].map(|b| b.to_string());
            [x.name.clone(), x.oid.to_string()]
                .into_iter()
                .chain(flags)
                .chain([x.connection_limit.to_string(), x.valid_until.clone(), x.member_of.join(", ")])
                .map(Some)
                .collect()
        })
        .collect();
    excel::to_csv(&headers.map(str::to_string), &rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::db::Session;

    #[tokio::test]
    async fn reads_roles_and_database_access() {
        let Ok(port) = std::env::var("PGMRT_TEST_PORT") else { return };
        let p = crate::core::store::Profile {
            port: port.parse().unwrap(),
            database: "postgres".into(),
            user: "postgres".into(),
            ssl_mode: "disable".into(),
            ..Default::default()
        };
        let s = Session::open(p, String::new(), String::new()).await.unwrap();
        let _ = s.run("DROP DATABASE IF EXISTS acceso", 0).await;
        let _ = s.run("DROP ROLE IF EXISTS grupo_t", 0).await;
        s.run("CREATE DATABASE acceso", 0).await.unwrap();
        let group = Role { name: "grupo_t".into(), login: false, inherit: false, ..Default::default() };
        for sql in admin::save_role(None, &group, "") {
            s.run(&sql, 0).await.unwrap();
        }
        let before = databases(&s).await.unwrap();
        assert!(before.iter().any(|d| d.name == "acceso" && d.public && d.granted.is_empty()));
        for sql in admin::database_access(&before, "grupo_t", "", &["acceso".into()]) {
            s.run(&sql, 0).await.unwrap();
        }
        let after = databases(&s).await.unwrap();
        assert!(after.iter().any(|d| d.name == "acceso" && d.granted.contains(&"grupo_t".to_string())));
        let found = roles(&s).await.unwrap().into_iter().find(|r| r.name == "grupo_t").unwrap();
        assert!(!found.login && !found.inherit && found.oid > 0);
        s.run("DROP DATABASE acceso", 0).await.unwrap();
        s.run("DROP ROLE grupo_t", 0).await.unwrap();
    }
}
