mod app;
mod db;
mod filter;
pub mod keybinds;
mod model;
mod plugin;
mod plugins;
mod sort;
mod workers;

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Timeline")
            .with_inner_size([1280.0, 720.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Timeline",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}
