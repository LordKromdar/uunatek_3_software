//! Theme and icon setup (issue #7): the stock egui dark/light themes
//! following the OS setting, plus the Phosphor icon font used by the
//! navigation shell. No custom `Visuals` — if a design language is ever
//! wanted, it goes here and only here.

use eframe::egui;

/// Stock dark/light theme following the OS preference, falling back to
/// dark (egui 0.31 keeps this in `egui::Options`). Spacing is applied to
/// both the dark and light styles, so it survives OS theme switches.
pub(crate) fn install_theme(ctx: &egui::Context) {
    ctx.options_mut(|o| {
        o.theme_preference = egui::ThemePreference::System;
        o.fallback_theme = egui::Theme::Dark;
        for style in [&mut o.dark_style, &mut o.light_style] {
            apply_spacing(std::sync::Arc::make_mut(style));
        }
    });
    ctx.style_mut(apply_spacing);
}

/// Central spacing: all breathing room in the UI comes from these
/// `egui::Spacing` values — panels must not add ad-hoc `ui.add_space`.
fn apply_spacing(style: &mut egui::Style) {
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(14.0, 6.0);
    style.spacing.interact_size = egui::vec2(40.0, 28.0);
    style.spacing.indent = 20.0;
    style.spacing.window_margin = egui::Margin::same(10);
    style.spacing.menu_margin = egui::Margin::same(8);
}

/// Register the Phosphor icon font as a fallback, so icon constants can be
/// mixed into any text label.
pub(crate) fn install_icons(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    ctx.set_fonts(fonts);
}
