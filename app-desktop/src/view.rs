//! `view`: árbol a la izquierda, consultas y resultados a la derecha.
use crate::state::{Field, Flag, Form, Message, Modal, Node, ObjectSheet, State};
use crate::{highlight, icons, theme};
use app_core::catalog::{Flavor, Object, ObjectKind};
use app_core::store::Profile;
use iced::keyboard::{key::Named, Key};
use iced::widget::scrollable::{Direction, Scrollbar};
use iced::widget::text_editor::{Binding, KeyPress};
use iced::widget::{
    button, center, checkbox, column, container, opaque, pick_list, row, scrollable, space, stack, svg, table,
    text, text_editor, text_input,
};
use iced::{Element, Fill, FillPortion, Font};

const KINDS: [(ObjectKind, &str); 9] = [
    (ObjectKind::Table, "Tablas"),
    (ObjectKind::View, "Vistas"),
    (ObjectKind::MaterializedView, "Vistas materializadas"),
    (ObjectKind::ForeignTable, "Tablas foráneas"),
    (ObjectKind::Sequence, "Secuencias"),
    (ObjectKind::Function, "Funciones"),
    (ObjectKind::Type, "Tipos"),
    (ObjectKind::Index, "Índices"),
    (ObjectKind::Trigger, "Triggers"),
];

pub fn view(state: &State) -> Element<'_, Message> {
    let base = row![
        container(sidebar(state)).width(300).height(Fill).padding(14).style(theme::sidebar),
        container(workspace(state)).width(Fill).height(Fill).padding(16),
    ];
    match modal(state) {
        None => base.into(),
        Some(content) => {
            let card = container(content).padding(22).style(theme::card);
            stack![base, opaque(center(opaque(card)).padding(24).style(theme::dim))].into()
        }
    }
}

fn label<'a>(icon: &'static str, tint: iced::Color, label: &'a str) -> iced::widget::Row<'a, Message> {
    row![icons::icon(icon, tint), text(label).size(13)].spacing(6).align_y(iced::Center)
}

fn primary<'a>(icon: &'static str, name: &'a str, message: Option<Message>) -> Element<'a, Message> {
    button(label(icon, icons::WHITE, name)).padding([7, 12]).on_press_maybe(message).into()
}

fn quiet<'a>(icon: &'static str, name: &'a str, message: Option<Message>) -> Element<'a, Message> {
    let tint = if message.is_some() { icons::WHITE } else { theme::MUTED };
    button(label(icon, tint, name)).padding([7, 9]).style(theme::quiet(false)).on_press_maybe(message).into()
}

fn muted<'a>(content: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(content).size(12).color(theme::MUTED).into()
}

/// Una fila del árbol: clic marca o despliega; doble clic abre.
fn node<'a>(
    name: String,
    indent: u16,
    open: Option<bool>,
    icon: (&'static str, iced::Color),
    selected: bool,
    node: Node,
) -> Element<'a, Message> {
    let arrow: Element<'a, Message> = match open {
        Some(open) => icons::icon(if open { icons::DOWN } else { icons::RIGHT }, theme::MUTED).width(10).into(),
        None => space().width(10).into(),
    };
    let content = row![
        space().width(f32::from(indent) * 12.0),
        arrow,
        icons::icon(icon.0, icon.1),
        text(name).size(13).wrapping(text::Wrapping::None),
    ]
    .spacing(5)
    .align_y(iced::Center);
    let row = button(content).width(Fill).padding([4, 4]).style(theme::quiet(selected)).clip(true);
    row.on_press(Message::Press(node)).into()
}

fn kind_icon(kind: ObjectKind) -> (&'static str, iced::Color) {
    match kind {
        ObjectKind::Table => (icons::TABLE, icons::BLUE),
        ObjectKind::View => (icons::EYE, icons::TEAL),
        ObjectKind::MaterializedView => (icons::EYE, icons::PURPLE),
        ObjectKind::ForeignTable => (icons::TABLE, icons::PURPLE),
        ObjectKind::Sequence => (icons::SEQUENCE, icons::GREEN),
        ObjectKind::Function => (icons::FUNCTION, icons::ORANGE),
        ObjectKind::Type => (icons::TYPE, icons::GRAY),
        ObjectKind::Index => (icons::INDEX, icons::YELLOW),
        ObjectKind::Trigger => (icons::BOLT, icons::RED),
    }
}

/// Las funciones distinguen valor, conjunto (SETOF) y procedimiento.
fn object_icon(o: &Object) -> (&'static str, iced::Color) {
    match (o.kind, o.flavor) {
        (ObjectKind::Function, Flavor::Set) => (icons::SET, icons::PURPLE),
        (ObjectKind::Function, Flavor::Procedure) => (icons::PROCEDURE, icons::TEAL),
        (kind, _) => kind_icon(kind),
    }
}

fn server_name(p: &Profile) -> String {
    match (p.host_alias.is_empty(), p.port) {
        (false, _) => p.host_alias.clone(),
        (true, 5432) => p.host.clone(),
        (true, port) => format!("{}:{port}", p.host),
    }
}

fn tree(state: &State) -> Element<'_, Message> {
    let filter = state.filter.to_lowercase();
    let matches = |name: &str| filter.is_empty() || name.to_lowercase().contains(&filter);
    let mut servers: Vec<(String, Vec<&Profile>)> = Vec::new();
    for p in &state.profiles {
        let found = matches(&p.name)
            || matches(&p.database)
            || state.objects.iter().any(|((id, _), list)| *id == p.id && list.iter().any(|o| matches(&o.name)));
        if !found {
            continue;
        }
        let name = server_name(p);
        match servers.iter_mut().find(|s| s.0 == name) {
            Some(server) => server.1.push(p),
            None => servers.push((name, vec![p])),
        }
    }
    servers.sort_by(|a, b| a.0.cmp(&b.0));

    let mut rows = column![].spacing(1);
    for (server, list) in servers {
        let header = row![icons::icon(icons::SERVER, theme::MUTED), muted(server)].spacing(6).align_y(iced::Center);
        rows = rows.push(container(header).padding([8, 4]));
        for p in list {
            let connected = state.connected.contains(&p.id);
            let open = connected && state.open.contains(&p.id.to_string());
            let icon = (icons::DATABASE, if connected { icons::GREEN } else { icons::GRAY });
            let selected = state.selected == Some(p.id);
            rows = rows.push(node(p.name.clone(), 0, connected.then_some(open), icon, selected, Node::Database(p.id)));
            if !open {
                continue;
            }
            for schema in state.schemas.get(&p.id).into_iter().flatten() {
                let key = format!("{}/{schema}", p.id);
                let open = state.open.contains(&key);
                let folder = (icons::FOLDER, icons::YELLOW);
                rows = rows.push(node(schema.clone(), 1, Some(open), folder, false, Node::Schema(p.id, schema.clone())));
                let Some(objects) = state.objects.get(&(p.id, schema.clone())).filter(|_| open) else { continue };
                for (kind, title) in KINDS {
                    let items: Vec<_> = objects.iter().filter(|o| o.kind == kind && matches(&o.name)).collect();
                    if items.is_empty() {
                        continue;
                    }
                    let open = !filter.is_empty() || state.open.contains(&format!("{key}/{kind:?}"));
                    let name = format!("{title} ({})", items.len());
                    let group = Node::Group(p.id, schema.clone(), kind);
                    rows = rows.push(node(name, 2, Some(open), kind_icon(kind), false, group));
                    if open {
                        for o in items {
                            let target = Node::Object(p.id, o.clone());
                            rows = rows.push(node(o.name.clone(), 3, None, object_icon(o), false, target));
                        }
                    }
                }
            }
        }
    }
    if state.profiles.is_empty() {
        rows = rows.push(muted("Registre una base de datos para empezar."));
    }
    scrollable(rows).height(Fill).into()
}

fn sidebar(state: &State) -> Element<'_, Message> {
    let selected = state.selected;
    let connected = selected.is_some_and(|id| state.connected.contains(&id));
    column![
        text("SQLManager").size(18),
        row![
            primary(icons::PLUS, "Registrar", Some(Message::Register)),
            quiet(icons::PENCIL, "Editar", selected.map(|_| Message::Edit)),
            quiet(icons::TRASH, "Eliminar", selected.map(|_| Message::AskRemove)),
        ]
        .spacing(2),
        row![
            primary(icons::PLAY, "Conectar", selected.filter(|_| !connected).map(|_| Message::Connect)),
            quiet(icons::STOP, "Desconectar", connected.then_some(Message::Disconnect)),
        ]
        .spacing(4),
        text_input("Buscar base u objeto", &state.filter).on_input(Message::Filter).padding(8).size(13),
        tree(state),
    ]
    .spacing(10)
    .into()
}

fn horizontal<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    scrollable(content).direction(Direction::Horizontal(Scrollbar::new().width(4).scroller_width(4))).width(Fill).into()
}

const SHORTCUTS: [(&str, &str); 7] = [
    ("Doble clic", "Conectar la base marcada en el árbol"),
    ("F9  ·  Ctrl/⌘+Enter", "Ejecutar la consulta o solo lo seleccionado"),
    ("Ctrl/⌘+N", "Nueva consulta"),
    ("Ctrl+Espacio", "Listar los objetos de la base"),
    ("Punto tras un alias", "Autocompletar sus columnas"),
    ("Clic en una celda", "Editarla; después confirme la fila"),
    ("Doble clic en un objeto", "Abrir su ficha"),
];

/// Pantalla de bienvenida, mientras no hay ninguna conexión abierta.
fn welcome(state: &State) -> Element<'_, Message> {
    let logo = svg(svg::Handle::from_memory(include_bytes!("../../assets/icon.svg").as_slice())).width(96).height(96);
    let title = column![
        logo,
        text("SQLManager").size(30),
        text("Consultas, datos y análisis para PostgreSQL").size(14),
        muted("Servidores PostgreSQL 10 o posteriores"),
    ]
    .spacing(6)
    .align_x(iced::Center)
    .width(Fill);
    let actions = row![
        primary(icons::PLUS, "Registrar base o servidor", Some(Message::Register)),
        quiet(icons::CLOCK, "Historial", Some(Message::OpenHistory)),
    ]
    .spacing(8);

    let mut recent = column![text("Últimas conexiones").size(15)].spacing(6);
    let known: Vec<&Profile> = state.recent.iter().filter_map(|id| state.profiles.iter().find(|p| p.id == *id)).collect();
    if known.is_empty() {
        recent = recent.push(muted(if state.profiles.is_empty() {
            "Todavía no hay conexiones. Registre una base o un servidor para empezar."
        } else {
            "Aún no se ha conectado a ninguna base. Elija una en el árbol con doble clic."
        }));
    }
    for p in known {
        let detail = format!("{} · {} · {}", p.database, server_name(p), p.user);
        recent = recent.push(
            row![
                icons::icon(icons::DATABASE, icons::BLUE),
                text(p.name.as_str()).size(13).width(240),
                text(detail).size(12).color(theme::MUTED).width(Fill),
                quiet(icons::PLAY, "Conectar", Some(Message::Activate(Node::Database(p.id)))),
            ]
            .spacing(10)
            .align_y(iced::Center),
        );
    }

    let mut tips = column![text("Para sacarle partido").size(15)].spacing(5);
    for (keys, what) in SHORTCUTS {
        tips = tips.push(row![text(keys).size(12).font(Font::MONOSPACE).width(230), text(what).size(13)].spacing(12));
    }
    let content = column![
        title,
        container(actions).center_x(Fill),
        container(recent).padding(16).width(Fill).style(theme::card),
        container(tips).padding(16).width(Fill).style(theme::card),
        muted("Las contraseñas se guardan en el llavero del sistema; las conexiones y el historial, en este equipo."),
        muted(state.status.as_str()),
    ]
    .spacing(18)
    .max_width(820);
    scrollable(container(content).center_x(Fill).padding(16)).height(Fill).into()
}

fn suggestions(state: &State) -> Option<Element<'_, Message>> {
    let popup = state.popup.as_ref()?;
    let items = &popup.suggestions.items;
    // Se ve una ventana de la lista alrededor de la opción marcada.
    let first = popup.chosen.saturating_sub(7);
    let mut list = column![].spacing(1);
    for (i, item) in items.iter().enumerate().skip(first).take(8) {
        let content = row![
            text(item.label.as_str()).size(12).font(Font::MONOSPACE).width(300),
            text(item.detail.as_str()).size(11).color(theme::MUTED),
        ]
        .spacing(10);
        let line = button(content).width(Fill).padding([3, 8]).style(theme::quiet(i == popup.chosen));
        list = list.push(line.on_press(Message::Choose(i)));
    }
    list = list.push(muted(format!("{} opciones · ↑ ↓ elegir, Intro o Tab aceptar, Esc cerrar", items.len())));
    Some(container(list).padding(6).width(560).style(theme::card).into())
}

fn workspace(state: &State) -> Element<'_, Message> {
    if state.connected.is_empty() {
        return welcome(state);
    }
    let Some(tab) = state.current() else { return space().into() };
    let mut tabs = row![].spacing(4);
    for t in state.visible() {
        let selected = t.key == state.active;
        tabs = tabs.push(
            row![
                button(label(icons::QUERY, icons::BLUE, &t.title))
                    .padding([6, 10])
                    .style(theme::quiet(selected))
                    .on_press(Message::SelectTab(t.key)),
                button(icons::icon(icons::CROSS, theme::MUTED).width(10))
                    .padding([8, 6])
                    .style(theme::quiet(false))
                    .on_press(Message::CloseTab(t.key)),
            ]
            .spacing(1),
        );
    }
    tabs = tabs.push(quiet(icons::PLUS, "", Some(Message::NewTab)));

    let targets = state.targets();
    let target = targets.iter().find(|c| Some(c.0) == tab.conn).cloned();
    let connected = target.is_some();
    let toolbar = row![
        pick_list(targets, target, Message::Target).placeholder("Sin conexión").width(240).text_size(13).padding(7),
        primary(icons::PLAY, "Ejecutar (F9)", (!tab.running).then_some(Message::Run)),
        quiet(icons::STOP, "Cancelar", tab.running.then_some(Message::Cancel)),
        quiet(icons::BOLT, "Formatear", Some(Message::Format)),
        quiet(icons::CHECK, "Confirmar", connected.then_some(Message::Finish(true))),
        quiet(icons::UNDO, "Revertir", connected.then_some(Message::Finish(false))),
        space().width(Fill),
        quiet(icons::CLOCK, "Historial", Some(Message::OpenHistory)),
    ]
    .spacing(4)
    .align_y(iced::Center);

    let choosing = state.popup.is_some();
    let editor = text_editor(&tab.content)
        .placeholder("Escriba SQL aquí. F9 ejecuta todo o solo lo seleccionado.")
        .font(Font::MONOSPACE)
        .size(13)
        .padding(12)
        .height(Fill)
        .on_action(Message::Editor)
        .key_binding(move |press: KeyPress| {
            let command = press.modifiers.command();
            let custom = |m| Some(Binding::Custom(m));
            match press.key.as_ref() {
                Key::Named(Named::ArrowDown) if choosing => custom(Message::MoveChoice(true)),
                Key::Named(Named::ArrowUp) if choosing => custom(Message::MoveChoice(false)),
                Key::Named(Named::Enter | Named::Tab) if choosing && !command => custom(Message::Accept),
                Key::Named(Named::Escape) if choosing => custom(Message::Dismiss),
                Key::Named(Named::Space) if press.modifiers.control() => custom(Message::Complete),
                Key::Named(Named::Enter) if command => custom(Message::Run),
                Key::Character("n") if command => custom(Message::NewTab),
                _ => Binding::from_key_press(press),
            }
        })
        .highlight_with::<highlight::Sql>(highlight::Settings(tab.colors.clone()), highlight::format);

    let mut work = column![horizontal(tabs), horizontal(toolbar.width(iced::Shrink)), container(editor).height(FillPortion(2))]
        .spacing(10);
    if let Some(popup) = suggestions(state) {
        work = work.push(popup);
    }
    work.push(container(results(state)).height(FillPortion(3))).push(muted(state.status.as_str())).into()
}

fn results(state: &State) -> Element<'_, Message> {
    let Some(tab) = state.current() else { return space().into() };
    let Some((messages, failed)) = &tab.result else {
        return center(muted("Los resultados aparecerán aquí.")).style(theme::card).into();
    };
    let color = if *failed { icons::RED } else { theme::MUTED };
    let mut content = column![scrollable(text(messages.as_str()).size(12).color(color)).height(iced::Shrink)].spacing(8);
    if tab.grids.len() > 1 {
        let mut choices = row![].spacing(4);
        for i in 0..tab.grids.len() {
            let choice = button(text(format!("Resultado {}", i + 1)).size(12)).style(theme::quiet(i == tab.shown));
            choices = choices.push(choice.on_press(Message::Result(i)));
        }
        content = content.push(choices);
    }
    if let Some(grid) = tab.grids.get(tab.shown) {
        content = content.push(grid.view(Message::Grid));
    }
    container(content).padding(12).width(Fill).height(Fill).style(theme::card).into()
}

/// Una pestaña de la ficha que solo se lee.
fn plain_table<'a>(columns: &'a [String], rows: &'a [Vec<String>]) -> Element<'a, Message> {
    let columns = columns.iter().enumerate().map(|(i, name)| {
        let longest = rows.iter().map(|r| r[i].chars().count()).max().unwrap_or(0).max(name.chars().count());
        let width = longest.clamp(4, 60) as f32 * 7.6 + 16.0;
        table::column(text(name.as_str()).size(12).color(theme::MUTED), move |r: usize| {
            text(rows[r][i].as_str()).size(12).font(Font::MONOSPACE)
        })
        .width(width)
    });
    let both = Direction::Both { vertical: Scrollbar::new(), horizontal: Scrollbar::new() };
    scrollable(table(columns, 0..rows.len()).padding_x(8).padding_y(4)).direction(both).width(Fill).height(Fill).into()
}

fn object(sheet: &ObjectSheet) -> Element<'_, Message> {
    let d = &sheet.description;
    let mut pages: Vec<&str> = Vec::new();
    if !d.columns.is_empty() {
        pages.push("Campos");
    }
    pages.extend(d.sections.iter().map(|s| s.title.as_str()));
    pages.push("DDL");
    if d.data_query.is_some() {
        pages.push("Datos");
    }
    let mut bar = row![].spacing(3);
    for page in pages {
        let choice = button(text(page).size(12)).padding([5, 10]).style(theme::quiet(sheet.page == page));
        bar = bar.push(choice.on_press(Message::Page(page.to_string())));
    }

    let body: Element<'_, Message> = match sheet.page.as_str() {
        "Campos" => {
            let headers = ["Campo", "Tipo", "Clave", "No nulo", "Por defecto"];
            let mut fields = column![row(headers
                .iter()
                .zip([220.0, 200.0, 60.0, 70.0, 300.0])
                .map(|(h, w)| text(*h).size(12).color(theme::MUTED).width(w).into()))]
            .spacing(5);
            for c in &d.columns {
                let key = if c.primary_key { "PK" } else if c.unique.is_some() { "UQ" } else { "" };
                fields = fields.push(row![
                    text(c.name.as_str()).size(12).width(220),
                    text(c.data_type.as_str()).size(12).width(200),
                    text(key).size(12).color(icons::YELLOW).width(60),
                    text(if c.not_null { "✓" } else { "" }).size(12).width(70),
                    text(c.default.as_deref().unwrap_or("")).size(12).width(300),
                ]);
            }
            scrollable(fields).width(Fill).height(Fill).into()
        }
        "DDL" => text_editor(&sheet.ddl)
            .font(Font::MONOSPACE)
            .size(12)
            .height(Fill)
            .on_action(Message::Ddl)
            .highlight_with::<highlight::Sql>(highlight::Settings(sheet.colors.clone()), highlight::format)
            .into(),
        "Datos" => match &sheet.data {
            Some(grid) => grid.view(Message::ObjectGrid),
            None => muted(if sheet.error.is_empty() { "Cargando…" } else { sheet.error.as_str() }),
        },
        page => match d.sections.iter().find(|s| s.title == page) {
            Some(s) => plain_table(&s.columns, &s.rows),
            None => space().into(),
        },
    };
    column![
        text(sheet.title.as_str()).size(17),
        horizontal(bar),
        container(body).height(Fill),
        row![
            quiet(icons::QUERY, "Abrir en consulta", Some(Message::UseSql(d.ddl.clone()))),
            space().width(Fill),
            primary(icons::CHECK, "Cerrar", Some(Message::CloseModal)),
        ]
        .spacing(8),
    ]
    .spacing(12)
    .width(940)
    .height(600)
    .into()
}

fn field<'a>(label: &'a str, value: &'a str, field: Field, secure: bool) -> Element<'a, Message> {
    row![
        text(label).size(13).width(150),
        text_input("", value).secure(secure).on_input(move |v| Message::Field(field, v)).padding(7).size(13),
    ]
    .spacing(10)
    .align_y(iced::Center)
    .into()
}

fn flag<'a>(label: &'a str, value: bool, flag: Flag) -> Element<'a, Message> {
    checkbox(value).label(label).on_toggle(move |v| Message::Flag(flag, v)).size(16).text_size(13).into()
}

fn connection(form: &Form) -> Element<'_, Message> {
    let p = &form.profile;
    let modes: Vec<String> = ["disable", "prefer", "require", "verify-full"].map(String::from).to_vec();
    let mut fields = column![
        field("Nombre del servidor", &p.host_alias, Field::HostAlias, false),
        field("Servidor", &p.host, Field::Host, false),
        field("Puerto", &form.port, Field::Port, false),
        field("Base de datos", &p.database, Field::Database, false),
        field("Usuario", &p.user, Field::User, false),
        field("Contraseña", &form.password, Field::Password, true),
        row![text("SSL").size(13).width(150), pick_list(modes, Some(p.ssl_mode.clone()), Message::Ssl).text_size(13)]
            .spacing(10),
        flag("Confirmar transacciones manualmente", p.manual_commit, Flag::ManualCommit),
        flag("Mostrar esquemas del sistema", p.show_system, Flag::ShowSystem),
        flag("Túnel SSH", p.ssh_enabled, Flag::Ssh),
    ]
    .spacing(9);
    if p.ssh_enabled {
        fields = fields
            .push(field("Servidor SSH", &p.ssh_host, Field::SshHost, false))
            .push(field("Puerto SSH", &form.ssh_port, Field::SshPort, false))
            .push(field("Usuario SSH", &p.ssh_user, Field::SshUser, false))
            .push(flag("Usar clave privada", p.ssh_use_key, Flag::SshUseKey))
            .push(field("Ruta de la clave", &p.ssh_key, Field::SshKey, false))
            .push(field("Contraseña o frase", &form.ssh_secret, Field::SshSecret, true))
            .push(flag("Aceptar servidores SSH nuevos", p.ssh_accept_new, Flag::SshAcceptNew));
    }
    column![
        text("Registro de la base de datos").size(17),
        muted("Una contraseña vacía conserva la guardada."),
        scrollable(container(fields).padding([0, 12])).height(iced::Shrink),
        row![
            space().width(Fill),
            quiet(icons::CROSS, "Cancelar", Some(Message::CloseModal)),
            quiet(icons::CHECK, "Guardar", Some(Message::Save(false))),
            primary(icons::PLAY, "Guardar y conectar", Some(Message::Save(true))),
        ]
        .spacing(8),
    ]
    .spacing(12)
    .width(520)
    .into()
}

fn modal(state: &State) -> Option<Element<'_, Message>> {
    Some(match &state.modal {
        Modal::None => return None,
        Modal::Connection(form) => connection(form),
        Modal::Remove(id) => {
            let name = state.profiles.iter().find(|p| p.id == *id).map_or("", |p| p.name.as_str());
            column![
                text(format!("¿Eliminar el registro «{name}»?")).size(16),
                row![
                    quiet(icons::CROSS, "Cancelar", Some(Message::CloseModal)),
                    primary(icons::TRASH, "Eliminar", Some(Message::Remove(*id))),
                ]
                .spacing(8),
            ]
            .spacing(16)
            .into()
        }
        Modal::Rename(name) => column![
            text("Nombre de la pestaña").size(16),
            text_input("Nombre", name).on_input(Message::RenameTab).on_submit(Message::RenameDone).padding(8),
            row![
                quiet(icons::CROSS, "Cancelar", Some(Message::CloseModal)),
                primary(icons::CHECK, "Guardar", Some(Message::RenameDone)),
            ]
            .spacing(8),
        ]
        .spacing(12)
        .width(320)
        .into(),
        Modal::Object(sheet) => object(sheet),
        Modal::History { search, entries } => {
            let mut list = column![].spacing(2);
            for h in entries.iter().take(200) {
                let title = format!("{} · {} · {} filas · {} ms", h.at, h.connection, h.rows, h.millis);
                let color = if h.error.is_some() { iced::color!(0xe0575b) } else { theme::MUTED };
                let sql: String = h.sql.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(110).collect();
                let entry = column![text(title).size(11).color(color), text(sql).size(12).font(Font::MONOSPACE)].spacing(2);
                list = list.push(
                    button(entry).width(Fill).style(theme::quiet(false)).on_press(Message::UseSql(h.sql.clone())),
                );
            }
            column![
                text("Historial").size(17),
                muted("Clic en una consulta para abrirla en una pestaña."),
                text_input("Buscar", search).on_input(Message::Search).padding(8),
                scrollable(list).height(360),
                row![space().width(Fill), primary(icons::CHECK, "Cerrar", Some(Message::CloseModal))],
            ]
            .spacing(12)
            .width(760)
            .into()
        }
    })
}
