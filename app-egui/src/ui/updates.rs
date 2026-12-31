//! Aviso de versión nueva, su instalación y el reinicio.
use super::App;
use crate::core::i18n::{fill, tr};
use crate::core::update::{self, Update};
use eframe::egui;
use std::path::PathBuf;

#[derive(Default)]
pub(super) enum Updating {
    #[default]
    Idle,
    Offered(Update),
    Installing(String),
    Installed(String, PathBuf),
}

impl App {
    /// Con `asked` se informa también si no hay nada nuevo o no hay internet.
    pub(super) fn check_updates(&mut self, asked: bool) {
        self.spawn(
            tokio::task::spawn_blocking(|| {
                update::clean_up();
                update::check()
            }),
            move |app, found| match found {
                Ok(Ok(Some(found))) if matches!(app.updating, Updating::Idle) => app.updating = Updating::Offered(found),
                Ok(Ok(None)) if asked => {
                    app.status = fill(tr("Ya tiene la última versión ({})."), &[&update::CURRENT]);
                    app.toasts.push(&app.status, false);
                }
                Ok(Err(e)) if asked => {
                    app.report::<()>(Err(e));
                }
                _ => {}
            },
        );
    }

    fn install_update(&mut self, found: Update) {
        self.updating = Updating::Installing(found.version.clone());
        let version = found.version.clone();
        self.spawn(tokio::task::spawn_blocking(move || update::install(&found)), move |app, done| {
            app.updating = Updating::Idle;
            match done {
                Ok(Ok(target)) => app.updating = Updating::Installed(version, target),
                Ok(Err(e)) => {
                    app.report::<()>(Err(e));
                }
                Err(e) => {
                    app.report::<()>(Err(e.into()));
                }
            }
        });
    }

    pub(super) fn update_ui(&mut self, ctx: &egui::Context) {
        if matches!(self.updating, Updating::Idle) {
            return;
        }
        let (mut install, mut later, mut restart) = (false, false, false);
        egui::Window::new(tr("Actualización"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .order(egui::Order::Foreground)
            .show(ctx, |ui| match &self.updating {
                Updating::Idle => {}
                Updating::Offered(found) => {
                    ui.label(fill(tr("Hay una versión nueva: {} (tiene la {})."), &[&found.version, &update::CURRENT]));
                    ui.weak(fill(tr("Se descargan {} MB y se reemplaza esta aplicación."), &[&found.size.div_ceil(1_000_000)]));
                    ui.hyperlink_to(tr("Ver en GitHub"), &found.page);
                    ui.horizontal(|ui| {
                        install = ui.button(tr("Descargar e instalar")).clicked();
                        later = ui.button(tr("Más tarde")).clicked();
                    });
                }
                Updating::Installing(version) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(fill(tr("Descargando la versión {}…"), &[version]));
                    });
                }
                Updating::Installed(version, _) => {
                    ui.label(fill(tr("La versión {} quedó instalada."), &[version]));
                    ui.horizontal(|ui| {
                        restart = ui.button(tr("Reiniciar ahora")).clicked();
                        later = ui.button(tr("Más tarde")).clicked();
                    });
                }
            });
        if install {
            if let Updating::Offered(found) = std::mem::take(&mut self.updating) {
                self.install_update(found);
            }
        }
        if restart {
            if let Updating::Installed(_, target) = std::mem::take(&mut self.updating) {
                // Pasa por la confirmación de salida; si se cancela, no se reinicia.
                self.relaunch = Some(target);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if later {
            self.updating = Updating::Idle;
        }
    }
}
