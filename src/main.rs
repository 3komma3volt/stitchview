#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod model;
mod parser;
mod viewport;

use app::StitchViewApp;

fn main() -> eframe::Result<()> {
    let initial_file = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("StitchView")
        .with_inner_size([1100.0, 750.0])
        .with_drag_and_drop(true);

    match eframe::icon_data::from_png_bytes(include_bytes!("../assets/appicon.png")) {
        Ok(icon) => viewport = viewport.with_icon(icon),
        Err(error) => eprintln!("The application icon could not be loaded: {error}"),
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "StitchView",
        options,
        Box::new(move |cc| {
            Ok(Box::new(StitchViewApp::with_initial_file(
                initial_file,
                cc.storage,
            )))
        }),
    )
}
