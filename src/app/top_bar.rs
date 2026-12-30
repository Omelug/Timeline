use super::*;

impl App {
    pub(super) fn top_bar(&mut self, ctx: &egui::Context) {
        TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(runner) = &self.test_runner {
                    let sname = tests::scenarios::ALL.get(runner.scenario_idx).map(|s| s.name).unwrap_or("?");
                    ui.strong(format!("[TEST] {sname}"));
                } else {
                    let proj_name = self.project_path.file_name()
                        .and_then(|n| n.to_str()).unwrap_or("?");
                    ui.strong(format!("📁 {proj_name}"));
                }
                #[cfg(target_arch = "wasm32")]
                {
                    let proj_name = self.project_path.file_name()
                        .and_then(|n| n.to_str()).unwrap_or("?");
                    ui.strong(format!("📁 {proj_name}"));
                }
                #[cfg(not(target_arch = "wasm32"))]
                if ui.button("Open Project…").clicked() && self.pending_open_project.is_none() {
                    let start = self.project_path.parent()
                        .map(PathBuf::from)
                        .unwrap_or_else(picker_start_dir);
                    let (tx, rx) = std::sync::mpsc::channel();
                    let ctx = ctx.clone();
                    std::thread::spawn(move || {
                        let result = rfd::FileDialog::new().set_directory(start).pick_folder();
                        tx.send(result).ok();
                        ctx.request_repaint();
                    });
                    self.pending_open_project = Some(rx);
                }
                ui.separator();
                #[allow(unused_mut)]
                let mut tabs: Vec<(&str, Tab)> = vec![
                    ("Timeline", Tab::File), ("Tags", Tab::Tags),
                    ("Connections", Tab::Connections), ("Sources", Tab::Sources),
                ];
                #[cfg(not(target_arch = "wasm32"))]
                {
                    tabs.push(("Plugins", Tab::Plugins));
                    tabs.push(("Workers", Tab::Workers));
                }
                for (label, tab) in tabs {
                    if ui.selectable_label(self.active_tab == tab, label).clicked() {
                        self.active_tab = tab;
                    }
                }
                if self.active_tab == Tab::File {
                    ui.separator();
                    if ui.selectable_label(self.show_views, "Views").clicked() {
                        self.show_views = !self.show_views;
                        self.add_event = None;
                        self.add_conn = None;
                        self.add_source = None;
                        self.selected = None;
                        self.selected_source = None;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.selectable_label(self.show_settings, "⚙").on_hover_text("Settings").clicked() {
                        self.show_settings = !self.show_settings;
                    }
                });
            });
        });
    }
}
