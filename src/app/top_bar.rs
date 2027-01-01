use super::*;

impl App {
    pub(super) fn top_bar(&mut self, ctx: &egui::Context) {
        TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(runner) = &self.test_runner {
                    let sname = tests::scenarios::ALL
                        .get(runner.scenario_idx)
                        .map(|s| s.name)
                        .unwrap_or("?");
                    ui.strong(format!("[TEST] {sname}"));
                } else {
                    let proj_name = self
                        .project_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("?");
                    ui.strong(format!("📁 {proj_name}"));
                }
                #[cfg(target_arch = "wasm32")]
                {
                    let proj_name = self
                        .project_path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("?");
                    ui.strong(format!("📁 {proj_name}"));
                }
                #[cfg(not(target_arch = "wasm32"))]
                if ui.button("Open Project…").clicked() {
                    self.show_open_dialog = true;
                }
                ui.separator();
                #[allow(unused_mut)]
                let mut tabs: Vec<(&str, Tab)> = vec![
                    ("Timeline", Tab::File),
                    ("Tags", Tab::Tags),
                    ("Connections", Tab::Connections),
                    ("Sources", Tab::Sources),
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
                    if ui
                        .selectable_label(self.show_settings, "⚙")
                        .on_hover_text("Settings")
                        .clicked()
                    {
                        self.show_settings = !self.show_settings;
                    }
                    ui.hyperlink_to("⌥ src", "https://github.com/Omelug/Timeline")
                        .on_hover_text("Source code on GitHub");
                    ui.separator();
                    self.github_status_bar(ui);
                });
            });
        });

        #[cfg(not(target_arch = "wasm32"))]
        self.open_project_dialog(ctx);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn open_project_dialog(&mut self, ctx: &egui::Context) {
        // Poll browse result
        if let Some(rx) = &self.pending_open_project {
            if let Ok(maybe_path) = rx.try_recv() {
                self.pending_open_project = None;
                if let Some(path) = maybe_path {
                    self.open_dialog_browse_result = Some(path);
                }
            }
        }

        if !self.show_open_dialog {
            return;
        }

        let current = self.project_path.clone();
        let recents: Vec<_> = load_recent_projects()
            .into_iter()
            .filter(|p| p != &current)
            .collect();

        let mut open = true;
        egui::Window::new("Open Project")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_min_width(360.0);

                // Browsed path waiting for window choice
                if let Some(path) = self.open_dialog_browse_result.clone() {
                    ui.group(|ui| {
                        ui.label(path.to_string_lossy().as_ref());
                        ui.horizontal(|ui| {
                            if ui.button("Open in this window").clicked() {
                                self.open_dialog_browse_result = None;
                                self.show_open_dialog = false;
                                self.open_project(path.clone());
                            }
                            if ui.button("↗ Open in new window").clicked() {
                                Self::open_in_new_window(&path);
                                self.open_dialog_browse_result = None;
                                self.show_open_dialog = false;
                            }
                        });
                    });
                    ui.separator();
                }

                // Recent projects
                if !recents.is_empty() {
                    ui.label("Recent projects:");
                    for path in &recents {
                        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("?");
                        ui.horizontal(|ui| {
                            ui.label(format!("📁 {name}"))
                                .on_hover_text(path.to_string_lossy().as_ref());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .small_button("↗ New")
                                        .on_hover_text(path.to_string_lossy().as_ref())
                                        .clicked()
                                    {
                                        Self::open_in_new_window(path);
                                        self.show_open_dialog = false;
                                    }
                                    if ui.small_button("Same window").clicked() {
                                        let p = path.clone();
                                        self.show_open_dialog = false;
                                        self.open_dialog_browse_result = None;
                                        self.open_project(p);
                                    }
                                },
                            );
                        });
                    }
                    ui.separator();
                }

                // Browse button
                ui.horizontal(|ui| {
                    let browsing = self.pending_open_project.is_some();
                    if ui
                        .add_enabled(!browsing, egui::Button::new("Browse folder…"))
                        .clicked()
                    {
                        let start = self
                            .project_path
                            .parent()
                            .map(PathBuf::from)
                            .unwrap_or_else(picker_start_dir);
                        let (tx, rx) = std::sync::mpsc::channel();
                        let ctx2 = ctx.clone();
                        std::thread::spawn(move || {
                            let result = rfd::FileDialog::new().set_directory(start).pick_folder();
                            tx.send(result).ok();
                            ctx2.request_repaint();
                        });
                        self.pending_open_project = Some(rx);
                    }
                    if self.pending_open_project.is_some() {
                        ui.spinner();
                    }
                });
            });

        if !open {
            self.show_open_dialog = false;
            self.open_dialog_browse_result = None;
        }
    }
}
