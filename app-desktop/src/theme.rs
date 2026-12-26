//! Paleta y estilos.
use iced::theme::Palette;
use iced::widget::{button, container};
use iced::{border, color, Background, Color, Theme};

pub fn theme() -> Theme {
    Theme::custom(
        "SQLManager",
        Palette {
            background: color!(0x0f1720),
            text: color!(0xe6edf5),
            primary: color!(0x2b6cb8),
            success: color!(0x2fa36b),
            warning: color!(0xd99a2b),
            danger: color!(0xe0575b),
        },
    )
}

pub const MUTED: Color = color!(0x8a9bb0);
const SIDEBAR: Color = color!(0x131e2b);
const CARD: Color = color!(0x18273a);
const LINE: Color = color!(0x26374d);

fn surface(background: Color, radius: f32) -> container::Style {
    container::Style {
        background: Some(Background::Color(background)),
        border: border::rounded(radius).color(LINE).width(1.0),
        ..Default::default()
    }
}

pub fn sidebar(_: &Theme) -> container::Style {
    surface(SIDEBAR, 0.0)
}

pub fn card(_: &Theme) -> container::Style {
    surface(CARD, 10.0)
}

pub fn dim(_: &Theme) -> container::Style {
    container::Style { background: Some(Background::Color(Color { a: 0.65, ..Color::BLACK })), ..Default::default() }
}

/// Botón secundario y filas que se resaltan al pasar o al estar marcadas.
pub fn quiet(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let background = match status {
            _ if selected => Some(color!(0x22456e)),
            button::Status::Hovered | button::Status::Pressed => Some(LINE),
            _ => None,
        };
        button::Style {
            background: background.map(Background::Color),
            text_color: if matches!(status, button::Status::Disabled) { MUTED } else { color!(0xe6edf5) },
            border: border::rounded(6.0),
            ..Default::default()
        }
    }
}
