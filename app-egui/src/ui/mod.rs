//! Interfaz gráfica. Las operaciones de red se ejecutan en tokio y devuelven
//! un cierre que actualiza el estado en el hilo de la interfaz.
use crate::core::i18n::{tr};
mod code;
mod colors;
mod config;
mod connections;
mod data_editor;
mod data_view;
mod templates_ui;
mod database_menu;
mod extras;
mod writing;
mod designer;
mod diagram_view;
mod editor;
mod forms;
mod grid;
mod icons;
#[cfg(target_os = "macos")]
mod macmenu;
mod palette;
mod theme;
mod toast;
mod manager;
mod object;
mod roles;
mod routine;
mod sequence;
mod script;
mod server;
mod tools;
mod tree;
mod updates;
mod welcome;
mod windows;
mod wizard;

use crate::core::i18n;
use crate::core::store::address;
use crate::core::{
    templates::Templates,
    db::Session,
    store::{Profile, SavedTab, Store},
};
use anyhow::{Context as _, Result};
use icons::Glyph;
use palette::Command;
use eframe::egui;
use std::collections::HashMap;
use std::future::Future;
use std::sync::mpsc;
use std::time::{Duration, Instant};

type Update = Box<dyn FnOnce(&mut App) + Send>;

/// Una conexión abierta o en proceso de abrirse.
struct Link {
    /// Distingue reconexiones, para descartar respuestas antiguas.
    epoch: u64,
    /// `None` mientras se conecta.
    session: Option<Session>,
    objects: tree::Objects,
    /// Nombres que el editor subraya.
    symbols: std::sync::Arc<crate::core::symbols::Index>,
}

pub struct App {
    ctx: egui::Context,
    runtime: tokio::runtime::Runtime,
    sender: mpsc::Sender<Update>,
    receiver: mpsc::Receiver<Update>,
    store: Store,
    profiles: Vec<Profile>,
    /// Por id de conexión registrada.
    links: HashMap<i64, Link>,
    /// Contraseñas tecleadas en esta ejecución (no se persisten).
    passwords: HashMap<i64, connections::Secrets>,
    /// Conexión sobre la que actúan las pestañas nuevas y los menús.
    active: Option<i64>,
    next_epoch: u64,
    status: String,
    working: bool,
    dialog: connections::Dialog,
    wizard: Option<wizard::Wizard>,
    manager: Option<manager::Manager>,
    prompt: Option<database_menu::Prompt>,
    script: Option<script::Script>,
    /// Consultas pendientes de confirmar su borrado.
    deleting: Option<Vec<u64>>,
    /// Resultados en una pestaña aparte en vez de debajo del editor.
    results_in_tab: bool,
    /// Se acumulan los resultados de ejecuciones anteriores.
    keep_results: bool,
    templates: Templates,
    writing: writing::Writing,
    extras: extras::Extras,
    template_editor: Option<templates_ui::TemplateEditor>,
    data: Option<data_editor::DataEditor>,
    designer: Option<designer::Designer>,
    activity: Option<server::Activity>,
    import: Option<config::Import>,
    palette: Option<palette::Palette>,
    /// Ventana de atajos abierta.
    help: bool,
    about: bool,
    toasts: toast::Toasts,
    colors: colors::Colors,
    server_passwords: Option<config::Passwords>,
    grants: Option<roles::Grants>,
    pending_connect: Vec<i64>,
    /// Ventana con cambios cuyo cierre se está confirmando.
    closing: Option<u64>,
    /// Se está preguntando si salir, y si ya se aceptó.
    quitting: bool,
    quit_confirmed: bool,
    updating: updates::Updating,
    /// Versión recién instalada que se abre al salir.
    relaunch: Option<std::path::PathBuf>,
    tree: tree::Tree,
    editor: editor::Editor,
    tools: tools::Tools,
    /// Lo último guardado de la sesión, y cuándo se revisó.
    saved: (Vec<SavedTab>, String),
    checked: Instant,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Result<Self> {
        // PGMRT_DATA_DIR permite usar datos aparte, por ejemplo para pruebas.
        let dir = match std::env::var_os("PGMRT_DATA_DIR") {
            Some(dir) => dir.into(),
            None => directories::ProjectDirs::from("", "", "PgManagerRT")
                .context(tr("Sin carpeta de usuario"))?
                .data_dir()
                .to_path_buf(),
        };
        let store = Store::open(&dir.join("pgmanagerrt.db"))?;
        let language = store.setting("language")?.unwrap_or_default();
        i18n::set_language(i18n::choose(&language, &i18n::system_language()));
        let profiles = store.profiles()?;
        let (sender, receiver) = mpsc::channel();
        let mut app = Self {
            ctx: cc.egui_ctx.clone(),
            runtime: tokio::runtime::Runtime::new()?,
            sender,
            receiver,
            store,
            dialog: Default::default(),
            wizard: None,
            manager: None,
            prompt: None,
            script: None,
            deleting: None,
            results_in_tab: true,
            templates: Default::default(),
            writing: Default::default(),
            extras: Default::default(),
            template_editor: None,
            keep_results: false,
            data: None,
            designer: None,
            activity: None,
            import: None,
            palette: None,
            help: false,
            about: false,
            toasts: Default::default(),
            colors: Default::default(),
            server_passwords: None,
            grants: None,
            pending_connect: Vec::new(),
            closing: None,
            quitting: false,
            quit_confirmed: false,
            updating: Default::default(),
            relaunch: None,
            profiles,
            links: HashMap::new(),
            passwords: HashMap::new(),
            active: None,
            next_epoch: 0,
            status: tr("Doble clic en una conexión para abrirla").into(),
            working: false,
            tree: Default::default(),
            editor: Default::default(),
            tools: Default::default(),
            saved: Default::default(),
            checked: Instant::now(),
        };
        // Unas pestañas ilegibles no deben impedir el arranque.
        let tabs = app.store.tabs();
        if let Some(tabs) = app.report(tabs) {
            app.editor.restore(tabs);
        }
        if let Some(objects) = app.store.setting("object_windows")? {
            app.editor.restore_objects(&objects);
        }
        // Se reabren las conexiones que quedaron abiertas y las de inicio.
        app.apply_settings()?;
        theme::install(&cc.egui_ctx);
        app.system_menu();
        if let Some(saved) = app.store.setting("templates")? {
            app.templates = Templates::from_json(&saved).unwrap_or_default();
        }
        if let Some(saved) = app.store.setting("favorites")? {
            app.writing.list = crate::core::favorites::from_json(&saved);
        }
        app.editor.park();
        app.check_updates(false);
        let recent = app.store.recent()?;
        app.tree = tree::Tree::starting_at(recent.first().and_then(|&id| app.profile(id)));
        Ok(app)
    }

    /// Preferencias guardadas.
    fn apply_settings(&mut self) -> Result<()> {
        self.ctx.set_theme(match self.store.setting("theme")?.as_deref() {
            Some("light") => egui::ThemePreference::Light,
            Some("dark") => egui::ThemePreference::Dark,
            _ => egui::ThemePreference::System,
        });
        let colors = self.store.setting(colors::SETTING)?.unwrap_or_default();
        self.colors = serde_json::from_str(&colors).unwrap_or_default();
        self.keep_results = self.store.setting("keep_results")?.as_deref() == Some("1");
        self.results_in_tab = self.store.setting("results_in_tab")?.as_deref() != Some("0");
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn system_menu(&self) {
        let (sender, ctx) = (self.sender.clone(), self.ctx.clone());
        macmenu::install(move |index| {
            let commands = palette::MENUS.iter().flat_map(|m| m.1.iter().flatten().copied());
            if let Some(command) = commands.into_iter().nth(index) {
                // Falla solo si la aplicación se está cerrando.
                let _ = sender.send(Box::new(move |app: &mut App| app.command(command)));
                ctx.request_repaint();
            }
        });
    }

    #[cfg(not(target_os = "macos"))]
    fn system_menu(&self) {}

    fn spawn<T: Send + 'static>(
        &self,
        task: impl Future<Output = T> + Send + 'static,
        done: impl FnOnce(&mut App, T) + Send + 'static,
    ) {
        let (sender, ctx) = (self.sender.clone(), self.ctx.clone());
        self.runtime.spawn(async move {
            let value = task.await;
            // Falla solo si la aplicación se está cerrando.
            let _ = sender.send(Box::new(move |app| done(app, value)));
            ctx.request_repaint();
        });
    }

    /// Como `spawn`, pero ignora el resultado si la conexión se cerró o reabrió.
    fn spawn_for<T: Send + 'static>(
        &self,
        id: i64,
        task: impl Future<Output = T> + Send + 'static,
        done: impl FnOnce(&mut App, T) + Send + 'static,
    ) {
        let Some(epoch) = self.links.get(&id).map(|l| l.epoch) else { return };
        self.spawn(task, move |app, value| {
            if app.links.get(&id).is_some_and(|l| l.epoch == epoch) {
                done(app, value);
            }
        });
    }

    fn session(&self, id: i64) -> Option<Session> {
        self.links.get(&id)?.session.clone()
    }

    fn profile(&self, id: i64) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    /// Guarda pestañas y fichas abiertas si cambiaron.
    fn save_session(&mut self) {
        let tabs = self.editor.snapshot();
        let objects = self.editor.objects_json();
        if (&tabs, &objects) == (&self.saved.0, &self.saved.1) {
            return;
        }
        let result = self
            .store
            .save_tabs(&tabs)
            .and_then(|_| self.store.set_setting("object_windows", &objects));
        if self.report(result).is_some() {
            self.saved = (tabs, objects);
        }
    }

    fn report<T>(&mut self, result: Result<T>) -> Option<T> {
        result
            .map_err(|e| {
                self.status = format!("{e:#}");
                self.toasts.push(&self.status, true);
            })
            .ok()
    }

    fn disconnect(&mut self, id: i64) {
        self.status = if self.editor.has_pending(id) {
            tr("Desconectado: la transacción sin confirmar se revirtió").into()
        } else {
            tr("Desconectado").into()
        };
        self.links.remove(&id);
        self.extras.close(id);
        for session in self.editor.close_sessions(id) {
            self.spawn(async move { session.cancel().await }, |app, result| {
                app.report(result);
            });
        }
        if self.active == Some(id) {
            self.active = self.links.iter().find(|(_, l)| l.session.is_some()).map(|(&id, _)| id);
        }
    }
}

impl eframe::App for App {
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.save_session();
        if let Some(target) = &self.relaunch {
            crate::core::update::relaunch(target);
        }
    }

    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        while let Ok(update) = self.receiver.try_recv() {
            update(self);
        }
        // Se guarda periódicamente por si la aplicación no se cierra bien.
        if self.checked.elapsed() >= Duration::from_secs(2) {
            self.checked = Instant::now();
            self.save_session();
        }
        ctx.request_repaint_after(Duration::from_secs(2));
        self.database_shortcuts(ctx);
        self.palette_shortcut(ctx);
        // Antes que el resto: sus flechas e Intro no deben llegar al editor.
        self.palette_ui(ctx);
        if cfg!(not(target_os = "macos")) {
            egui::TopBottomPanel::top("menu-bar").show(ctx, |ui| self.menu_bar_ui(ui));
        }
        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| self.toolbar(ui));
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                let connecting = self.links.values().any(|l| l.session.is_none());
                if connecting || self.working || self.editor.running() {
                    ui.spinner();
                }
                let first = self.status.lines().next().unwrap_or_default();
                ui.label(first).on_hover_text(&self.status);
            });
        });
        let welcoming = self.welcoming();
        if !welcoming {
            egui::TopBottomPanel::bottom("windows").show(ctx, |ui| self.window_bar_ui(ui));
        }
        egui::SidePanel::left("tree").default_width(280.0).resizable(true).show(ctx, |ui| self.tree_ui(ui));
        if welcoming {
            self.welcome_ui(ctx);
        } else {
            self.editor_ui(ctx);
        }
        self.manager_ui(ctx);
        self.connections_ui(ctx);
        self.wizard_ui(ctx);
        self.tools_ui(ctx);
        self.prompt_ui(ctx);
        self.data_editor_ui(ctx);
        self.designer_ui(ctx);
        self.activity_ui(ctx);
        self.grants_ui(ctx);
        self.config_ui(ctx);
        self.script_ui(ctx);
        self.delete_ui(ctx);
        self.close_ui(ctx);
        self.update_ui(ctx);
        self.quit_ui(ctx);
        self.templates_ui(ctx);
        self.params_ui(ctx);
        self.favorites_ui(ctx);
        self.extras_ui(ctx);
        self.help_ui(ctx);
        self.about_ui(ctx);
        self.toasts.watch(&self.status);
        self.toasts.show(ctx);
    }
}

impl App {
    fn choose_theme(&mut self, theme: egui::ThemePreference) {
        use egui::ThemePreference::{Dark, Light, System};
        self.ctx.set_theme(theme);
        let value = match theme {
            Light => "light",
            Dark => "dark",
            System => "system",
        };
        let saved = self.store.set_setting("theme", value);
        self.report(saved);
    }

    fn theme_picker(&mut self, ui: &mut egui::Ui) {
        use egui::ThemePreference::{Dark, Light, System};
        let current = ui.ctx().options(|o| o.theme_preference);
        let mut chosen = current;
        let name = |t| match t {
            Light => tr("Claro"),
            Dark => tr("Oscuro"),
            System => tr("Sistema"),
        };
        egui::ComboBox::from_id_salt("theme").selected_text(name(current)).width(80.0).show_ui(ui, |ui| {
            for theme in [System, Light, Dark] {
                ui.selectable_value(&mut chosen, theme, name(theme));
            }
        });
        if chosen != current {
            self.choose_theme(chosen);
        }
    }

    /// Franja con el color de la base activa, si tiene.
    fn color_stripe(&self, ui: &mut egui::Ui) {
        let color = self.active.and_then(|id| colors::of(&self.colors, self.profile(id)?));
        if let Some(color) = color {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 3.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, 1.0, color);
        }
    }

    /// Barra superior en grupos: conexión, consulta, herramientas y ajustes.
    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(3.0);
        ui.horizontal_wrapped(|ui| {
            self.database_menu(ui);
            let help = tr("Registrar una base o todas las de un servidor");
            if icons::button(ui, Glyph::Plus, tr("Registrar")).on_hover_text(help).clicked() {
                self.command(Command::Register);
            }
            let session = self.active.and_then(|id| Some((id, self.session(id)?)));
            match &session {
                Some((id, s)) => {
                    let details = format!(
                        "{}@{}/{} · PostgreSQL {}",
                        s.profile.user,
                        address(&s.profile.host, s.profile.port),
                        s.profile.database,
                        s.version_text()
                    );
                    if let Some(color) = self.profile(*id).and_then(|p| colors::of(&self.colors, p)) {
                        colors::dot(ui, color);
                    }
                    ui.strong(&s.profile.name).on_hover_text(details);
                    if icons::button(ui, Glyph::Cross, tr("Desconectar")).clicked() {
                        self.disconnect(*id);
                    }
                }
                None => {
                    ui.weak(tr("sin conexión"));
                }
            }

            ui.separator();
            if icons::button(ui, Glyph::Query, tr("Nueva consulta")).on_hover_text("⌘/Ctrl+N").clicked() {
                self.command(Command::NewQuery);
            }
            if icons::button(ui, Glyph::Clock, tr("Historial")).on_hover_text(tr("Consultas ejecutadas")).clicked() {
                self.command(Command::History);
            }

            ui.separator();
            self.extras_menu(ui);
            ui.add_enabled_ui(session.is_some(), |ui| self.tools_menu(ui));
            let users = !self.profiles.is_empty();
            if icons::enabled(ui, users, Glyph::Users, tr("Usuarios")).on_hover_text(tr("Usuarios y grupos")).clicked() {
                self.command(Command::Users);
            }

            ui.separator();
            self.config_menu(ui);
            self.theme_picker(ui);
            ui.separator();
            let search = icons::button(ui, Glyph::Search, tr("Buscar  ⌘K"));
            if search.on_hover_text(tr("Ir a una acción, base u objeto")).clicked() {
                self.command(Command::Palette);
            }
        });
        ui.add_space(1.0);
        self.color_stripe(ui);
    }
}
