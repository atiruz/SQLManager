//! Asistente para registrar una base de datos o varias de un mismo servidor.
use crate::core::i18n::{fill, tr};
use crate::core::store::address;
use super::{connections::Secrets, forms, App};
use crate::core::{catalog, db::Session, store::Profile};
use eframe::egui;

#[derive(Default, PartialEq)]
enum Step {
    #[default]
    Server,
    Select,
    Confirm,
}

struct Database {
    name: String,
    selected: bool,
    registered: bool,
}

#[derive(Default)]
pub struct Wizard {
    /// Distingue aperturas, para descartar respuestas de un asistente cerrado.
    id: u64,
    step: Step,
    server: Profile,
    secrets: Secrets,
    remember: bool,
    single: bool,
    available: Vec<Database>,
    filter: String,
    /// Bases que se van a registrar.
    chosen: Vec<String>,
    busy: bool,
    error: String,
}

impl Wizard {
    /// Pasa al paso final con las bases indicadas.
    fn confirm(&mut self, databases: Vec<String>) {
        self.chosen = databases;
        self.step = Step::Confirm;
    }
}

impl App {
    /// `base` rellena los datos del servidor (p. ej. desde una conexión existente).
    pub(super) fn open_wizard(&mut self, base: Option<Profile>) {
        let mut server = base.unwrap_or_default();
        let secrets = self.secrets(server.id);
        let secrets = self.report(secrets).unwrap_or_default();
        server.id = 0;
        self.next_epoch += 1;
        self.wizard = Some(Wizard {
            id: self.next_epoch,
            remember: !secrets.database.is_empty() || !secrets.ssh.is_empty(),
            server,
            secrets,
            ..Default::default()
        });
    }

    /// Comprueba las credenciales y, si no es una sola base, lista las del servidor.
    fn wizard_connect(&mut self) {
        let Some(w) = &mut self.wizard else { return };
        w.busy = true;
        w.error.clear();
        let (id, single) = (w.id, w.single);
        let (profile, secrets) = (w.server.clone(), w.secrets.clone());
        self.spawn(
            async move {
                let session = Session::open(profile, secrets.database, secrets.ssh).await?;
                if single {
                    Ok(vec![session.profile.database.clone()])
                } else {
                    catalog::databases(&session.meta).await
                }
            },
            move |app, result: anyhow::Result<Vec<String>>| {
                let profiles = &app.profiles;
                let Some(w) = app.wizard.as_mut().filter(|w| w.id == id) else { return };
                w.busy = false;
                match result {
                    Ok(names) if single => w.confirm(names),
                    Ok(names) => {
                        w.available = names
                            .into_iter()
                            .map(|name| {
                                let registered = profiles.iter().any(|p| {
                                    p.server_key() == w.server.server_key()
                                        && p.user == w.server.user
                                        && p.database == name
                                });
                                Database { name, selected: false, registered }
                            })
                            .collect();
                        w.step = Step::Select;
                    }
                    Err(e) => w.error = format!("{e:#}"),
                }
            },
        );
    }

    fn wizard_finish(&mut self) {
        let Some(w) = self.wizard.take() else { return };
        let mut saved = 0;
        for database in &w.chosen {
            let profile = Profile { id: 0, database: database.clone(), ..w.server.clone() };
            let result = self.store.save_profile(&profile);
            let Some(id) = self.report(result) else { break };
            saved += 1;
            let kept = self.keep_secrets(id, &w.secrets, w.remember);
            self.report(kept);
        }
        self.reload_profiles();
        if saved == w.chosen.len() {
            self.status = fill(tr("Conexiones registradas: {}"), &[&saved]);
        }
        for id in std::mem::take(&mut self.pending_connect) {
            self.connect(id);
        }
    }

    pub(super) fn wizard_ui(&mut self, ctx: &egui::Context) {
        let Some(w) = &mut self.wizard else { return };
        let (mut open, mut next, mut finish, mut cancel) = (true, false, false, false);
        egui::Window::new(tr("Registrar bases de datos"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.set_width(520.0);
                match w.step {
                    Step::Server => server_step(ui, w, &self.profiles),
                    Step::Select => select_step(ui, w),
                    Step::Confirm => confirm_step(ui, w),
                }
                if !w.error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &w.error);
                }
                ui.separator();
                ui.horizontal(|ui| ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    cancel = ui.button(tr("Cancelar")).clicked();
                    match w.step {
                        Step::Server => {
                            let ready = !w.busy
                                && !w.server.host.trim().is_empty()
                                && !w.server.user.trim().is_empty()
                                && !w.server.database.trim().is_empty();
                            next = ui.add_enabled(ready, egui::Button::new(tr("Siguiente >"))).clicked();
                        }
                        Step::Select => {
                            let picked: Vec<String> =
                                w.available.iter().filter(|d| d.selected).map(|d| d.name.clone()).collect();
                            if ui.add_enabled(!picked.is_empty(), egui::Button::new(tr("Siguiente >"))).clicked() {
                                w.confirm(picked);
                            }
                        }
                        Step::Confirm => finish = ui.button(tr("Finalizar")).clicked(),
                    }
                    if w.step != Step::Server && ui.button(tr("< Atrás")).clicked() {
                        w.step = if w.step == Step::Confirm && !w.single { Step::Select } else { Step::Server };
                    }
                    if w.busy {
                        ui.spinner();
                    }
                }));
            });
        if !open || cancel {
            self.wizard = None;
        } else if next {
            self.wizard_connect();
        } else if finish {
            self.wizard_finish();
        }
    }
}

fn server_step(ui: &mut egui::Ui, w: &mut Wizard, profiles: &[Profile]) {
    ui.label(tr("Indique los datos del servidor. Se usarán para todas las bases que registre."));
    ui.add_space(6.0);
    ui.add_enabled_ui(!w.busy, |ui| {
        egui::Grid::new("wizard-server").num_columns(2).show(ui, |ui| {
            ui.label(tr("Servidor"));
            ui.horizontal(|ui| {
                ui.text_edit_singleline(&mut w.server.host);
                ui.label(tr("Puerto"));
                ui.add(egui::DragValue::new(&mut w.server.port).range(1..=65535));
            });
            ui.end_row();
            ui.label(tr("Usuario"));
            ui.text_edit_singleline(&mut w.server.user);
            ui.end_row();
            ui.label(tr("Contraseña"));
            ui.add(egui::TextEdit::singleline(&mut w.secrets.database).password(true));
            ui.end_row();
            ui.label("SSL");
            forms::ssl_mode(ui, &mut w.server.ssl_mode);
            ui.end_row();
            ui.label(if w.single { tr("Base de datos") } else { tr("Base inicial") });
            ui.text_edit_singleline(&mut w.server.database)
                .on_hover_text(tr("Base a la que conectar; con varias, solo se usa para leer la lista"));
            ui.end_row();
        });
        ui.checkbox(&mut w.remember, tr("Guardar contraseñas en el llavero"));
        ui.checkbox(&mut w.single, tr("Registrar una sola base de datos"));
        egui::CollapsingHeader::new(tr("Túnel SSH"))
            .default_open(w.server.ssh_enabled)
            .show(ui, |ui| forms::ssh(ui, &mut w.server, &mut w.secrets.ssh, profiles));
    });
}

fn select_step(ui: &mut egui::Ui, w: &mut Wizard) {
    ui.label(fill(tr("Bases de datos de {}"), &[&address(&w.server.host, w.server.port)]));
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut w.filter).hint_text(tr("Filtrar")));
        let filter = w.filter.to_lowercase();
        let visible = |d: &Database| !d.registered && d.name.to_lowercase().contains(&filter);
        if ui.button(tr("Todo el servidor")).on_hover_text(tr("Marca todas las que se ven")).clicked() {
            w.available.iter_mut().filter(|d| visible(d)).for_each(|d| d.selected = true);
        }
        if ui.button(tr("Ninguna")).clicked() {
            w.available.iter_mut().for_each(|d| d.selected = false);
        }
    });
    let filter = w.filter.to_lowercase();
    egui::ScrollArea::vertical().max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
        for d in w.available.iter_mut().filter(|d| d.name.to_lowercase().contains(&filter)) {
            if d.registered {
                ui.add_enabled(false, egui::Checkbox::new(&mut true, fill(tr("{} (ya registrada)"), &[&d.name])));
            } else {
                ui.checkbox(&mut d.selected, &d.name);
            }
        }
    });
    ui.weak(fill(tr("Seleccionadas: {}"), &[&w.available.iter().filter(|d| d.selected).count()]));
}

fn confirm_step(ui: &mut egui::Ui, w: &mut Wizard) {
    ui.label(tr("Se registrarán estas bases:"));
    egui::ScrollArea::vertical().max_height(260.0).auto_shrink([false, true]).show(ui, |ui| {
        for database in &w.chosen {
            ui.label(database.as_str());
        }
    });
    ui.separator();
    ui.checkbox(&mut w.server.show_system, tr("Mostrar objetos del sistema"));
}
