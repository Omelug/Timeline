use super::*;
use crate::workers::{WorkerCmd, WorkerStatus};

impl App {
    pub(super) fn workers_panel(&mut self, ctx: &egui::Context) {
        self.workers.poll();
        let infos = self.workers.infos();

        CentralPanel::default().show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.strong("Workers");
                ui.weak(format!("({} total)", infos.len()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Clear done").clicked() {
                        self.workers.remove_done();
                    }
                });
            });
            ui.separator();

            if infos.is_empty() {
                ui.weak("No workers. Use a plugin's Import button to start one.");
                return;
            }

            ScrollArea::vertical().show(ui, |ui| {
                for info in &infos {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            // Status badge
                            let (color, label) = match &info.status {
                                WorkerStatus::Running => {
                                    (Color32::from_rgb(80, 200, 80), "▶ Running".to_string())
                                }
                                WorkerStatus::Paused(reason) => {
                                    (Color32::YELLOW, format!("⏸ Paused: {reason}"))
                                }
                                WorkerStatus::Done => (Color32::GRAY, "✓ Done".to_string()),
                                WorkerStatus::Cancelled => {
                                    (Color32::DARK_GRAY, "✖ Cancelled".to_string())
                                }
                                WorkerStatus::Error(_) => {
                                    (Color32::from_rgb(220, 80, 80), "✖ Error".to_string())
                                }
                            };
                            ui.label(egui::RichText::new(&label).color(color).small().strong());

                            ui.separator();
                            ui.label(egui::RichText::new(&info.name).monospace().small());
                            ui.weak(format!("[{}]", info.plugin_id));

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let id = info.id;
                                    match &info.status {
                                        WorkerStatus::Running => {
                                            if ui.small_button("✖ Cancel").clicked() {
                                                self.workers.send_cmd(id, WorkerCmd::Cancel);
                                            }
                                            if ui.small_button("⏸ Pause").clicked() {
                                                self.workers.send_cmd(id, WorkerCmd::Pause);
                                            }
                                        }
                                        WorkerStatus::Paused(_) => {
                                            if ui.small_button("✖ Cancel").clicked() {
                                                self.workers.send_cmd(id, WorkerCmd::Cancel);
                                            }
                                            if ui.small_button("▶ Resume").clicked() {
                                                self.workers.send_cmd(id, WorkerCmd::Resume);
                                            }
                                        }
                                        _ => {
                                            if ui.small_button("✖ Clear").clicked() {
                                                self.workers.remove_one(id);
                                            }
                                        }
                                    }
                                },
                            );
                        });

                        // Current status / error message
                        let status_line = match &info.status {
                            WorkerStatus::Error(e) => e.as_str(),
                            _ => info.message.as_str(),
                        };
                        if !status_line.is_empty() {
                            ui.label(egui::RichText::new(status_line).small());
                        }

                        // Expandable log
                        if !info.log.is_empty() {
                            egui::CollapsingHeader::new(
                                egui::RichText::new(format!("Log ({} entries)", info.log.len()))
                                    .small(),
                            )
                            .id_salt(info.id)
                            .show(ui, |ui| {
                                ScrollArea::vertical()
                                    .max_height(160.0)
                                    .stick_to_bottom(true)
                                    .id_salt(("log", info.id))
                                    .show(ui, |ui| {
                                        for entry in &info.log {
                                            ui.label(
                                                egui::RichText::new(entry).monospace().small(),
                                            );
                                        }
                                    });
                            });
                        }
                    });
                    ui.add_space(2.0);
                }
            });
        });
    }
}
