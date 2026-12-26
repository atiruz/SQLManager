//! Apariencia: colores, espacios, esquinas y las fuentes del sistema.
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Theme};

const ACCENT: Color32 = Color32::from_rgb(52, 120, 246);

pub fn install(ctx: &egui::Context) {
    system_fonts(ctx);
    for theme in [Theme::Light, Theme::Dark] {
        ctx.style_mut_of(theme, |style| apply(style, theme == Theme::Dark));
    }
}

/// Las fuentes de macOS, delante de las incluidas (que quedan de respaldo).
fn system_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    for (name, path, family) in [
        ("sistema", "/System/Library/Fonts/SFNS.ttf", FontFamily::Proportional),
        ("sistema-mono", "/System/Library/Fonts/SFNSMono.ttf", FontFamily::Monospace),
    ] {
        if let Ok(data) = std::fs::read(path) {
            fonts.font_data.insert(name.into(), std::sync::Arc::new(FontData::from_owned(data)));
            fonts.families.entry(family).or_default().insert(0, name.into());
        }
    }
    ctx.set_fonts(fonts);
}

fn apply(style: &mut egui::Style, dark: bool) {
    let gray = Color32::from_gray;
    let rgb = Color32::from_rgb;
    let s = &mut style.spacing;
    s.item_spacing = egui::vec2(8.0, 5.0);
    s.button_padding = egui::vec2(9.0, 4.0);
    s.interact_size.y = 23.0;
    s.menu_margin = egui::Margin::same(8);
    s.window_margin = egui::Margin::same(12);

    let v = &mut style.visuals;
    let (panel, field, button, hover, line) = if dark {
        (rgb(32, 34, 40), rgb(22, 24, 29), rgb(48, 51, 60), rgb(62, 66, 78), rgb(58, 61, 72))
    } else {
        (rgb(244, 245, 247), Color32::WHITE, rgb(230, 232, 237), rgb(218, 222, 230), rgb(212, 215, 222))
    };
    v.panel_fill = panel;
    v.window_fill = if dark { rgb(38, 40, 47) } else { gray(252) };
    v.extreme_bg_color = field;
    v.faint_bg_color = if dark { rgb(39, 42, 49) } else { rgb(236, 238, 242) };
    v.selection.bg_fill = if dark { rgb(44, 82, 140) } else { rgb(190, 214, 255) };
    v.selection.stroke = Stroke::new(1.0, if dark { Color32::WHITE } else { rgb(10, 40, 90) });
    v.hyperlink_color = ACCENT;
    v.window_stroke = Stroke::new(1.0, line);
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    let w = &mut v.widgets;
    w.noninteractive.bg_stroke = Stroke::new(1.0, line);
    (w.inactive.weak_bg_fill, w.inactive.bg_fill) = (button, button);
    (w.hovered.weak_bg_fill, w.hovered.bg_fill) = (hover, hover);
    w.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
    w.active.bg_stroke = Stroke::new(1.0, ACCENT);
    for state in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        state.corner_radius = CornerRadius::same(6);
    }
}
