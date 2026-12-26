// En Windows la aplicación publicada no abre una consola.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
fn main() -> eframe::Result {
    if pg_manager_rt::core::tunnel::answer_askpass() {
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_title("SQLManager")
            .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icon.png")).unwrap_or_default()),
        ..Default::default()
    };
    eframe::run_native(
        "SQLManager",
        options,
        Box::new(|cc| Ok(Box::new(pg_manager_rt::ui::App::new(cc)?))),
    )
}
