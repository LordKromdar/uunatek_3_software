//! Navigation shell (issue #7): three columns — a steps sidebar with one
//! entry per workflow step (collapsible to an icon-only rail to save
//! screen space), the selected step's panel (fixed width, NOT
//! collapsible), and the live preview in the central panel — plus a
//! status bar at the bottom and the pen-change modal. (The console log
//! pane is covered by issue #6.)

use eframe::egui;

use crate::app::PlotterApp;
use crate::panels;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Documents,
    Machine,
    Pens,
    Run,
    Session,
}

impl Step {
    pub(crate) const ALL: [Step; 5] = [
        Step::Documents,
        Step::Machine,
        Step::Pens,
        Step::Run,
        Step::Session,
    ];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Step::Documents => "Documents",
            Step::Machine => "Machine",
            Step::Pens => "Pens & layers",
            Step::Run => "Run",
            Step::Session => "Session & log",
        }
    }

    /// Phosphor icon (regular variant) for the step entry; shown alone
    /// when the sidebar is collapsed to the icon-only rail.
    fn icon(self) -> &'static str {
        match self {
            Step::Documents => egui_phosphor::regular::FILES,
            Step::Machine => egui_phosphor::regular::GEAR_SIX,
            Step::Pens => egui_phosphor::regular::PEN_NIB,
            Step::Run => egui_phosphor::regular::PLAY,
            Step::Session => egui_phosphor::regular::FLOPPY_DISK,
        }
    }
}

/// Height of the header row at the top of the sidebar and the step panel,
/// so the two headers align.
const HEADER_H: f32 = 30.0;

pub(crate) fn ui(app: &mut PlotterApp, ctx: &egui::Context) {
    // Status bar: current file (name only) on the left, connection state
    // as an icon on the right.
    egui::TopBottomPanel::bottom("status_bar")
        .exact_height(26.0)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                let name = app
                    .active_document()
                    .map(|d| d.name())
                    .unwrap_or_else(|| "no file".to_string());
                ui.label(format!("{}  {name}", egui_phosphor::regular::FILE_SVG));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (icon, color, tip) = if app.connected {
                        (
                            egui_phosphor::regular::LINK,
                            egui::Color32::GREEN,
                            "connected",
                        )
                    } else {
                        (
                            egui_phosphor::regular::LINK_BREAK,
                            egui::Color32::RED,
                            "disconnected",
                        )
                    };
                    ui.colored_label(color, icon).on_hover_text(tip);
                });
            });
        });

    let collapsed = app.steps_collapsed;
    let rail_width = if collapsed { 48.0 } else { 180.0 };
    egui::SidePanel::left("steps")
        .resizable(false)
        .min_width(rail_width)
        .max_width(rail_width)
        .show(ctx, |ui| {
            // Header: app name on the left, collapse toggle right-aligned.
            // When collapsed to the icon rail, only the toggle is shown.
            ui.allocate_ui(egui::vec2(ui.available_width(), HEADER_H), |ui| {
                ui.horizontal(|ui| {
                    if !collapsed {
                        ui.label(egui::RichText::new("plotte.rs").heading());
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let toggle = if collapsed {
                            egui_phosphor::regular::CARET_RIGHT
                        } else {
                            egui_phosphor::regular::CARET_LEFT
                        };
                        if ui.add(egui::Button::new(toggle).frame(false)).clicked() {
                            app.steps_collapsed = !collapsed;
                        }
                    });
                });
            });
            for step in Step::ALL {
                let selected = app.step == step;
                let label = if collapsed {
                    step.icon().to_string()
                } else {
                    format!("{}  {}", step.icon(), step.title())
                };
                if ui.selectable_label(selected, label).clicked() {
                    app.step = step;
                }
            }
        });

    egui::SidePanel::left("step_panel")
        .resizable(false)
        .default_width(360.0)
        .min_width(360.0)
        .max_width(360.0)
        .show(ctx, |ui| {
            ui.allocate_ui(egui::vec2(ui.available_width(), HEADER_H), |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(app.step.title()).heading());
                });
            });
            match app.step {
                Step::Documents => panels::documents::ui(app, ui),
                Step::Machine => {
                    ui.label(egui::RichText::new("UUNATEK iDraw v2.0 A3"));
                    ui.label(egui::RichText::new("Connection").heading());
                    panels::machine::connection(app, ui);
                    ui.label(egui::RichText::new("Configuration").heading());
                    panels::machine::settings(app, ui);
                    ui.label(egui::RichText::new("Manual control").heading());
                    panels::machine::manual(app, ui);
                }
                Step::Pens => panels::pens::ui(app, ui),
                Step::Run => panels::run::ui(app, ui),
                Step::Session => panels::session::ui(app, ui),
            }
        });

    egui::CentralPanel::default().show(ctx, |ui| {
        panels::preview::ui(app, ui);
    });

    panels::pen_change::ui(app, ctx);
}
