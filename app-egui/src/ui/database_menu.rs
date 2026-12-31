//! Menú «Base de datos»: registro, conexión, creación y borrado de bases.
use crate::core::i18n::{fill, tr};
use crate::core::admin::TEMPLATES;
use super::icons::{self, Glyph};
use super::{
    script::{After, Script},
    tree::server_heading,
    App,
};
use crate::core::{
    db::{describe, Session},
    sql,
    store::{HistoryEntry, Profile, ServerKey},
};
use eframe::egui::{self, Key, KeyboardShortcut, Modifiers};

const REGISTER: KeyboardShortcut = KeyboardShortcut::new(Modifiers::ALT.plus(Modifiers::SHIFT), Key::R);
const UNREGISTER: KeyboardShortcut = KeyboardShortcut::new(Modifiers::ALT.plus(Modifiers::SHIFT), Key::U);
// Ctrl/Cmd+C es «copiar», así que no se usa C para conectar.
const CONNECT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::K);
const DISCONNECT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::SHIFT), Key::D);

/// Ventana abierta desde el menú, a la espera de confirmación.
pub enum Prompt {
    Unregister(Profile),
    RemoveServer(ServerKey),
    Create { profile: Profile, name: String, register: bool },
    Drop { profile: Profile, typed: String },
}

#[derive(Clone, Copy)]
enum Command {
    Register,
    Info,
    Unregister,
    RemoveServer,
    Manage,
    Connect,
    Disconnect,
    DisconnectAll,
    Create,
    Drop,
    New(usize),
    NewTable,
    Activity,
    Roles,
    Maintain(&'static str),
}

impl App {
    /// La base seleccionada en el árbol o, si no hay, la activa.
    fn current(&self) -> Option<Profile> {
        self.tree.selected.and_then(|id| self.profile(id)).or_else(|| self.active.and_then(|id| self.profile(id))).cloned()
    }

    pub(super) fn database_menu(&mut self, ui: &mut egui::Ui) {
        let current = self.current();
        let some = current.is_some();
        let linked = current.as_ref().is_some_and(|p| self.links.contains_key(&p.id));
        let ready = current.as_ref().is_some_and(|p| self.session(p.id).is_some());
        let mut chosen = None;
        let menu = ui.menu_button(icons::padded(tr("Base de datos")), |ui| {
            ui.set_min_width(300.0);
            let mut item = |ui: &mut egui::Ui, enabled: bool, text: &str, key: Option<KeyboardShortcut>, c: Command| {
                let mut button = egui::Button::new(text);
                if let Some(key) = key {
                    button = button.shortcut_text(ui.ctx().format_shortcut(&key));
                }
                if ui.add_enabled(enabled, button).clicked() {
                    chosen = Some(c);
                    ui.close_menu();
                }
            };
            item(ui, true, tr("Registrar base de datos…"), Some(REGISTER), Command::Register);
            item(ui, some, tr("Información del registro…"), None, Command::Info);
            item(ui, some, tr("Quitar registro de la base"), Some(UNREGISTER), Command::Unregister);
            item(ui, some, tr("Quitar servidor"), None, Command::RemoveServer);
            item(ui, !self.profiles.is_empty(), tr("Administrador de registros"), None, Command::Manage);
            ui.separator();
            item(ui, some && !linked, tr("Conectar a la base"), Some(CONNECT), Command::Connect);
            item(ui, linked, tr("Desconectar de la base"), Some(DISCONNECT), Command::Disconnect);
            item(ui, !self.links.is_empty(), tr("Desconectar todas"), None, Command::DisconnectAll);
            ui.separator();
            item(ui, some, tr("Crear base de datos…"), None, Command::Create);
            item(ui, some, tr("Eliminar base de datos…"), None, Command::Drop);
            ui.separator();
            ui.add_enabled_ui(ready, |ui| {
                ui.menu_button(tr("Nuevo objeto"), |ui| {
                    if ui.button(tr("Tabla (formulario)…")).clicked() {
                        chosen = Some(Command::NewTable);
                        ui.close_menu();
                    }
                    ui.separator();
                    for (i, (name, _)) in TEMPLATES.iter().enumerate() {
                        if ui.button(tr(name)).clicked() {
                            chosen = Some(Command::New(i));
                            ui.close_menu();
                        }
                    }
                })
                .response
                .on_disabled_hover_text(tr("Conecte una base de datos"));
                ui.separator();
                for (text, command) in [
                    (tr("Usuarios y grupos…"), Command::Roles),
                    (tr("Actividad y bloqueos…"), Command::Activity),
                    (tr("Analizar estadísticas (ANALYZE)…"), Command::Maintain("ANALYZE")),
                    (tr("Limpiar y analizar (VACUUM)…"), Command::Maintain("VACUUM (ANALYZE)")),
                ] {
                    if ui.button(text).clicked() {
                        chosen = Some(command);
                        ui.close_menu();
                    }
                }
            });
        });
        icons::decorate(ui, &menu.response, Glyph::Database);
        if let Some(command) = chosen {
            self.run_command(command);
        }
    }

    pub(super) fn database_shortcuts(&mut self, ctx: &egui::Context) {
        for (key, command) in [
            (REGISTER, Command::Register),
            (UNREGISTER, Command::Unregister),
            (CONNECT, Command::Connect),
            (DISCONNECT, Command::Disconnect),
        ] {
            if ctx.input_mut(|i| i.consume_shortcut(&key)) {
                self.run_command(command);
            }
        }
    }

    fn run_command(&mut self, command: Command) {
        match command {
            Command::Register => return self.open_wizard(None),
            Command::DisconnectAll => {
                let ids: Vec<i64> = self.links.keys().copied().collect();
                return ids.into_iter().for_each(|id| self.disconnect(id));
            }
            Command::Manage => {
                let key = self.current().map(|p| p.server_key());
                return self.open_manager(key);
            }
            _ => {}
        }
        let Some(p) = self.current() else { return };
        match command {
            Command::Info => self.edit_connection(p),
            Command::Unregister => self.prompt = Some(Prompt::Unregister(p)),
            Command::RemoveServer => self.prompt = Some(Prompt::RemoveServer(p.server_key())),
            Command::Connect => self.connect(p.id),
            Command::Disconnect => self.disconnect(p.id),
            Command::Create => {
                self.prompt = Some(Prompt::Create { profile: p, name: String::new(), register: true });
            }
            Command::Drop => self.prompt = Some(Prompt::Drop { profile: p, typed: String::new() }),
            Command::New(i) => {
                let (name, text) = TEMPLATES[i];
                self.editor.open(tr(name).to_string(), text.to_string(), Some(p.id));
            }
            Command::NewTable => self.new_table(p.id),
            Command::Activity => self.open_activity(p.id),
            Command::Roles => self.open_roles(p.id),
            Command::Maintain(statement) => {
                let mut script = Script::new(p.id, tr("Mantenimiento de la base"), vec![statement.into()], After::Schema);
                script.transactional = false;
                self.review(script);
            }
            Command::Register | Command::Manage | Command::DisconnectAll => {}
        }
    }

    /// Ejecuta CREATE o DROP DATABASE desde `via` y lo anota en el historial.
    fn run_on_server(&mut self, via: Profile, statement: String, done: impl FnOnce(&mut App) + Send + 'static) {
        let secrets = self.secrets(via.id);
        let Some(secrets) = self.report(secrets) else { return };
        self.working = true;
        self.status = tr("Ejecutando en el servidor…").into();
        let (connection, database) = (via.name.clone(), via.database.clone());
        let text = statement.clone();
        self.spawn(
            async move {
                let session = Session::open(via, secrets.database, secrets.ssh).await?;
                session.meta.batch_execute(&text).await.map_err(describe)
            },
            move |app, result: anyhow::Result<()>| {
                app.working = false;
                let logged = app.store.add_history(&HistoryEntry {
                    at: String::new(),
                    connection,
                    database,
                    sql: statement,
                    millis: 0,
                    rows: 0,
                    error: result.as_ref().err().map(|e| format!("{e:#}")),
                });
                app.report(logged);
                if app.report(result).is_some() {
                    done(app);
                }
            },
        );
    }

    fn create_database(&mut self, profile: Profile, name: String, register: bool) {
        let statement = format!("CREATE DATABASE {}", sql::ident(&name));
        let template = profile.clone();
        self.run_on_server(profile, statement, move |app| {
            app.status = fill(tr("Base de datos «{}» creada"), &[&name]);
            if !register {
                return;
            }
            let secrets = app.secrets(template.id);
            let Some(secrets) = app.report(secrets) else { return };
            let new = Profile { id: 0, database: name, autoconnect: false, ..template };
            let saved = app.store.save_profile(&new);
            let Some(id) = app.report(saved) else { return };
            // En memoria; para guardarla en el llavero, edite el registro.
            app.passwords.insert(id, secrets);
            app.reload_profiles();
            app.tree.selected = Some(id);
            app.connect(id);
        });
    }

    fn drop_database(&mut self, profile: Profile) {
        let database = profile.database.clone();
        let key = profile.server_key();
        // No se puede eliminar la base a la que se está conectado.
        let other = if database == "postgres" { "template1" } else { "postgres" };
        let via = Profile { database: other.into(), ..profile.clone() };
        let registered: Vec<i64> = self
            .profiles
            .iter()
            .filter(|p| p.server_key() == key && p.database == database)
            .map(|p| p.id)
            .collect();
        for &id in &registered {
            self.disconnect(id);
        }
        let statement = format!("DROP DATABASE {}", sql::ident(&database));
        self.run_on_server(via, statement, move |app| {
            for id in registered {
                app.unregister(id);
            }
            app.status = fill(tr("Base de datos «{}» eliminada"), &[&database]);
        });
    }

    pub(super) fn prompt_ui(&mut self, ctx: &egui::Context) {
        let Some(mut prompt) = self.prompt.take() else { return };
        let title = match &prompt {
            Prompt::Unregister(_) => tr("Quitar registro"),
            Prompt::RemoveServer(_) => tr("Quitar servidor"),
            Prompt::Create { .. } => tr("Crear base de datos"),
            Prompt::Drop { .. } => tr("Eliminar base de datos"),
        };
        let server = |app: &App, key: &ServerKey| {
            let list: Vec<Profile> = app.profiles.iter().filter(|p| &p.server_key() == key).cloned().collect();
            (server_heading(key, &list), list)
        };
        let (mut open, mut accept, mut cancel) = (true, false, false);
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(440.0);
                let (action, ready) = match &mut prompt {
                    Prompt::Unregister(p) => {
                        ui.label(fill(tr("¿Quitar «{}» de la lista y sus contraseñas guardadas?"), &[&p.name]));
                        ui.weak(tr("La base de datos no se borra del servidor."));
                        (tr("Quitar"), true)
                    }
                    Prompt::RemoveServer(key) => {
                        let (heading, list) = server(self, key);
                        ui.label(fill(tr("¿Quitar de la lista {} y sus {} registros?"), &[&heading, &list.len()]));
                        ui.weak(tr("Las bases de datos no se borran del servidor."));
                        (tr("Quitar"), true)
                    }
                    Prompt::Create { profile, name, register } => {
                        ui.label(fill(tr("Servidor: {}"), &[&server(self, &profile.server_key()).0]));
                        ui.horizontal(|ui| {
                            ui.label(tr("Nombre"));
                            ui.text_edit_singleline(name);
                        });
                        ui.checkbox(register, tr("Registrarla y conectar"));
                        (tr("Crear"), !name.trim().is_empty())
                    }
                    Prompt::Drop { profile, typed } => {
                        ui.colored_label(
                            ui.visuals().error_fg_color,
                            fill(tr("Se borrará «{}» de {} con todos sus datos. No se puede deshacer."), &[&profile.database, &server(self, &profile.server_key()).0]),
                        );
                        ui.label(tr("Escriba el nombre de la base para confirmar:"));
                        ui.text_edit_singleline(typed);
                        (tr("Eliminar definitivamente"), *typed == profile.database)
                    }
                };
                ui.separator();
                ui.horizontal(|ui| {
                    accept = ui.add_enabled(ready && !self.working, egui::Button::new(action)).clicked();
                    cancel = ui.button(tr("Cancelar")).clicked();
                });
            });
        if accept {
            match prompt {
                Prompt::Unregister(p) => {
                    if self.unregister(p.id) {
                        self.status = tr("Registro eliminado").into();
                    }
                }
                Prompt::RemoveServer(key) => {
                    for p in server(self, &key).1 {
                        self.unregister(p.id);
                    }
                }
                Prompt::Create { profile, name, register } => {
                    self.create_database(profile, name.trim().to_string(), register);
                }
                Prompt::Drop { profile, .. } => self.drop_database(profile),
            }
        } else if open && !cancel {
            self.prompt = Some(prompt);
        }
    }
}
