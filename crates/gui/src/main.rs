#![deny(unsafe_code)]

mod app;
mod inputs;
mod theme;
mod ui;

use app::App;
use eframe::egui;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RemotePanel")
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([980.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native(
        "RemotePanel",
        options,
        Box::new(|_cc| Ok(Box::new(App::new()))),
    )
}
