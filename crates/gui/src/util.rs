//! Small shared helpers: the background SVG load result, persistence of
//! the last file-dialog directory, and hex-color parsing.

use std::path::PathBuf;

use eframe::egui;

/// Result of a background SVG load.
pub(crate) enum LoadResult {
    Loaded(svg2gcode::Artwork),
    Failed(String),
}

/// Where the GUI persists the last file-dialog directory: inside the same
/// per-user config dir as the settings (`~/.config/plotte.rs/`).
pub(crate) fn state_file() -> Option<PathBuf> {
    let dir = config::JobSettings::default_path()?.parent()?.to_path_buf();
    Some(dir.join("last_dir.txt"))
}

pub(crate) fn load_last_dir() -> Option<PathBuf> {
    let text = std::fs::read_to_string(state_file()?).ok()?;
    let dir = PathBuf::from(text.trim());
    dir.is_dir().then_some(dir)
}

pub(crate) fn hex_rgb(hex: &str) -> (u8, u8, u8) {
    let hex = hex.trim_start_matches('#');
    if hex.len() == 6 {
        if let Ok(v) = u32::from_str_radix(hex, 16) {
            return (
                ((v >> 16) & 0xff) as u8,
                ((v >> 8) & 0xff) as u8,
                (v & 0xff) as u8,
            );
        }
    }
    (0, 0, 0)
}

pub(crate) fn hex_to_color32(hex: &str) -> egui::Color32 {
    let (r, g, b) = hex_rgb(hex);
    egui::Color32::from_rgb(r, g, b)
}

pub(crate) fn color32_to_hex(c: egui::Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}
