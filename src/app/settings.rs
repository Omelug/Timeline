use super::*;
use crate::keybinds::key_to_str;

const ACTIONS: &[(&str, &str)] = &[
    ("undo", "Undo"),
    ("redo", "Redo"),
    ("save", "Save / Create"),
    ("delete", "Delete"),
    ("test_panel", "Test panel"),
];

impl App {
    pub(super) fn settings_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_settings;

        // If capturing, grab next key event (Escape cancels)
        if self.settings_capturing.is_some() {
            let captured = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        repeat: false,
                        ..
                    } => Some((*key, *modifiers)),
                    _ => None,
                })
            });
            if let Some((key, mods)) = captured {
                if key == egui::Key::Escape {
                    self.settings_capturing = None;
                } else if let Some(key_str) = key_to_str(key) {
                    let action = self.settings_capturing.take().unwrap();
                    let new_bind =
                        crate::keybinds::Keybind::new(key_str, mods.ctrl, mods.shift, mods.alt);
                    match action.as_str() {
                        "undo" => self.keybinds.undo = new_bind,
                        "redo" => self.keybinds.redo = new_bind,
                        "save" => self.keybinds.save = new_bind,
                        "delete" => self.keybinds.delete = new_bind,
                        "test_panel" => self.keybinds.test_panel = new_bind,
                        _ => {}
                    }
                    self.save_keybinds();
                }
            }
        }

        egui::Window::new("Settings")
            .open(&mut open)
            .default_size([340.0, 260.0])
            .resizable(false)
            .show(ctx, |ui| {
                ui.strong("Keybinds");
                ui.add_space(4.0);

                egui::Grid::new("keybinds_grid")
                    .num_columns(3)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.weak("Action");
                        ui.weak("Binding");
                        ui.weak("");
                        ui.end_row();

                        for (action_key, label) in ACTIONS {
                            let current = match *action_key {
                                "undo" => self.keybinds.undo.display(),
                                "redo" => self.keybinds.redo.display(),
                                "save" => self.keybinds.save.display(),
                                "delete" => self.keybinds.delete.display(),
                                "test_panel" => self.keybinds.test_panel.display(),
                                _ => String::new(),
                            };
                            ui.label(*label);

                            let is_capturing =
                                self.settings_capturing.as_deref() == Some(action_key);
                            if is_capturing {
                                ui.label(
                                    egui::RichText::new("press a key…")
                                        .italics()
                                        .color(Color32::from_rgb(200, 180, 80)),
                                );
                                if ui.small_button("Cancel").clicked() {
                                    self.settings_capturing = None;
                                }
                            } else {
                                ui.label(egui::RichText::new(current).monospace());
                                if ui.small_button("Change").clicked() {
                                    self.settings_capturing = Some(action_key.to_string());
                                }
                            }
                            ui.end_row();
                        }
                    });

                ui.add_space(8.0);
                if ui.button("Reset to defaults").clicked() {
                    self.keybinds = KeybindsConfig::default();
                    self.save_keybinds();
                }

                #[cfg(not(target_arch = "wasm32"))]
                {
                    ui.add_space(12.0);
                    ui.separator();
                    ui.strong("Workers");
                    ui.add_space(4.0);
                    let changed = ui
                        .checkbox(
                            &mut self.app_settings.restart_workers_on_startup,
                            "Restart active workers on startup",
                        )
                        .changed();
                    if changed {
                        self.save_app_settings();
                    }
                }
            });

        self.show_settings = open;
    }
}
