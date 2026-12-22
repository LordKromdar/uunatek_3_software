//! "Machine" step: plot settings, park corner, serial connection and
//! manual machine control.

use config::ParkCorner;
use eframe::egui;
use egui::Widget;
use grbl::Command;

use crate::app::PlotterApp;

pub(crate) fn settings(app: &mut PlotterApp, ui: &mut egui::Ui) {
    let mut reload_needed = false;
    egui::Grid::new("settings")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Machine W x H (mm)");
            ui.horizontal(|ui| {
                egui::DragValue::new(&mut app.settings.machine_width_mm)
                    .range(1.0..=2000.0)
                    .speed(1.0)
                    .ui(ui);
                egui::DragValue::new(&mut app.settings.machine_height_mm)
                    .range(1.0..=2000.0)
                    .speed(1.0)
                    .ui(ui);
            });
            ui.end_row();

            ui.label("Safety margin (mm)");
            egui::DragValue::new(&mut app.settings.safety_margin_mm)
                .range(0.0..=100.0)
                .speed(0.5)
                .ui(ui);
            ui.end_row();

            ui.label("Pen-up / pen-down Z");
            ui.horizontal(|ui| {
                egui::DragValue::new(&mut app.settings.pen_up_z)
                    .range(0.0..=10.0)
                    .speed(0.5)
                    .ui(ui);
                egui::DragValue::new(&mut app.settings.pen_down_z)
                    .range(0.0..=10.0)
                    .speed(0.5)
                    .ui(ui);
            });
            ui.end_row();

            ui.label("Draw feed (mm/min)");
            egui::DragValue::new(&mut app.settings.draw_feed)
                .range(100.0..=30000.0)
                .speed(100.0)
                .ui(ui);
            ui.end_row();

            ui.label("Z feed (mm/min)");
            egui::DragValue::new(&mut app.settings.z_feed)
                .range(100.0..=5000.0)
                .speed(100.0)
                .ui(ui);
            ui.end_row();

            ui.label("Curve quality (mm)");
            ui.horizontal(|ui| {
                let mut quality = app.settings.flatness_mm;
                egui::ComboBox::from_id_salt("quality")
                    .selected_text(svg2gcode::fmt_num(quality))
                    .show_ui(ui, |ui| {
                        for (name, q) in [
                            ("Draft 0.5", 0.5),
                            ("Standard 0.2", 0.2),
                            ("Fine 0.05", 0.05),
                            ("Ultra fine 0.02", 0.02),
                        ] {
                            if ui.selectable_label(quality == q, name).clicked() && quality != q {
                                quality = q;
                            }
                        }
                    });
                if quality != app.settings.flatness_mm {
                    app.settings.flatness_mm = quality;
                    reload_needed = true;
                }
            });
            ui.end_row();

            ui.label("Rapids for travel");
            ui.checkbox(&mut app.settings.use_rapids, "G0 (uncapped)");
            ui.end_row();
        });

    park_corner(app, ui);

    if reload_needed {
        // Re-parse every loaded document at the new curve quality.
        let loaded: Vec<usize> = (0..app.documents.len())
            .filter(|&i| app.documents[i].artwork.is_some())
            .collect();
        for i in loaded {
            app.reload_document(i);
        }
    }
}

/// Machine-bed rectangle with a radio button at each corner; the
/// selected corner is where the pen parks before/after plotting.
fn park_corner(app: &mut PlotterApp, ui: &mut egui::Ui) {
    ui.label("Start position (park corner)");
    let (rect, _resp) = ui.allocate_exact_size(egui::vec2(280.0, 170.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    // Bed rectangle, drawn proportional to the configured W x H.
    let avail = rect.size() - egui::vec2(40.0, 40.0);
    let w = app.settings.machine_width_mm.max(1.0);
    let h = app.settings.machine_height_mm.max(1.0);
    let s = (avail.x as f64 / w).min(avail.y as f64 / h);
    let bed = egui::Rect::from_center_size(
        rect.center(),
        egui::vec2((w * s) as f32, (h * s) as f32),
    );
    painter.rect_stroke(
        bed,
        1.0,
        egui::Stroke::new(1.0_f32, egui::Color32::GRAY),
        egui::StrokeKind::Middle,
    );
    painter.text(
        bed.center(),
        egui::Align2::CENTER_CENTER,
        format!(
            "{} x {} mm",
            svg2gcode::fmt_num(app.settings.machine_width_mm),
            svg2gcode::fmt_num(app.settings.machine_height_mm)
        ),
        egui::FontId::proportional(11.0),
        egui::Color32::GRAY,
    );
    let corners = [
        (ParkCorner::TopLeft, bed.left_top()),
        (ParkCorner::TopRight, bed.right_top()),
        (ParkCorner::BottomLeft, bed.left_bottom()),
        (ParkCorner::BottomRight, bed.right_bottom()),
    ];
    for (corner, pos) in corners {
        let r = 9.0_f32;
        let circle = egui::Rect::from_center_size(pos, egui::vec2(2.0 * r, 2.0 * r));
        let resp = ui.interact(
            circle,
            ui.id().with(("park_corner", format!("{corner:?}"))),
            egui::Sense::click(),
        );
        let selected = app.settings.park_corner == corner;
        painter.circle_stroke(pos, r, egui::Stroke::new(1.5_f32, egui::Color32::DARK_GRAY));
        if selected {
            painter.circle_filled(pos, r * 0.55, egui::Color32::from_rgb(204, 68, 68));
        }
        if resp.clicked() {
            app.settings.park_corner = corner;
        }
    }
}

pub(crate) fn connection(app: &mut PlotterApp, ui: &mut egui::Ui) {
    egui::Grid::new("machine_connection")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Port");
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("port")
                    .selected_text(if app.ports.is_empty() {
                        "(no ports)".to_string()
                    } else {
                        format!("{} ({})", app.ports[app.port_sel.min(app.ports.len() - 1)].0,
                            app.ports[app.port_sel.min(app.ports.len() - 1)].1)
                    })
                    .show_ui(ui, |ui| {
                        for (i, (dev, desc)) in app.ports.iter().enumerate() {
                            ui.selectable_value(&mut app.port_sel, i, format!("{dev}  ({desc})"));
                        }
                    });
                if ui.button("Refresh").clicked() {
                    app.ports = grbl::list_serial_ports();
                    app.port_sel = app.port_sel.min(app.ports.len().saturating_sub(1));
                }
            });
            ui.end_row();
            ui.label("Connection");
            ui.horizontal(|ui| {
                let connect = ui.add_enabled(
                    !app.connected,
                    egui::Button::new(format!("{}  Connect", egui_phosphor::regular::PLUG)),
                );
                if connect.clicked() {
                    if let Some((dev, _)) = app.ports.get(app.port_sel) {
                        app.machine.send(Command::Connect(dev.clone()));
                    } else {
                        app.log("No serial port selected.");
                    }
                }
                let disconnect = ui.add_enabled(
                    app.connected,
                    egui::Button::new(format!("{}  Disconnect", egui_phosphor::regular::LINK_BREAK)),
                );
                if disconnect.clicked() {
                    app.machine.send(Command::Disconnect);
                }
            });
            ui.end_row();
            if let Some(state) = &app.status {
                ui.label("State");
                ui.label(state);
                ui.end_row();
            }
        });
}

pub(crate) fn manual(app: &mut PlotterApp, ui: &mut egui::Ui) {
    let busy = app.plotting;
    egui::Grid::new("machine_manual")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Pen");
            ui.horizontal(|ui| {
                let z = app.settings.pen_up_z;
                let zf = app.settings.z_feed;
                ui.add_enabled(!busy, egui::Button::new("Pen up")).clicked().then(|| {
                    app.machine.send(Command::SendLines(vec![
                        "G90".into(),
                        format!("G1 Z{} F{}", svg2gcode::fmt_num(z), svg2gcode::fmt_num(zf)),
                    ]))
                });
                let z = app.settings.pen_down_z;
                let zf = app.settings.z_feed;
                ui.add_enabled(!busy, egui::Button::new("Pen down")).clicked().then(|| {
                    app.machine.send(Command::SendLines(vec![
                        "G90".into(),
                        format!("G1 Z{} F{}", svg2gcode::fmt_num(z), svg2gcode::fmt_num(zf)),
                    ]))
                });
            });
            ui.end_row();
            ui.label("Controller");
            ui.horizontal(|ui| {
                ui.add_enabled(!busy, egui::Button::new("Machine home ($H)")).clicked().then(|| {
                    app.machine.send(Command::SendLines(vec!["$H".into()]))
                });
                ui.add_enabled(!busy, egui::Button::new("Unlock ($X)")).clicked().then(|| {
                    app.machine.send(Command::SendLines(vec!["$X".into()]))
                });
            });
            ui.end_row();
            ui.label("Position");
            let (px, py) = app.settings.park_position();
            ui.add_enabled(!busy, egui::Button::new("Go to start position"))
                .clicked()
                .then(|| {
                    app.machine.send(Command::SendLines(vec![
                        "G90".into(),
                        format!("G0 X{} Y{}", svg2gcode::fmt_num(px), svg2gcode::fmt_num(py)),
                    ]))
                });
            ui.end_row();
        });
}
