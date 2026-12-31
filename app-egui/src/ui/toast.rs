//! Avisos breves en la esquina, además de la barra de estado.
use crate::core::i18n::tr;
use eframe::egui;
use std::time::{Duration, Instant};

/// Mensajes de estado que merecen aviso.
const NOTABLE: [&str; 10] = [
    "Guardado", "Cambios aplicados", "Exportad", "Importado", "Conectado a", "Contraseña guardada",
    "Servidor guardado", "Registradas", "Conexión guardada", "Base de datos",
];

struct Toast {
    text: String,
    error: bool,
    until: Instant,
}

#[derive(Default)]
pub struct Toasts {
    list: Vec<Toast>,
    seen: String,
}

impl Toasts {
    pub fn push(&mut self, text: &str, error: bool) {
        let seconds = if error { 8 } else { 3 };
        let text = text.lines().next().unwrap_or_default().to_string();
        self.list.retain(|t| t.text != text);
        self.list.push(Toast { text, error, until: Instant::now() + Duration::from_secs(seconds) });
        if self.list.len() > 4 {
            self.list.remove(0);
        }
    }

    /// Avisa de los cambios de estado que lo merecen.
    pub fn watch(&mut self, status: &str) {
        if status == self.seen {
            return;
        }
        self.seen = status.to_string();
        if NOTABLE.iter().any(|n| status.starts_with(tr(n))) {
            self.push(status, false);
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.list.retain(|t| t.until > now);
        let Some(next) = self.list.iter().map(|t| t.until).min() else { return };
        ctx.request_repaint_after(next.saturating_duration_since(now));
        let mut dismissed = None;
        egui::Area::new(egui::Id::new("toasts"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_BOTTOM, [-16.0, -44.0])
            .show(ctx, |ui| {
                for (i, t) in self.list.iter().enumerate() {
                    let color = if t.error { ui.visuals().error_fg_color } else { egui::Color32::from_rgb(56, 161, 105) };
                    let frame = egui::Frame::popup(ui.style()).stroke(egui::Stroke::new(1.5, color));
                    let shown = frame.show(ui, |ui| {
                        ui.set_max_width(360.0);
                        ui.horizontal(|ui| {
                            ui.colored_label(color, if t.error { "⚠" } else { "✔" });
                            ui.add(egui::Label::new(&t.text).wrap());
                        });
                    });
                    if shown.response.interact(egui::Sense::click()).clicked() {
                        dismissed = Some(i);
                    }
                }
            });
        if let Some(i) = dismissed {
            self.list.remove(i);
        }
    }
}
