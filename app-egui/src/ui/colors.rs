//! Color de un servidor o de una base, para distinguir, por ejemplo,
//! producción de pruebas.
use crate::core::i18n::{tr};
use super::App;
use crate::core::store::{Profile, ServerKey};
use eframe::egui::{self, Color32};
use std::collections::BTreeMap;

pub const SETTING: &str = "colors";

const CHOICES: [(&str, Color32); 6] = [
    ("Rojo", Color32::from_rgb(220, 68, 68)),
    ("Naranja", Color32::from_rgb(237, 137, 54)),
    ("Amarillo", Color32::from_rgb(214, 175, 30)),
    ("Verde", Color32::from_rgb(56, 161, 105)),
    ("Azul", Color32::from_rgb(49, 130, 206)),
    ("Morado", Color32::from_rgb(139, 92, 246)),
];

/// `clave` del servidor o de la base -> posición en [`CHOICES`].
pub type Colors = BTreeMap<String, usize>;

pub fn server_id(key: &ServerKey) -> String {
    format!("{}|{}|{}", key.0, key.1, key.2)
}

pub fn database_id(p: &Profile) -> String {
    format!("{}|{}", server_id(&p.server_key()), p.database)
}

pub fn of_id(colors: &Colors, id: &str) -> Option<Color32> {
    colors.get(id).and_then(|&i| CHOICES.get(i)).map(|c| c.1)
}

/// El de la base o, si no tiene, el de su servidor.
pub fn of(colors: &Colors, p: &Profile) -> Option<Color32> {
    of_id(colors, &database_id(p)).or_else(|| of_id(colors, &server_id(&p.server_key())))
}

/// Punto de color delante de una fila.
pub fn dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 14.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}

/// Submenú de elección; `Some(None)` quita el color.
pub fn menu(ui: &mut egui::Ui) -> Option<Option<usize>> {
    let mut chosen = None;
    ui.menu_button("Color", |ui| {
        for (i, (name, color)) in CHOICES.iter().enumerate() {
            if ui.button(egui::RichText::new(format!("⏺ {}", tr(name))).color(*color)).clicked() {
                chosen = Some(Some(i));
                ui.close_menu();
            }
        }
        if ui.button(tr("Sin color")).clicked() {
            chosen = Some(None);
            ui.close_menu();
        }
    });
    chosen
}

impl App {
    pub(super) fn set_color(&mut self, id: String, choice: Option<usize>) {
        match choice {
            Some(i) => self.colors.insert(id, i),
            None => self.colors.remove(&id),
        };
        let saved = serde_json::to_string(&self.colors)
            .map_err(anyhow::Error::from)
            .and_then(|json| self.store.set_setting(SETTING, &json));
        self.report(saved);
    }
}
