use super::*;

impl App {
    pub(super) fn top_bar(&mut self, ctx: &egui::Context) {
        TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                let proj_name = self.project_path.file_name()
                    .and_then(|n| n.to_str()).unwrap_or("?");
                ui.strong(format!("📁 {proj_name}"));
                if ui.button("Open Project…").clicked() {
                    let start = self.project_path.parent()
                        .map(PathBuf::from)
                        .unwrap_or_else(picker_start_dir);
                    if let Some(path) = rfd::FileDialog::new()
                        .set_directory(start).pick_folder()
                    {
                        self.open_project(path);
                    }
                }
                ui.separator();
                for (label, tab) in [("File", Tab::File), ("Tags", Tab::Tags), ("Connections", Tab::Connections)] {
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
                        self.selected = None;
                    }
                }
            });
        });
    }
}
