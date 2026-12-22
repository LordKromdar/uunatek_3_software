//! "Run" step: plot/pause/stop controls, progress, and G-code export.
//! (The cross-document plot queue is issue #4 and will extend this panel.)

use eframe::egui;
use grbl::Command;

use crate::app::PlotterApp;
use crate::panels::color_label;

pub(crate) fn ui(app: &mut PlotterApp, ui: &mut egui::Ui) {
    egui::Grid::new("run")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Job");
            ui.horizontal(|ui| {
                let can_plot = app.has_artwork() && app.connected && !app.plotting;
                if ui
                    .add_enabled(can_plot, egui::Button::new("Plot"))
                    .clicked()
                {
                    if let Some(job) = app.build_job() {
                        if job.layers.is_empty() {
                            app.log("No layers ticked -- nothing to plot.");
                        } else {
                            let n = job.total_lines();
                            app.log(format!(
                                "Starting plot: {} layer(s), {} lines.",
                                job.layers.len(),
                                n
                            ));
                            app.job_layers = app.selected_layers();
                            app.machine.send(Command::SendJob(job));
                        }
                    }
                }
                if app.plotting {
                    let (pause_label, cmd) = if app.paused {
                        ("Resume", Command::Resume)
                    } else {
                        ("Pause", Command::Pause)
                    };
                    if ui.button(pause_label).clicked() {
                        app.machine.send(cmd);
                    }
                    if ui.button("Stop").clicked() {
                        app.machine.send(Command::Stop);
                    }
                }
                let can_save = app.has_artwork() && !app.plotting;
                if ui.add_enabled(can_save, egui::Button::new("Save G-code...")).clicked() {
                    app.save_gcode_to = app
                        .file_dialog()
                        .set_file_name("plot.gcode")
                        .add_filter("G-code", &["gcode", "nc"])
                        .save_file();
                }
            });
            ui.end_row();
            ui.label("Progress");
            let (done, total) = app.progress;
            ui.add(
                egui::ProgressBar::new(done as f32 / total.max(1) as f32)
                    .text(format!("{done}/{total}")),
            );
            ui.end_row();
        });

    // Save-G-code dialog result handling.
    if let Some(path) = app.save_gcode_to.take() {
        app.remember_dir(&path);
        match app.save_gcode(&path) {
            Ok(n) => app.log(format!("Saved {n} lines to {}", path.display())),
            Err(e) => app.log(format!("Save failed: {e:#}")),
        }
    }

    // Flat list of all doc x layer combinations, with a per-entry state
    // icon: done / doing / todo. (Progressive queue across documents is
    // issue #4; for now only the active document plots.)
    ui.label(egui::RichText::new("Queue").heading());
    let mut any = false;
    egui::ScrollArea::vertical().show(ui, |ui| {
        // One grid for the whole queue: columns align across all rows, so a
        // long filename widens the column uniformly instead of pushing
        // only its own row sideways.
        egui::Grid::new("queue_list").num_columns(4).show(ui, |ui| {
            for (di, doc) in app.documents.iter().enumerate() {
                let Some(art) = &doc.artwork else { continue };
                for (li, layer) in art.layers.iter().enumerate() {
                    any = true;
                    let enabled = doc.layer_enabled.get(li).copied().unwrap_or(false);
                    let (icon, icon_color) = if app.done.contains(&(di, li)) {
                        (egui_phosphor::regular::CHECK_CIRCLE, egui::Color32::GREEN)
                    } else if app.doing == Some((di, li)) {
                        (
                            egui_phosphor::regular::SPINNER_GAP,
                            egui::Color32::from_rgb(51, 154, 240),
                        )
                    } else {
                        (
                            egui_phosphor::regular::CIRCLE,
                            ui.visuals().widgets.inactive.text_color(),
                        )
                    };
                    let dim = ui.visuals().widgets.inactive.text_color();
                    ui.colored_label(icon_color, icon);
                    let name = doc.name();
                    if enabled {
                        ui.label(name);
                    } else {
                        ui.label(egui::RichText::new(name).color(dim));
                    }
                    color_label(ui, &layer.color);
                    ui.label(format!("{} paths", layer.polylines.len()));
                    ui.end_row();
                }
            }
            if !any {
                ui.label("No layers yet - open an SVG first.");
            }
        });
    });
}
