//! Native entry point helpers for the desktop binary.

pub fn run() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Timeline")
            .with_inner_size([1280.0, 720.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Timeline",
        options,
        Box::new(|cc| Ok(Box::new(crate::app::App::new(cc)))),
    )
}
