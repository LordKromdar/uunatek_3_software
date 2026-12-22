//! "Pens & layers" step: the pen library (add / remove / rename / recolor
//! pens) and a tree of all open documents and their layers in ONE grid, with
//! a pen selector per layer row. Columns align across all rows: toggle /
//! name / pen / count.

use eframe::egui;

use crate::app::{Pen, PlotterApp};
use crate::panels::color_label;
use crate::util::{color32_to_hex, hex_to_color32};

/// Tri-state of a document's layer selection.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CheckState {
    All,
    None,
    Partial,
}

fn check_state(enabled: &[bool]) -> CheckState {
    let n = enabled.iter().filter(|e| **e).count();
    if n == 0 {
        CheckState::None
    } else if n == enabled.len() {
        CheckState::All
    } else {
        CheckState::Partial
    }
}

fn check_state_icon(state: CheckState) -> &'static str {
    match state {
        CheckState::All => egui_phosphor::regular::CHECK_SQUARE,
        CheckState::None => egui_phosphor::regular::SQUARE,
        CheckState::Partial => egui_phosphor::regular::MINUS_SQUARE,
    }
}

/// Edits requested while rendering; applied afterwards (borrow checker).
enum Act {
    Doc(usize),
    Layer(usize, usize),
    Expand(usize),
    Pen(usize, usize, Option<usize>),
}

/// A plain clickable label: no button chrome, no selection highlight.
fn clickable_label(ui: &mut egui::Ui, text: egui::RichText) -> egui::Response {
    ui.add(egui::Label::new(text).sense(egui::Sense::click()))
}

pub(crate) fn ui(app: &mut PlotterApp, ui: &mut egui::Ui) {
    pen_library(app, ui);
    ui.label(egui::RichText::new("Layers").heading());
    tree(app, ui);
}

/// The pen library: one grid row per pen — [color picker] [name] [remove].
fn pen_library(app: &mut PlotterApp, ui: &mut egui::Ui) {
    ui.label(egui::RichText::new("Pens").heading());
    let mut remove = None;
    let mut add = false;
    egui::Grid::new("pen_library").num_columns(3).show(ui, |ui| {
        for pi in 0..app.pens.len() {
            let pen = &mut app.pens[pi];
            let mut c = hex_to_color32(&pen.color);
            if ui.color_edit_button_srgba(&mut c).changed() {
                pen.color = color32_to_hex(c);
            }
            ui.add(egui::TextEdit::singleline(&mut pen.name).desired_width(140.0));
            let del = ui
                .add(egui::Label::new(egui_phosphor::regular::X).sense(egui::Sense::click()))
                .on_hover_text("Remove pen");
            if del.clicked() {
                remove = Some(pi);
            }
            ui.end_row();
        }
        ui.label("");
        if ui
            .button(format!("{}  Add pen", egui_phosphor::regular::PLUS))
            .clicked()
        {
            add = true;
        }
        ui.label("");
        ui.end_row();
    });
    if add {
        app.pens.push(Pen {
            name: format!("Pen {}", app.pens.len() + 1),
            color: "#888888".to_string(),
        });
    }
    if let Some(pi) = remove {
        app.remove_pen(pi);
    }
}

/// The document/layer tree in a single grid (4 columns), with a pen
/// selector per layer row.
fn tree(app: &mut PlotterApp, ui: &mut egui::Ui) {
    if app.documents.is_empty() {
        ui.label("No documents open.");
        return;
    }
    let pen_names: Vec<String> = app.pens.iter().map(|p| p.name.clone()).collect();
    let mut actions = Vec::new();
    egui::ScrollArea::vertical().show(ui, |ui| {
        egui::Grid::new("layer_tree").num_columns(4).show(ui, |ui| {
            for di in 0..app.documents.len() {
                let (name, expanded, state, layer_rows) = {
                    let doc = &app.documents[di];
                    let rows: Vec<(String, usize)> = doc
                        .artwork
                        .as_ref()
                        .map(|a| {
                            a.layers
                                .iter()
                                .map(|l| (l.color.clone(), l.polylines.len()))
                                .collect()
                        })
                        .unwrap_or_default();
                    (
                        doc.name(),
                        doc.expanded,
                        check_state(&doc.layer_enabled),
                        rows,
                    )
                };

                // Document header: [tri-state] [caret + name] [] [count]
                let check = ui
                    .add(egui::Label::new(check_state_icon(state)).sense(egui::Sense::click()))
                    .on_hover_text("Toggle all layers of this document");
                if check.clicked() {
                    actions.push(Act::Doc(di));
                }
                let caret = if expanded {
                    egui_phosphor::regular::CARET_DOWN
                } else {
                    egui_phosphor::regular::CARET_RIGHT
                };
                let head =
                    clickable_label(ui, egui::RichText::new(format!("{caret}  {name}")).strong())
                        .on_hover_text("Collapse/expand");
                if head.clicked() {
                    actions.push(Act::Expand(di));
                }
                ui.label("");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!("{} layers", layer_rows.len()));
                });
                ui.end_row();

                if expanded {
                    for (row, (color, n_paths)) in layer_rows.iter().enumerate() {
                        let mut enabled = app.documents[di]
                            .layer_enabled
                            .get(row)
                            .copied()
                            .unwrap_or(false);
                        if ui.add(egui::Checkbox::new(&mut enabled, "")).clicked() {
                            actions.push(Act::Layer(di, row));
                        }
                        ui.horizontal(|ui| {
                            ui.add_space(ui.style().spacing.indent);
                            color_label(ui, color);
                        });
                        // Pen selector for this layer.
                        let current = app.documents[di].layer_pen.get(row).copied().flatten();
                        let mut sel = current;
                        egui::ComboBox::from_id_salt(("pen_sel", di, row))
                            .selected_text(match sel {
                                Some(p) => pen_names
                                    .get(p)
                                    .cloned()
                                    .unwrap_or_else(|| "?".to_string()),
                                None => "auto".to_string(),
                            })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut sel, None, "auto (match color)");
                                for (pi, name) in pen_names.iter().enumerate() {
                                    ui.selectable_value(&mut sel, Some(pi), name.clone());
                                }
                            });
                        if sel != current {
                            actions.push(Act::Pen(di, row, sel));
                        }
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                ui.label(format!("{n_paths} paths"));
                            },
                        );
                        ui.end_row();
                    }
                }
            }
        });
    });

    for act in actions {
        match act {
            Act::Doc(di) => {
                let doc = &mut app.documents[di];
                let all = check_state(&doc.layer_enabled) == CheckState::All;
                for e in &mut doc.layer_enabled {
                    *e = !all;
                }
            }
            Act::Layer(di, row) => {
                if let Some(e) = app.documents[di].layer_enabled.get_mut(row) {
                    *e = !*e;
                }
            }
            Act::Expand(di) => {
                app.documents[di].expanded = !app.documents[di].expanded;
            }
            Act::Pen(di, row, sel) => {
                if let Some(lp) = app.documents[di].layer_pen.get_mut(row) {
                    *lp = sel;
                }
            }
        }
    }
}
