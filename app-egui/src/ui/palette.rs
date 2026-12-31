//! Órdenes de la aplicación, compartidas por el menú del sistema y el buscador
//! de acciones (⌘/Ctrl+K).
use crate::core::i18n::{fill, tr};
use super::{icons::Glyph, welcome, App};
use crate::core::catalog::Object;
use eframe::egui::{self, Key, Modifiers};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Command {
    Palette,
    Register,
    Manage,
    Disconnect,
    Users,
    History,
    Import,
    Export,
    Passwords,
    Adopt,
    NewQuery,
    Format,
    Find,
    Favorites,
    Templates,
    SearchDatabase,
    Compare,
    ScriptFile,
    Diagram,
    Sizes,
    Extensions,
    ServerSettings,
    Light,
    Dark,
    System,
    Help,
    About,
}

/// Menús del sistema: (título, órdenes); `None` es un separador.
pub const MENUS: [(&str, &[Option<Command>]); 5] = [
    (
        "Archivo",
        &[
            Some(Command::Register), Some(Command::Manage), Some(Command::Disconnect), None,
            Some(Command::Import), Some(Command::Export), Some(Command::Passwords),
            Some(Command::Adopt),
        ],
    ),
    (
        "Consulta",
        &[
            Some(Command::NewQuery), Some(Command::Format), Some(Command::Find), None,
            Some(Command::Favorites), Some(Command::Templates), Some(Command::History),
        ],
    ),
    (
        "Herramientas",
        &[
            Some(Command::Users), Some(Command::SearchDatabase), Some(Command::Compare), Some(Command::ScriptFile),
            None, Some(Command::Diagram), Some(Command::Sizes), Some(Command::Extensions), Some(Command::ServerSettings),
        ],
    ),
    ("Ver", &[Some(Command::Palette), None, Some(Command::Light), Some(Command::Dark), Some(Command::System)]),
    ("Ayuda", &[Some(Command::Help), Some(Command::About)]),
];

impl Command {
    pub fn label(self) -> &'static str {
        match self {
            Self::Palette if cfg!(target_os = "macos") => tr("Buscar acciones…  ⌘K"),
            Self::Palette => tr("Buscar acciones…  Ctrl+K"),
            Self::Register => tr("Registrar base o servidor…"),
            Self::Manage => tr("Administrar registros…"),
            Self::Disconnect => tr("Desconectar la base activa"),
            Self::Users => tr("Usuarios y grupos"),
            Self::History => tr("Historial"),
            Self::Import => tr("Importar configuración…"),
            Self::Export => tr("Exportar configuración…"),
            Self::Passwords => tr("Contraseñas por servidor…"),
            Self::NewQuery => tr("Nueva consulta"),
            Self::Format => tr("Formatear el SQL"),
            Self::Find => tr("Buscar y reemplazar"),
            Self::Favorites => tr("Consultas favoritas…"),
            Self::Templates => tr("Plantillas de teclado…"),
            Self::SearchDatabase => tr("Buscar en la base…"),
            Self::Compare => tr("Comparar bases…"),
            Self::ScriptFile => tr("Ejecutar archivo de script…"),
            Self::Diagram => tr("Diagrama de la base"),
            Self::Sizes => tr("Tamaño de tablas e índices…"),
            Self::Extensions => tr("Extensiones…"),
            Self::ServerSettings => tr("Parámetros del servidor…"),
            Self::Light => tr("Tema claro"),
            Self::Dark => tr("Tema oscuro"),
            Self::System => tr("Tema del sistema"),
            Self::Help => tr("Atajos de teclado"),
            Self::Adopt => tr("Traer consultas sin conexión"),
            Self::About => tr("Acerca de SQLManager"),
        }
    }

    /// Necesitan una base conectada.
    fn needs_connection(self) -> bool {
        matches!(
            self,
            Self::Disconnect
                | Self::NewQuery
                | Self::Adopt
                | Self::SearchDatabase
                | Self::Compare
                | Self::ScriptFile
                | Self::Diagram
                | Self::Sizes
                | Self::Extensions
                | Self::ServerSettings
        )
    }
}

enum Target {
    Command(Command),
    Connection(i64),
    Object(i64, Object),
}

struct Entry {
    glyph: Glyph,
    label: String,
    /// En minúsculas, para buscar.
    text: String,
    target: Target,
}

impl Entry {
    fn new(glyph: Glyph, label: String, target: Target) -> Self {
        Self { glyph, text: label.to_lowercase(), label, target }
    }
}

pub struct Palette {
    query: String,
    chosen: usize,
    entries: Vec<Entry>,
}

/// Las que contienen todas las palabras; primero las que empiezan por la primera.
fn matching(entries: &[Entry], query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<usize> =
        (0..entries.len()).filter(|&i| words.iter().all(|w| entries[i].text.contains(w))).collect();
    if let Some(first) = words.first() {
        found.sort_by_key(|&i| !entries[i].text.starts_with(first));
    }
    found
}

impl App {
    fn open_palette(&mut self) {
        let mut entries = Vec::new();
        let connected = self.active.is_some_and(|c| self.session(c).is_some());
        for (_, list) in MENUS {
            for &command in list.iter().flatten() {
                if command != Command::Palette && (connected || !command.needs_connection()) {
                    let label = command.label().to_string();
                    entries.push(Entry::new(Glyph::Gear, label, Target::Command(command)));
                }
            }
        }
        for p in &self.profiles {
            let label = p.name.clone();
            entries.push(Entry::new(Glyph::Database, label, Target::Connection(p.id)));
        }
        if let Some((conn, link)) = self.active.and_then(|c| Some((c, self.links.get(&c)?))) {
            for (object, _) in link.symbols.objects() {
                let label = format!("{}.{}", object.schema, object.name);
                entries.push(Entry::new(Glyph::Object, label, Target::Object(conn, object.clone())));
            }
        }
        self.palette = Some(Palette { query: String::new(), chosen: 0, entries });
    }

    pub(super) fn command(&mut self, command: Command) {
        if command.needs_connection() && self.active.is_none_or(|c| self.session(c).is_none()) {
            self.status = tr("Conecte una base de datos primero").into();
            self.toasts.push(tr("Conecte una base de datos primero"), true);
            return;
        }
        match command {
            Command::Palette => self.open_palette(),
            Command::Register => self.open_wizard(None),
            Command::Manage => self.open_manager(None),
            Command::Disconnect => {
                if let Some(id) = self.active {
                    self.disconnect(id);
                }
            }
            Command::Users => {
                let id = self.tree.selected.or(self.active);
                let profile = id.and_then(|id| self.profile(id)).or(self.profiles.first());
                if let Some(server) = profile.map(|p| p.server_key()) {
                    self.open_server_roles(server);
                }
            }
            Command::History => self.open_history(),
            Command::Import => self.pick_import(),
            Command::Export => self.export_config(),
            Command::Passwords => self.ask_passwords(None, None),
            Command::Adopt => {
                let Some(conn) = self.active else { return };
                let count = self.editor.adopt_orphans(conn);
                self.status = match count {
                    0 => tr("No hay consultas sin conexión").into(),
                    n => fill(tr("{} consultas traídas a la base activa"), &[&n]),
                };
                self.toasts.push(&self.status, false);
            }
            Command::NewQuery => {
                let conn = self.editor.current_conn().or(self.active);
                self.editor.new_query(conn);
            }
            Command::Format => self.format_current(),
            Command::Find => self.toggle_find(),
            Command::Favorites => self.open_favorites(),
            Command::Templates => self.open_templates(),
            Command::SearchDatabase
            | Command::Compare
            | Command::ScriptFile
            | Command::Diagram
            | Command::Sizes
            | Command::Extensions
            | Command::ServerSettings => self.extra_command(command),
            Command::Light => self.choose_theme(egui::ThemePreference::Light),
            Command::Dark => self.choose_theme(egui::ThemePreference::Dark),
            Command::System => self.choose_theme(egui::ThemePreference::System),
            Command::Help => self.help = true,
            Command::About => self.about = true,
        }
    }

    pub(super) fn help_ui(&mut self, ctx: &egui::Context) {
        if !self.help {
            return;
        }
        egui::Window::new(tr("Atajos de teclado"))
            .open(&mut self.help)
            .collapsible(false)
            .show(ctx, welcome::shortcuts);
    }

    /// Barra de menús para Windows y Linux; macOS usa la del sistema.
    pub(super) fn menu_bar_ui(&mut self, ui: &mut egui::Ui) {
        let mut chosen = None;
        egui::menu::bar(ui, |ui| {
            for (title, list) in MENUS {
                ui.menu_button(tr(title), |ui| {
                    for item in list {
                        match *item {
                            Some(command) => {
                                if ui.button(command.label()).clicked() {
                                    chosen = Some(command);
                                    ui.close_menu();
                                }
                            }
                            None => {
                                ui.separator();
                            }
                        }
                    }
                });
            }
        });
        if let Some(command) = chosen {
            self.command(command);
        }
    }

    /// Versión y autor de la aplicación.
    pub(super) fn about_ui(&mut self, ctx: &egui::Context) {
        egui::Window::new(tr("Acerca de SQLManager"))
            .open(&mut self.about)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.heading("SQLManager");
                    ui.label(fill(tr("Versión {} · rev. {}"), &[&env!("CARGO_PKG_VERSION"), &crate::core::REVISION]));
                    ui.add_space(8.0);
                    ui.label(tr("Administrador de bases de datos PostgreSQL."));
                    ui.label(tr("Aplicación hecha por Victor Rommel Zurita."));
                });
            });
    }

    pub(super) fn palette_shortcut(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::K)) {
            match self.palette {
                Some(_) => self.palette = None,
                None => self.open_palette(),
            }
        }
    }

    pub(super) fn palette_ui(&mut self, ctx: &egui::Context) {
        let Some(palette) = &mut self.palette else { return };
        let found = matching(&palette.entries, &palette.query);
        let (up, down, take, dismiss) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        let count = found.len().max(1);
        if down {
            palette.chosen = (palette.chosen + 1) % count;
        }
        if up {
            palette.chosen = (palette.chosen + count - 1) % count;
        }
        palette.chosen = palette.chosen.min(count - 1);
        let mut picked = take.then(|| found.get(palette.chosen).copied()).flatten();
        let mut open = true;
        egui::Window::new(tr("Buscar acciones"))
            .id(egui::Id::new("palette"))
            .title_bar(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_TOP, [0.0, 80.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                ui.set_width(520.0);
                let hint = tr("Acción, base de datos u objeto…");
                let field = ui.add(egui::TextEdit::singleline(&mut palette.query).hint_text(hint).desired_width(f32::INFINITY));
                field.request_focus();
                if field.changed() {
                    palette.chosen = 0;
                }
                // Solo se dibuja la parte visible de la lista.
                const VISIBLE: usize = 12;
                let first = palette.chosen.saturating_sub(VISIBLE - 1);
                // Filas a todo lo ancho con el texto a la izquierda.
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
                    for (i, &index) in found.iter().enumerate().skip(first).take(VISIBLE) {
                        let entry = &palette.entries[index];
                        let label = super::icons::padded(&entry.label);
                        let row = ui.selectable_label(i == palette.chosen, label);
                        super::icons::decorate(ui, &row, entry.glyph);
                        if row.clicked() {
                            picked = Some(index);
                        }
                    }
                });
                if found.is_empty() {
                    ui.weak(tr("Nada coincide."));
                } else {
                    ui.weak(fill(tr("{} resultados · ↑ ↓ para elegir, Intro para abrir, Esc para cerrar"), &[&found.len()]));
                }
            });
        if dismiss {
            open = false;
        }
        if let Some(index) = picked {
            let Some(mut palette) = self.palette.take() else { return };
            match palette.entries.swap_remove(index).target {
                Target::Command(command) => self.command(command),
                Target::Connection(id) => {
                    self.tree.selected = Some(id);
                    if self.session(id).is_some() {
                        self.active = Some(id);
                        self.editor.show_queries(Some(id));
                    } else {
                        self.connect(id);
                    }
                }
                Target::Object(conn, object) => self.open_object(conn, object),
            }
        } else if !open {
            self.palette = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_must_match_and_prefixes_go_first() {
        let e = |l: &str| Entry::new(Glyph::Gear, l.into(), Target::Command(Command::Help));
        let list = [e("Historial"), e("Exportar configuración…"), e("ventas en srv")];
        assert_eq!(matching(&list, ""), [0, 1, 2]);
        assert_eq!(matching(&list, "conf expo"), [1]);
        assert_eq!(matching(&list, "SRV ven"), [2]);
        assert_eq!(matching(&list, "r"), [0, 1, 2]);
        assert_eq!(matching(&list, "v"), [2]);
        assert!(matching(&list, "zzz").is_empty());
    }

    #[test]
    fn every_command_is_in_a_menu_once() {
        let all: Vec<Command> = MENUS.iter().flat_map(|m| m.1.iter().flatten().copied()).collect();
        for (i, c) in all.iter().enumerate() {
            assert!(!all[i + 1..].contains(c), "{c:?}");
        }
        assert_eq!(all.len(), Command::About as usize + 1);
    }
}
