//! Modal pen-change dialog shown while plotting pauses between layers.

use eframe::egui;
use grbl::Command;

use crate::app::PlotterApp;
use crate::panels::color_label;

pub(crate) fn ui(app: &mut PlotterApp, ctx: &egui::Context) {
    let Some(pc) = &app.pen_change else { return };
    let color = pc.color.clone();
    let pen_name = pc.pen_name.clone();
    let index = pc.job_index;
    let mut open = true;
    egui::Window::new("Pen change")
        .collapsible(false)
        .resizable(false)
        .open(&mut open)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                color_label(ui, &color);
                ui.label(format!("layer {}", index + 1));
            });
            if let Some(name) = &pen_name {
                ui.label(egui::RichText::new(format!("Pen: {name}")).strong());
            } else {
                ui.label("No pen bound — plot in layer order.");
            }
            ui.separator();
            ui.vertical_centered(|ui| {
                if ui.button("OK, continue").clicked() {
                    app.pen_change = None;
                    app.machine.send(Command::ConfirmPenChange);
                }
                if ui.button("Stop plot").clicked() {
                    app.pen_change = None;
                    app.machine.send(Command::Stop);
                }
            });
        });
    if !open {
        // Window closed via the X: treat as stop, not continue.
        app.pen_change = None;
        app.machine.send(Command::Stop);
    }
}
