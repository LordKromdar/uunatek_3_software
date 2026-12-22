//! One module per workflow-step panel. Each module exposes a `ui`-style
//! entry point taking `&mut PlotterApp`; the navigation shell routes the
//! selected step to its module (see issue #7).

pub(crate) mod documents;
pub(crate) mod machine;
pub(crate) mod pen_change;
pub(crate) mod pens;
pub(crate) mod preview;
pub(crate) mod run;
pub(crate) mod session;

use eframe::egui;

/// A color "pill": a rounded rect filled with the layer's actual color, with
/// the hex string as its label in a contrasting text color (near-black on
/// light colors, white on dark ones, by luminance). The hex string is the
/// layer's name in all lists.
pub(crate) fn color_label(ui: &mut egui::Ui, hex: &str) {
    let (r, g, b) = crate::util::hex_rgb(hex);
    let bg = egui::Color32::from_rgb(r, g, b);
    // Contrasting text color from a small fixed set, chosen by luminance.
    let luminance = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
    let fg = if luminance > 150.0 {
        egui::Color32::from_rgb(30, 30, 30)
    } else {
        egui::Color32::WHITE
    };
    let font = egui::FontId::monospace(12.0);
    let galley = ui.fonts(|f| f.layout_no_wrap(hex.to_string(), font.clone(), fg));
    let pad = ui.style().spacing.button_padding;
    let size = galley.size() + pad * 2.0;
    let (rect, _resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter_at(rect);
    // Fully rounded = pill.
    painter.rect_filled(rect, rect.height() / 2.0, bg);
    painter.text(rect.center(), egui::Align2::CENTER_CENTER, hex, font, fg);
}
