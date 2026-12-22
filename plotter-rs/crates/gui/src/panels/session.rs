//! "Session & log" step: saving/loading plot settings. (Full session
//! save/load and log export are issue #6 and will extend this panel;
//! the console log itself is the always-visible bottom panel.)

use config::JobSettings;
use eframe::egui;

use crate::app::PlotterApp;

pub(crate) fn ui(app: &mut PlotterApp, ui: &mut egui::Ui) {
    egui::Grid::new("session")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Settings");
            ui.horizontal(|ui| {
                if ui.button("Save settings...").clicked() {
                    if let Some(path) = app
                        .file_dialog()
                        .set_file_name("plot-settings.toml")
                        .add_filter("TOML", &["toml"])
                        .save_file()
                    {
                        app.remember_dir(&path);
                        match app.settings.save(&path) {
                            Ok(()) => app.log(format!("Settings saved to {}", path.display())),
                            Err(e) => app.log(format!("Save failed: {e:#}")),
                        }
                    }
                }
                if ui.button("Load settings...").clicked() {
                    if let Some(path) = app
                        .file_dialog()
                        .add_filter("TOML", &["toml"])
                        .pick_file()
                    {
                        app.remember_dir(&path);
                        match JobSettings::load(&path) {
                            Ok(s) => {
                                app.settings = s;
                                app.log(format!("Settings loaded from {}", path.display()));
                            }
                            Err(e) => app.log(format!("Load failed: {e:#}")),
                        }
                    }
                }
            });
            ui.end_row();
        });
}
