//! `State`, `Message` y `update`. Las llamadas que bloquean van a hilos aparte.
use app_core::catalog::{Object, ObjectKind};
use crate::grid::{GridMsg, GridState};
use crate::highlight;
use app_core::engine::{self, Description, Engine, EngineError, Execution, Suggestions};
use app_core::store::{HistoryEntry, Profile, SavedTab};
use iced::widget::text_editor::{self, Action, Content, Edit, Motion};
use iced::Task;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Lo que representa una fila del árbol.
#[derive(Debug, Clone)]
pub enum Node {
    Database(i64),
    Schema(i64, String),
    Group(i64, String, ObjectKind),
    Object(i64, Object),
}

pub struct Tab {
    pub key: u64,
    pub title: String,
    pub content: Content,
    pub conn: Option<i64>,
    /// Mensajes de la última ejecución y si terminó con error.
    pub result: Option<(String, bool)>,
    pub grids: Vec<GridState>,
    pub shown: usize,
    /// Colores del texto actual.
    pub colors: highlight::Lines,
    pub running: bool,
}

impl Tab {
    pub fn sql(&self) -> String {
        self.content.text()
    }

    pub fn set_text(&mut self, text: &str) {
        self.content = Content::with_text(text);
        self.colors = highlight::lines(text);
    }

    /// El texto antes y después del cursor.
    fn halves(&self) -> (String, String) {
        let text = self.content.text();
        let position = self.content.cursor().position;
        let start: usize = text.split('\n').take(position.line).map(|l| l.len() + 1).sum();
        let mut at = (start + position.column).min(text.len());
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        let (before, after) = text.split_at(at);
        (before.to_string(), after.to_string())
    }

    fn edit(&mut self, edit: Edit) {
        self.content.perform(Action::Edit(edit));
    }

    /// Borra `remove` caracteres, escribe `insert` y retrocede `back`.
    fn replace(&mut self, remove: usize, insert: &str, back: u32) {
        for _ in 0..remove {
            self.edit(Edit::Backspace);
        }
        self.edit(Edit::Paste(Arc::new(insert.to_string())));
        for _ in 0..back {
            self.content.perform(Action::Move(Motion::Left));
        }
        self.colors = highlight::lines(&self.sql());
    }
}

/// El formulario de registro; los puertos se editan como texto.
#[derive(Debug, Clone)]
pub struct Form {
    pub profile: Profile,
    pub port: String,
    pub ssh_port: String,
    pub password: String,
    pub ssh_secret: String,
}

#[derive(Debug, Clone, Copy)]
pub enum Field {
    HostAlias,
    Host,
    Port,
    Database,
    User,
    Password,
    SshHost,
    SshPort,
    SshUser,
    SshKey,
    SshSecret,
}

#[derive(Debug, Clone, Copy)]
pub enum Flag {
    ManualCommit,
    ShowSystem,
    Ssh,
    SshUseKey,
    SshAcceptNew,
}

pub enum Modal {
    None,
    Connection(Box<Form>),
    Remove(i64),
    Object(Box<ObjectSheet>),
    History { search: String, entries: Vec<HistoryEntry> },
    Rename(String),
}

/// La ficha de un objeto y la pestaña que se ve.
pub struct ObjectSheet {
    pub conn: i64,
    pub title: String,
    pub description: Description,
    pub ddl: Content,
    pub colors: highlight::Lines,
    pub page: String,
    pub data: Option<GridState>,
    pub error: String,
}

/// Las sugerencias abiertas y la marcada.
pub struct Popup {
    pub suggestions: Suggestions,
    pub chosen: usize,
    /// Se abrió con Ctrl+Espacio (lista objetos).
    list: bool,
}

#[derive(Debug, Clone)]
pub enum Message {
    Filter(String),
    Press(Node),
    Activate(Node),
    Register,
    Edit,
    AskRemove,
    Remove(i64),
    Connect,
    Disconnect,
    Connected(i64, Result<(String, Vec<String>), String>),
    Objects(i64, String, Result<Vec<Object>, String>),
    Described(i64, String, Result<Description, String>),
    Page(String),
    Data(Result<Execution, String>),
    Grid(GridMsg),
    ObjectGrid(GridMsg),
    Complete,
    Choose(usize),
    MoveChoice(bool),
    Accept,
    Dismiss,
    Field(Field, String),
    Flag(Flag, bool),
    Ssl(String),
    Save(bool),
    CloseModal,
    SelectTab(u64),
    NewTab,
    CloseTab(u64),
    RenameTab(String),
    RenameDone,
    Editor(text_editor::Action),
    Ddl(text_editor::Action),
    Target(Choice),
    Run,
    Ran(u64, Result<Execution, String>),
    Cancel,
    Format,
    Finish(bool),
    Done(Result<String, String>),
    Result(usize),
    OpenHistory,
    Search(String),
    UseSql(String),
    Quit,
}

/// Una base conectada, para la lista «Ejecutar en».
#[derive(Debug, Clone, PartialEq)]
pub struct Choice(pub i64, pub String);

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}

pub struct State {
    engine: Arc<Engine>,
    pub profiles: Vec<Profile>,
    pub connected: HashSet<i64>,
    pub schemas: HashMap<i64, Vec<String>>,
    pub objects: HashMap<(i64, String), Vec<Object>>,
    /// Ramas desplegadas.
    pub open: HashSet<String>,
    pub selected: Option<i64>,
    pub filter: String,
    pub tabs: Vec<Tab>,
    pub active: u64,
    pub modal: Modal,
    pub popup: Option<Popup>,
    /// Último clic en el árbol, para reconocer el doble clic.
    last_press: Option<(String, Instant)>,
    pub recent: Vec<i64>,
    pub status: String,
    next_key: u64,
}

/// Ejecuta en un hilo aparte una llamada bloqueante del núcleo.
fn background<T: Send + 'static>(
    engine: &Arc<Engine>,
    work: impl FnOnce(&Engine) -> Result<T, EngineError> + Send + 'static,
    then: impl Fn(Result<T, String>) -> Message + Send + 'static,
) -> Task<Message> {
    let engine = engine.clone();
    let (sender, receiver) = iced::futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        // Solo falla si la aplicación ya se está cerrando.
        let _ = sender.send(work(&engine).map_err(|e| e.to_string()));
    });
    Task::perform(receiver, move |r| then(r.unwrap_or_else(|_| Err("La operación se interrumpió".into()))))
}

fn tree_key(node: &Node) -> String {
    match node {
        Node::Database(id) => id.to_string(),
        Node::Schema(id, schema) => format!("{id}/{schema}"),
        Node::Group(id, schema, kind) => format!("{id}/{schema}/{kind:?}"),
        Node::Object(..) => String::new(),
    }
}

impl State {
    pub fn new(engine: Arc<Engine>) -> Self {
        let mut state = Self {
            engine,
            profiles: Vec::new(),
            connected: HashSet::new(),
            schemas: HashMap::new(),
            objects: HashMap::new(),
            open: HashSet::new(),
            selected: None,
            filter: String::new(),
            tabs: Vec::new(),
            active: 0,
            modal: Modal::None,
            popup: None,
            last_press: None,
            recent: Vec::new(),
            status: "Doble clic en una conexión para abrirla".into(),
            next_key: 0,
        };
        state.reload();
        match state.engine.tabs() {
            Ok(saved) => {
                for tab in saved {
                    let key = state.push_tab(tab.title, tab.sql, tab.conn);
                    if tab.active {
                        state.active = key;
                    }
                }
            }
            Err(e) => state.status = e.to_string(),
        }
        state.show_something();
        state
    }

    fn reload(&mut self) {
        match self.engine.profiles() {
            Ok(list) => self.profiles = list,
            Err(e) => self.status = e.to_string(),
        }
        self.recent = self.engine.recent().unwrap_or_default();
    }

    fn push_tab(&mut self, title: String, sql: String, conn: Option<i64>) -> u64 {
        self.next_key += 1;
        let content = Content::with_text(&sql);
        let colors = highlight::lines(&sql);
        let (key, grids) = (self.next_key, Vec::new());
        self.tabs.push(Tab { key, title, content, conn, result: None, grids, shown: 0, colors, running: false });
        self.next_key
    }

    fn new_tab(&mut self, conn: Option<i64>, sql: String) {
        let number = self.tabs.iter().filter_map(|t| t.title.parse::<u32>().ok()).max().unwrap_or(0) + 1;
        self.active = self.push_tab(number.to_string(), sql, conn);
    }

    /// Las pestañas de bases cerradas se conservan, pero no se muestran.
    pub fn visible(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.iter().filter(|t| t.conn.is_none_or(|c| self.connected.contains(&c)))
    }

    pub fn current(&self) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.key == self.active)
    }

    fn current_mut(&mut self) -> Option<&mut Tab> {
        let key = self.active;
        self.tabs.iter_mut().find(|t| t.key == key)
    }

    /// Deja activa una pestaña visible, creando una si no queda ninguna.
    fn show_something(&mut self) {
        if self.visible().any(|t| t.key == self.active) {
            return;
        }
        let first = self.visible().next().map(|t| t.key);
        match first {
            Some(key) => self.active = key,
            None => self.new_tab(None, String::new()),
        }
    }

    pub fn targets(&self) -> Vec<Choice> {
        let connected = self.profiles.iter().filter(|p| self.connected.contains(&p.id));
        connected.map(|p| Choice(p.id, p.name.clone())).collect()
    }

    fn save_tabs(&mut self) {
        let kept = self.tabs.iter().filter(|t| t.conn.is_some() || !t.sql().trim().is_empty());
        let tabs = kept.map(|t| SavedTab {
            title: t.title.clone(),
            sql: t.sql(),
            conn: t.conn,
            active: t.key == self.active,
        });
        if let Err(e) = self.engine.save_tabs(tabs.collect()) {
            self.status = e.to_string();
        }
    }

    fn connect(&mut self, id: i64) -> Task<Message> {
        if self.connected.contains(&id) {
            return Task::none();
        }
        self.status = "Conectando…".into();
        background(&self.engine, move |e| Ok((e.connect(id)?, e.schemas(id)?)), move |r| Message::Connected(id, r))
    }

    fn disconnect(&mut self, id: i64) {
        self.save_tabs();
        self.engine.disconnect(id);
        self.connected.remove(&id);
        self.schemas.remove(&id);
        self.objects.retain(|k, _| k.0 != id);
        self.status = "Desconectado".into();
        self.show_something();
    }

    fn load_objects(&mut self, id: i64, schema: String) -> Task<Message> {
        if self.objects.contains_key(&(id, schema.clone())) {
            return Task::none();
        }
        let name = schema.clone();
        background(&self.engine, move |e| e.objects(id, name), move |r| Message::Objects(id, schema.clone(), r))
    }

    fn edit(&mut self, id: i64) {
        let profile = self.profiles.iter().find(|p| p.id == id).cloned().unwrap_or_else(engine::new_profile);
        self.modal = Modal::Connection(Box::new(Form {
            port: profile.port.to_string(),
            ssh_port: profile.ssh_port.to_string(),
            password: String::new(),
            ssh_secret: String::new(),
            profile,
        }));
    }

    fn save(&mut self, connect: bool) -> Task<Message> {
        let Modal::Connection(form) = &self.modal else { return Task::none() };
        let (Ok(port), Ok(ssh_port)) = (form.port.parse::<u16>(), form.ssh_port.parse::<u16>()) else {
            self.status = "El puerto no es un número válido".into();
            return Task::none();
        };
        let profile = Profile { port, ssh_port, ..form.profile.clone() };
        match self.engine.save_profile(profile, form.password.clone(), form.ssh_secret.clone()) {
            Ok(id) => {
                self.modal = Modal::None;
                self.selected = Some(id);
                self.status = "Conexión guardada".into();
                self.reload();
                if connect {
                    self.disconnect(id);
                    return self.connect(id);
                }
            }
            Err(e) => self.status = e.to_string(),
        }
        Task::none()
    }

    /// Ejecuta lo seleccionado o, si no hay selección, todo el texto.
    fn run(&mut self) -> Task<Message> {
        let connected = self.connected.clone();
        let Some(tab) = self.current_mut() else { return Task::none() };
        if tab.running {
            return Task::none();
        }
        let Some(conn) = tab.conn.filter(|c| connected.contains(c)) else {
            self.status = "Primero conéctese a una base de datos".into();
            return Task::none();
        };
        if tab.grids.iter().any(GridState::is_editing) {
            self.status = "Confirme o cancele la fila en edición antes de ejecutar otra consulta".into();
            return Task::none();
        }
        let text = tab.content.selection().filter(|s| !s.is_empty()).unwrap_or_else(|| tab.sql());
        if text.trim().is_empty() {
            return Task::none();
        }
        tab.running = true;
        let key = tab.key;
        self.status = "Ejecutando…".into();
        self.save_tabs();
        background(&self.engine, move |e| e.execute(conn, text), move |r| Message::Ran(key, r))
    }

    fn editor_action(&mut self, action: Action) {
        let typed = match &action {
            Action::Edit(Edit::Insert(c)) => Some(*c),
            _ => None,
        };
        let edited = action.is_edit();
        let Some(tab) = self.current_mut() else { return };
        tab.content.perform(action);
        if edited {
            tab.colors = highlight::lines(&tab.sql());
        }
        match typed {
            // Tras un espacio se aplican las plantillas de teclado.
            Some(' ') => {
                let (before, after) = self.current().map(Tab::halves).unwrap_or_default();
                if let Some(change) = self.engine.expand(before, after) {
                    if let Some(tab) = self.current_mut() {
                        tab.replace(change.remove as usize, &change.insert, change.back);
                    }
                }
                self.popup = None;
            }
            Some('.') => self.suggest(false),
            _ if edited && self.popup.is_some() => {
                let list = self.popup.as_ref().is_some_and(|p| p.list);
                self.suggest(list);
            }
            _ => self.popup = None,
        }
    }

    fn suggest(&mut self, list: bool) {
        let found = self.current().and_then(|t| {
            let (before, after) = t.halves();
            self.engine.complete(t.conn?, before, after, list)
        });
        self.popup = found.map(|suggestions| Popup { suggestions, chosen: 0, list });
    }

    fn accept(&mut self) {
        let Some(popup) = self.popup.take() else { return };
        let Some(item) = popup.suggestions.items.get(popup.chosen) else { return };
        let remove = popup.suggestions.prefix.chars().count();
        if let Some(tab) = self.current_mut() {
            tab.replace(remove, &item.insert, item.back);
        }
    }

    fn history(&mut self, search: String) {
        match self.engine.history(search.clone()) {
            Ok(entries) => self.modal = Modal::History { search, entries },
            Err(e) => self.status = e.to_string(),
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Filter(text) => self.filter = text,
            Message::Press(node) => {
                let identity = format!("{node:?}");
                let twice = self
                    .last_press
                    .take()
                    .is_some_and(|(last, at)| last == identity && at.elapsed() < Duration::from_millis(450));
                if twice && matches!(node, Node::Database(_) | Node::Object(..)) {
                    return self.update(Message::Activate(node));
                }
                self.last_press = Some((identity, Instant::now()));
                let key = tree_key(&node);
                match node {
                    // Un segundo clic sobre la base marcada la pliega.
                    Node::Database(id) => {
                        if self.selected == Some(id) && !self.open.remove(&key) {
                            self.open.insert(key);
                        }
                        self.selected = Some(id);
                    }
                    Node::Schema(id, schema) => {
                        if !self.open.remove(&key) {
                            self.open.insert(key);
                            return self.load_objects(id, schema);
                        }
                    }
                    Node::Group(..) => {
                        if !self.open.remove(&key) {
                            self.open.insert(key);
                        }
                    }
                    Node::Object(..) => {}
                }
            }
            Message::Activate(Node::Database(id)) => return self.connect(id),
            Message::Activate(Node::Object(id, object)) => {
                let title = format!("{}.{}", object.schema, object.name);
                return background(&self.engine, move |e| e.describe(id, object), move |r| Message::Described(id, title.clone(), r));
            }
            Message::Activate(_) => {}
            Message::Register => self.edit(0),
            Message::Edit => {
                if let Some(id) = self.selected {
                    self.edit(id);
                }
            }
            Message::AskRemove => {
                if let Some(id) = self.selected {
                    self.modal = Modal::Remove(id);
                }
            }
            Message::Remove(id) => {
                self.disconnect(id);
                self.modal = Modal::None;
                match self.engine.delete_profile(id) {
                    Ok(()) => {
                        self.selected = None;
                        self.status = "Registro eliminado".into();
                        self.reload();
                    }
                    Err(e) => self.status = e.to_string(),
                }
            }
            Message::Connect => {
                if let Some(id) = self.selected {
                    return self.connect(id);
                }
            }
            Message::Disconnect => {
                if let Some(id) = self.selected {
                    self.disconnect(id);
                }
            }
            Message::Connected(id, Ok((version, schemas))) => {
                self.connected.insert(id);
                self.schemas.insert(id, schemas);
                self.open.insert(id.to_string());
                self.open.insert(format!("{id}/public"));
                self.status = format!("Conectado a PostgreSQL {version}");
                self.recent = self.engine.recent().unwrap_or_default();
                // Sobra la pestaña vacía que se creó al arrancar.
                if self.tabs.iter().any(|t| t.conn == Some(id)) {
                    self.tabs.retain(|t| t.conn.is_some() || !t.sql().trim().is_empty());
                }
                // Se vuelven a ver las pestañas de esta base.
                if let Some(own) = self.tabs.iter().find(|t| t.conn == Some(id)).map(|t| t.key) {
                    self.active = own;
                } else if let Some(tab) = self.current_mut().filter(|t| t.conn.is_none()) {
                    tab.conn = Some(id);
                } else {
                    self.new_tab(Some(id), String::new());
                }
                return self.load_objects(id, "public".into());
            }
            Message::Connected(id, Err(e)) => {
                self.status = e;
                // Se ofrece corregir los datos (por ejemplo la contraseña).
                self.edit(id);
            }
            Message::Objects(id, schema, Ok(list)) => {
                self.objects.insert((id, schema), list);
            }
            Message::Described(conn, title, Ok(description)) => {
                let ddl = Content::with_text(&description.ddl);
                let colors = highlight::lines(&description.ddl);
                let page = if description.columns.is_empty() { "DDL" } else { "Campos" }.to_string();
                let sheet = ObjectSheet { conn, title, description, ddl, colors, page, data: None, error: String::new() };
                self.modal = Modal::Object(Box::new(sheet));
            }
            Message::Objects(_, _, Err(e)) | Message::Described(_, _, Err(e)) => self.status = e,
            Message::Page(page) => {
                let Modal::Object(sheet) = &mut self.modal else { return Task::none() };
                sheet.page = page;
                if sheet.page == "Datos" && sheet.data.is_none() {
                    if let Some(query) = sheet.description.data_query.clone() {
                        let conn = sheet.conn;
                        return background(&self.engine, move |e| e.preview(conn, query), Message::Data);
                    }
                }
            }
            Message::Data(outcome) => {
                if let Modal::Object(sheet) = &mut self.modal {
                    match outcome {
                        Ok(run) if !run.failed => sheet.data = run.results.into_iter().next().map(|g| GridState::new(sheet.conn, g)),
                        Ok(run) => sheet.error = run.messages,
                        Err(e) => sheet.error = e,
                    }
                }
            }
            Message::Grid(m) => {
                let engine = self.engine.clone();
                if let Some(grid) = self.current_mut().and_then(|t| t.grids.get_mut(t.shown)) {
                    return grid.update(m, &engine).map(Message::Grid);
                }
            }
            Message::ObjectGrid(m) => {
                let engine = self.engine.clone();
                if let Modal::Object(sheet) = &mut self.modal {
                    if let Some(grid) = &mut sheet.data {
                        return grid.update(m, &engine).map(Message::ObjectGrid);
                    }
                }
            }
            Message::Complete => self.suggest(true),
            Message::Choose(index) => {
                if let Some(popup) = &mut self.popup {
                    popup.chosen = index;
                }
                self.accept();
            }
            Message::MoveChoice(down) => {
                if let Some(popup) = &mut self.popup {
                    let count = popup.suggestions.items.len();
                    popup.chosen = (popup.chosen + if down { 1 } else { count - 1 }) % count;
                }
            }
            Message::Accept => self.accept(),
            Message::Dismiss => self.popup = None,
            Message::Field(field, value) => {
                if let Modal::Connection(f) = &mut self.modal {
                    let p = &mut f.profile;
                    *match field {
                        Field::HostAlias => &mut p.host_alias,
                        Field::Host => &mut p.host,
                        Field::Port => &mut f.port,
                        Field::Database => &mut p.database,
                        Field::User => &mut p.user,
                        Field::Password => &mut f.password,
                        Field::SshHost => &mut p.ssh_host,
                        Field::SshPort => &mut f.ssh_port,
                        Field::SshUser => &mut p.ssh_user,
                        Field::SshKey => &mut p.ssh_key,
                        Field::SshSecret => &mut f.ssh_secret,
                    } = value;
                }
            }
            Message::Flag(flag, on) => {
                if let Modal::Connection(f) = &mut self.modal {
                    let p = &mut f.profile;
                    *match flag {
                        Flag::ManualCommit => &mut p.manual_commit,
                        Flag::ShowSystem => &mut p.show_system,
                        Flag::Ssh => &mut p.ssh_enabled,
                        Flag::SshUseKey => &mut p.ssh_use_key,
                        Flag::SshAcceptNew => &mut p.ssh_accept_new,
                    } = on;
                }
            }
            Message::Ssl(mode) => {
                if let Modal::Connection(f) = &mut self.modal {
                    f.profile.ssl_mode = mode;
                }
            }
            Message::Save(connect) => return self.save(connect),
            Message::CloseModal => {
                if matches!(&self.modal, Modal::Object(s) if s.data.as_ref().is_some_and(GridState::is_editing)) {
                    self.status = "Confirme o cancele la fila en edición".into();
                } else {
                    self.modal = Modal::None;
                }
            }
            Message::SelectTab(key) => {
                self.popup = None;
                // Un segundo clic sobre la pestaña activa la renombra.
                if key == self.active {
                    self.modal = Modal::Rename(self.current().map(|t| t.title.clone()).unwrap_or_default());
                }
                self.active = key;
            }
            Message::NewTab => {
                let conn = self.current().and_then(|t| t.conn).or_else(|| self.connected.iter().next().copied());
                self.new_tab(conn, String::new());
            }
            Message::CloseTab(key) => {
                self.tabs.retain(|t| t.key != key);
                self.show_something();
                self.save_tabs();
            }
            Message::RenameTab(name) => self.modal = Modal::Rename(name),
            Message::RenameDone => {
                if let Modal::Rename(name) = std::mem::replace(&mut self.modal, Modal::None) {
                    if let Some(tab) = self.current_mut().filter(|_| !name.trim().is_empty()) {
                        tab.title = name;
                        self.save_tabs();
                    }
                }
            }
            Message::Editor(action) => self.editor_action(action),
            // El DDL solo se lee y se selecciona.
            Message::Ddl(action) => {
                if let Modal::Object(sheet) = &mut self.modal {
                    if !action.is_edit() {
                        sheet.ddl.perform(action);
                    }
                }
            }
            Message::Target(choice) => {
                if let Some(tab) = self.current_mut() {
                    tab.conn = Some(choice.0);
                }
            }
            Message::Run if matches!(self.modal, Modal::None) => return self.run(),
            Message::Run => {}
            Message::Ran(key, outcome) => {
                if let Some(tab) = self.tabs.iter_mut().find(|t| t.key == key) {
                    tab.running = false;
                    let conn = tab.conn.unwrap_or_default();
                    match outcome {
                        Ok(run) => {
                            self.status = if run.failed { "La consulta terminó con error" } else { "Correcto" }.into();
                            tab.result = Some((run.messages, run.failed));
                            tab.grids =
                                run.results.into_iter().filter(|g| !g.columns.is_empty()).map(|g| GridState::new(conn, g)).collect();
                            tab.shown = tab.grids.len().saturating_sub(1);
                        }
                        Err(e) => self.status = e,
                    }
                }
            }
            Message::Cancel => {
                if let Some(conn) = self.current().and_then(|t| t.conn) {
                    return background(&self.engine, move |e| e.cancel(conn).map(|_| "Cancelación enviada".into()), Message::Done);
                }
            }
            Message::Finish(commit) => {
                if let Some(conn) = self.current().and_then(|t| t.conn) {
                    let work = move |e: &Engine| {
                        if commit { e.commit(conn)? } else { e.rollback(conn)? }
                        Ok(if commit { "Transacción confirmada" } else { "Transacción revertida" }.to_string())
                    };
                    return background(&self.engine, work, Message::Done);
                }
            }
            Message::Done(Ok(text) | Err(text)) => self.status = text,
            Message::Format => {
                if let Some(tab) = self.current_mut() {
                    let text = engine::format_sql(tab.sql());
                    tab.set_text(&text);
                }
            }
            Message::Result(index) => {
                if let Some(tab) = self.current_mut() {
                    tab.shown = index;
                }
            }
            Message::OpenHistory => self.history(String::new()),
            Message::Search(text) => self.history(text),
            Message::UseSql(sql) => {
                self.modal = Modal::None;
                let conn = self.current().and_then(|t| t.conn);
                self.new_tab(conn, sql);
            }
            Message::Quit => {
                self.save_tabs();
                return iced::exit();
            }
        }
        Task::none()
    }
}
