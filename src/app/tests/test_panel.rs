use super::super::*;
use super::scenarios::ALL as SCENARIOS;

fn visible_indices() -> Vec<usize> {
    std::env::var("TIMELINE_TEST_SCENARIOS")
        .ok()
        .map(|v| {
            v.split(',')
                .filter_map(|s| s.trim().parse::<usize>().ok())
                .collect()
        })
        .unwrap_or_else(|| (0..SCENARIOS.len()).collect())
}

impl App {
    pub(in super::super) fn test_panel(&mut self, ctx: &egui::Context) {
        let mut do_close = false;
        let mut do_open_scenario: Option<usize> = None;
        let mut do_step = false;
        let mut do_run_all = false;
        let mut do_reset = false;

        egui::Window::new("Test Scenarios")
            .default_size([480.0, 380.0])
            .collapsible(false)
            .show(ctx, |ui| {
                // ── Header with close ────────────────────────────────────────
                ui.horizontal(|ui| {
                    ui.strong("Scenario:");
                    for i in visible_indices() {
                        let scenario = &SCENARIOS[i];
                        let sel = self.test_runner.as_ref().map(|r| r.scenario_idx) == Some(i);
                        if ui.selectable_label(sel, scenario.name).clicked() {
                            do_open_scenario = Some(i);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button("✕")
                            .on_hover_text("Close and restore project")
                            .clicked()
                        {
                            do_close = true;
                        }
                    });
                });

                ui.separator();

                let Some(runner) = self.test_runner.as_ref() else {
                    ui.weak("Select a scenario above to begin.");
                    return;
                };
                let scenario = &SCENARIOS[runner.scenario_idx];
                let step_idx = runner.step_idx;
                let results = runner.results.clone();
                let done = step_idx >= scenario.steps.len();
                let has_failure = results.iter().any(|r| matches!(r, Some(Err(_))));

                // ── Step list ─────────────────────────────────────────────────
                ScrollArea::vertical()
                    .max_height(220.0)
                    .id_salt("test_steps")
                    .show(ui, |ui| {
                        for (i, step) in scenario.steps.iter().enumerate() {
                            let (icon, color) = match results.get(i).and_then(|r| r.as_ref()) {
                                Some(Ok(())) => ("✓", Color32::from_rgb(80, 200, 80)),
                                Some(Err(_)) => ("✗", Color32::from_rgb(220, 60, 60)),
                                None if i == step_idx => ("▶", Color32::from_rgb(200, 180, 80)),
                                None => ("○", ui.visuals().weak_text_color()),
                            };
                            ui.label(
                                egui::RichText::new(format!("{icon}  {}", step.label)).color(color),
                            );
                            if let Some(Some(Err(msg))) = results.get(i) {
                                ui.indent("err", |ui| {
                                    ui.label(
                                        egui::RichText::new(msg)
                                            .small()
                                            .color(Color32::from_rgb(220, 60, 60)),
                                    );
                                });
                            }
                        }
                    });

                ui.separator();

                // ── Controls ──────────────────────────────────────────────────
                ui.horizontal(|ui| {
                    if !done && !has_failure {
                        if ui.button("Step ▶").clicked() {
                            do_step = true;
                        }
                        if ui.button("Run All ▶▶").clicked() {
                            do_run_all = true;
                        }
                    }
                    if ui.button("Reset").clicked() {
                        do_reset = true;
                    }
                    if ui.button("Close").clicked() {
                        do_close = true;
                    }
                });

                if done && !has_failure {
                    ui.label(
                        egui::RichText::new("All steps passed!")
                            .color(Color32::from_rgb(80, 200, 80)),
                    );
                }
            });

        // ── Apply deferred actions ─────────────────────────────────────────────
        if do_close {
            self.close_test_panel();
            return;
        }
        if let Some(idx) = do_open_scenario {
            self.open_test_scenario(idx);
            return;
        }
        if do_reset {
            let idx = self
                .test_runner
                .as_ref()
                .map(|r| r.scenario_idx)
                .unwrap_or(0);
            self.open_test_scenario(idx); // re-creates fresh temp DB
            return;
        }
        if do_step {
            self.run_next_step();
        }
        if do_run_all {
            loop {
                let should_continue = self.test_runner.as_ref().is_some_and(|r| {
                    r.step_idx < SCENARIOS[r.scenario_idx].steps.len()
                        && !r.results.iter().any(|r| matches!(r, Some(Err(_))))
                });
                if !should_continue {
                    break;
                }
                self.run_next_step();
            }
        }
    }

    fn run_next_step(&mut self) {
        let (scenario_idx, step_idx) = match &self.test_runner {
            Some(r) => (r.scenario_idx, r.step_idx),
            None => return,
        };
        let step_fn = SCENARIOS[scenario_idx].steps[step_idx].run;
        let result = step_fn(self); // runs against self (which is now the test DB)
        let runner = self.test_runner.as_mut().unwrap();
        runner.results[step_idx] = Some(result);
        runner.step_idx += 1;
    }
}
