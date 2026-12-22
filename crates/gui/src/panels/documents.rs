//! "Documents" step: open SVG images into the session, and manage the
//! open documents (select the active one, reload from disk, close).

use eframe::egui;

use crate::app::PlotterApp;

pub(crate) fn ui(app: &mut PlotterApp, ui: &mut egui::Ui) {
    egui::Grid::new("documents")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Artwork");
            if ui
                .button(format!(
                    "{}  Open SVG...",
                    egui_phosphor::regular::FOLDER_OPEN
                ))
                .clicked()
            {
                if let Some(path) = app
                    .file_dialog()
                    .add_filter("SVG", &["svg"])
                    .pick_file()
                {
                    app.remember_dir(&path);
                    app.open_svg(path);
                }
            }
            ui.end_row();
        });

    if app.documents.is_empty() {
        ui.label("No documents open.");
        return;
    }
    ui.label(egui::RichText::new("Open documents").heading());

    let mut select = None;
    let mut reload = None;
    let mut close = None;
    // One grid for ALL rows, so the columns align across documents
    // regardless of name length or layer count.
    egui::ScrollArea::vertical().show(ui, |ui| {
        egui::Grid::new("doc_list").num_columns(3).show(ui, |ui| {
            for i in 0..app.documents.len() {
                let name = app.documents[i].name();
                let loading = app.documents[i].loader.is_some();
                let n_layers = app
                    .documents[i]
                    .artwork
                    .as_ref()
                    .map(|a| a.layers.len())
                    .unwrap_or(0);
                let label = format!("{}  {name}", egui_phosphor::regular::FILE_SVG);
                let text = if app.active == i {
                    egui::RichText::new(label).strong()
                } else {
                    egui::RichText::new(label)
                };
                let resp = ui.add(egui::Label::new(text).sense(egui::Sense::click()));
                if resp.clicked() {
                    select = Some(i);
                }
                ui.label(if loading {
                    "loading...".to_string()
                } else {
                    format!("{n_layers} layers")
                });
                ui.horizontal(|ui| {
                    let reload_btn = ui
                        .add_enabled(
                            !loading,
                            egui::Label::new(egui_phosphor::regular::ARROW_CLOCKWISE)
                                .sense(egui::Sense::click()),
                        )
                        .on_hover_text("Reload from disk");
                    if reload_btn.clicked() {
                        reload = Some(i);
                    }
                    let close_btn = ui
                        .add(
                            egui::Label::new(egui_phosphor::regular::X).sense(egui::Sense::click()),
                        )
                        .on_hover_text("Close document");
                    if close_btn.clicked() {
                        close = Some(i);
                    }
                });
                ui.end_row();
            }
        });
    });

    if let Some(i) = select {
        app.active = i;
    }
    if let Some(i) = reload {
        app.reload_document(i);
    }
    if let Some(i) = close {
        app.close_document(i);
    }
}
