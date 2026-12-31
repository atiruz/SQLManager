//! Campos compartidos por el asistente y el editor de conexiones.
use crate::core::i18n::{tr};
use crate::core::store::Profile;
use eframe::egui;

pub fn ssl_mode(ui: &mut egui::Ui, mode: &mut String) {
    egui::ComboBox::from_id_salt("ssl-mode").selected_text(mode.as_str()).show_ui(ui, |ui| {
        for m in ["disable", "prefer", "require", "verify-full"] {
            ui.selectable_value(mode, m.to_string(), m);
        }
    });
}

/// `others` son las conexiones registradas, para reutilizar su túnel.
pub fn ssh(ui: &mut egui::Ui, p: &mut Profile, secret: &mut String, others: &[Profile]) {
    let tunnels: Vec<&Profile> = others.iter().filter(|o| o.ssh_enabled && !o.ssh_host.is_empty()).collect();
    ui.horizontal(|ui| {
        let mut kind = match (p.ssh_enabled, p.http_tunnel) {
            (false, _) => 0,
            (true, false) => 1,
            (true, true) => 2,
        };
        let before = kind;
        ui.radio_value(&mut kind, 0, tr("Sin túnel"));
        ui.radio_value(&mut kind, 1, tr("Túnel SSH"));
        ui.radio_value(&mut kind, 2, tr("Proxy HTTP"));
        if kind != before {
            (p.ssh_enabled, p.http_tunnel) = (kind != 0, kind == 2);
            // Cada túnel tiene su puerto habitual.
            match (kind, p.ssh_port) {
                (1, 8080) => p.ssh_port = 22,
                (2, 22) => p.ssh_port = 8080,
                _ => {}
            }
        }
        ui.add_enabled_ui(!tunnels.is_empty(), |ui| {
            ui.menu_button(tr("Copiar de…"), |ui| {
                for o in &tunnels {
                    if ui.button(format!("{} · {}", o.name, o.ssh_host)).clicked() {
                        // Las contraseñas no se copian entre conexiones.
                        p.ssh_enabled = true;
                        p.http_tunnel = o.http_tunnel;
                        p.ssh_host = o.ssh_host.clone();
                        p.ssh_port = o.ssh_port;
                        p.ssh_user = o.ssh_user.clone();
                        p.ssh_use_key = o.ssh_use_key;
                        p.ssh_key = o.ssh_key.clone();
                        p.ssh_accept_new = o.ssh_accept_new;
                        ui.close_menu();
                    }
                }
            });
        });
    });
    if p.ssh_enabled && p.http_tunnel {
        egui::Grid::new("proxy-fields").num_columns(2).show(ui, |ui| {
            ui.label(tr("Servidor proxy"));
            ui.add(egui::TextEdit::singleline(&mut p.ssh_host).desired_width(280.0));
            ui.end_row();
            ui.label(tr("Puerto del proxy"));
            ui.add(egui::DragValue::new(&mut p.ssh_port).range(1..=65535));
            ui.end_row();
            ui.label(tr("Usuario del proxy"));
            ui.text_edit_singleline(&mut p.ssh_user).on_hover_text(tr("Vacío: el proxy no pide contraseña"));
            ui.end_row();
            ui.label(tr("Contraseña del proxy"));
            ui.add(egui::TextEdit::singleline(secret).password(true));
            ui.end_row();
        });
        ui.weak(tr("El proxy debe permitir CONNECT hasta el «Servidor» y «Puerto» de la base."));
        ui.weak(tr("La contraseña viaja al proxy sin cifrar; active SSL para proteger los datos."));
        return;
    }
    ui.add_enabled_ui(p.ssh_enabled, |ui| {
        egui::Grid::new("ssh-fields").num_columns(2).show(ui, |ui| {
            ui.label(tr("Servidor SSH"));
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut p.ssh_host).desired_width(280.0));
                let mut hosts: Vec<&str> = tunnels.iter().map(|o| o.ssh_host.as_str()).collect();
                hosts.sort_unstable();
                hosts.dedup();
                ui.add_enabled_ui(!hosts.is_empty(), |ui| {
                    ui.menu_button(tr("Usados"), |ui| {
                        for host in hosts {
                            if ui.button(host).clicked() {
                                p.ssh_host = host.to_string();
                                ui.close_menu();
                            }
                        }
                    });
                });
            });
            ui.end_row();
            ui.label(tr("Puerto SSH"));
            ui.add(egui::DragValue::new(&mut p.ssh_port).range(1..=65535));
            ui.end_row();
            ui.label(tr("Usuario SSH"));
            ui.text_edit_singleline(&mut p.ssh_user).on_hover_text(tr("Vacío: el de ssh_config o el del sistema"));
            ui.end_row();
            ui.label("");
            ui.checkbox(&mut p.ssh_use_key, tr("Usar clave privada para autenticar"));
            ui.end_row();
            ui.label(tr("Archivo de clave"));
            ui.add_enabled_ui(p.ssh_use_key, |ui| {
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut p.ssh_key).desired_width(280.0));
                    if ui.button(tr("Elegir…")).clicked() {
                        if let Some(file) = rfd::FileDialog::new().pick_file() {
                            p.ssh_key = file.display().to_string();
                        }
                    }
                });
            });
            ui.end_row();
            ui.label(if p.ssh_use_key { tr("Frase de la clave") } else { tr("Contraseña SSH") });
            let hint = if p.ssh_use_key { tr("vacío si no tiene") } else { tr("vacío: agente o claves de ssh") };
            ui.add(egui::TextEdit::singleline(secret).password(true).hint_text(hint));
            ui.end_row();
        });
        ui.checkbox(&mut p.ssh_accept_new, tr("Aceptar la clave de un servidor nuevo sin preguntar"));
        ui.weak(tr("El «Servidor» y «Puerto» de la base se resuelven desde el servidor SSH."));
    });
}

fn limit(ui: &mut egui::Ui, value: &mut u32, default: u32, all: &str, only: &str, unit: &str) {
    if ui.radio(*value == 0, all).clicked() {
        *value = 0;
    }
    ui.horizontal(|ui| {
        if ui.radio(*value != 0, only).clicked() && *value == 0 {
            *value = default;
        }
        let mut shown = if *value == 0 { default } else { *value };
        if ui.add_enabled(*value != 0, egui::DragValue::new(&mut shown).range(1..=1_000_000).speed(100)).changed() {
            *value = shown;
        }
        ui.label(unit);
    });
}

pub fn data(ui: &mut egui::Ui, p: &mut Profile) {
    ui.strong(tr("Límite al consultar tablas y vistas"));
    limit(ui, &mut p.row_limit, 1000, tr("Seleccionar todos los registros"), tr("Seleccionar solo"), tr("registros"));
    ui.add_space(6.0);
    ui.strong(tr("Carga en la rejilla"));
    limit(ui, &mut p.load_limit, 3000, tr("Cargar todas las filas"), tr("Cargar como máximo"), tr("filas"));
    if p.load_limit == 0 {
        ui.colored_label(ui.visuals().warn_fg_color, tr("Resultados muy grandes pueden agotar la memoria."));
    }
    ui.add_space(6.0);
    ui.strong(tr("Transacciones"));
    ui.checkbox(&mut p.manual_commit, tr("Ejecutar en una transacción y confirmar a mano"));
}
