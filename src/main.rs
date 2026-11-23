mod app;
mod db;
mod filter;
pub mod keybinds;
mod model;
mod plugins;
mod profiler;
mod sort;

// Re-exported from src/plugins/ — keeps all existing crate::plugin / crate::proxy / crate::workers paths working.
pub use plugins::plugin;
pub use plugins::proxy;
pub use plugins::workers;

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
