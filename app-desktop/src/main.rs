//! Interfaz Iced para Windows y Linux (arquitectura Elm). La lógica está en `app-core`.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod grid;
mod highlight;
mod icons;
mod state;
mod theme;
mod view;

use app_core::engine::{self, Engine};

fn main() -> anyhow::Result<()> {
    // `ssh` puede relanzar este ejecutable para pedir la contraseña.
    if engine::answer_askpass() {
        return Ok(());
    }
    let engine = Engine::open()?;
    let icon = image::load_from_memory(include_bytes!("../../assets/icon.png"))?.into_rgba8();
    let (width, height) = icon.dimensions();
    let window = iced::window::Settings {
        size: iced::Size::new(1280.0, 800.0),
        min_size: Some(iced::Size::new(900.0, 560.0)),
        icon: iced::window::icon::from_rgba(icon.into_raw(), width, height).ok(),
        // Se guardan las pestañas antes de salir.
        exit_on_close_request: false,
        ..Default::default()
    };
    iced::application(move || state::State::new(engine.clone()), state::State::update, view::view)
        .title("SQLManager")
        .theme(|_: &state::State| theme::theme())
        .subscription(|_| {
            let close = iced::window::close_requests().map(|_| state::Message::Quit);
            iced::Subscription::batch([close, iced::event::listen_with(run_keys)])
        })
        .window(window)
        .run()?;
    Ok(())
}

/// F9 (o F5) ejecuta aunque el foco no esté en el editor.
fn run_keys(event: iced::Event, _: iced::event::Status, _: iced::window::Id) -> Option<state::Message> {
    use iced::keyboard::{key::Named, Event, Key};
    match event {
        iced::Event::Keyboard(Event::KeyPressed { key: Key::Named(Named::F9 | Named::F5), .. }) => Some(state::Message::Run),
        _ => None,
    }
}
