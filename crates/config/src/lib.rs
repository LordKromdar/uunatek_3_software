//! Shared configuration: machine caps read from the plotter and job
//! settings stored in TOML files.
//!
//! Split mirrors the Python original: `MachineCaps` comes from `$$` on
//! the board (domain: printer interaction), `JobSettings` is user
//! state persisted to disk (domain: conversion config).

use serde::{Deserialize, Serialize};

/// GRBL firmware settings that matter for plotting, read via `$$`.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default)]
pub struct MachineCaps {
    /// $110: max feed rate X, mm/min.
    pub max_feed_x: f64,
    /// $111: max feed rate Y, mm/min.
    pub max_feed_y: f64,
    /// $120: acceleration X, mm/s^2.
    pub accel_x: f64,
    /// $121: acceleration Y, mm/s^2.
    pub accel_y: f64,
    /// $130/$131: max travel (soft limits), mm.
    pub max_travel_x: f64,
    pub max_travel_y: f64,
    /// $22: homing enabled.
    pub homing_enabled: bool,
    /// $11: junction deviation (reported for speed advice).
    pub junction_deviation: f64,
}

impl MachineCaps {
    /// Parse GRBL `$$` response lines, e.g. `$110=12000.000`.
    pub fn from_setting_lines<'a, I: IntoIterator<Item = &'a str>>(
        lines: I,
    ) -> Self {
        let mut caps = Self::default();
        for line in lines {
            let Some((num, value)) = parse_setting(line) else {
                continue;
            };
            match num {
                11 => caps.junction_deviation = value,
                22 => caps.homing_enabled = value != 0.0,
                110 => caps.max_feed_x = value,
                111 => caps.max_feed_y = value,
                120 => caps.accel_x = value,
                121 => caps.accel_y = value,
                130 => caps.max_travel_x = value,
                131 => caps.max_travel_y = value,
                _ => {}
            }
        }
        caps
    }

    /// The feed rate the firmware will actually enforce.
    pub fn feed_cap(&self) -> f64 {
        self.max_feed_x.min(self.max_feed_y)
    }
}

fn parse_setting(line: &str) -> Option<(u32, f64)> {
    let rest = line.strip_prefix('$')?;
    let (num, val) = rest.split_once('=')?;
    let num: u32 = num.trim().parse().ok()?;
    let val: f64 = val.trim().parse().ok()?;
    Some((num, val))
}

/// Which machine-bed corner the pen parks at before/after a plot (and
/// between color layers, where the pen change happens).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum ParkCorner {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}


/// User-visible job configuration. Persisted as TOML.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobSettings {
    /// Machine bed width, mm. Homed top-left ($H) is (0,0); +X is right.
    pub machine_width_mm: f64,
    /// Machine bed height, mm. +Y is up, so the bed spans Y in
    /// [-height, 0] -- down from home is negative Y.
    pub machine_height_mm: f64,
    /// Safety margin kept from the bed edges for the park position, mm.
    pub safety_margin_mm: f64,
    /// Preferred corner to park at before/after plotting.
    pub park_corner: ParkCorner,
    /// Z height with the pen raised (iDraw: Z0 = raised).
    pub pen_up_z: f64,
    /// Z height with the pen on paper (iDraw: ~Z10 = down).
    pub pen_down_z: f64,
    /// Drawing feed, mm/min.
    pub draw_feed: f64,
    /// Pen-up travel feed when rapids are disabled, mm/min.
    pub travel_feed: f64,
    /// Pen lift/lower feed, mm/min.
    pub z_feed: f64,
    /// Use G0 rapids for travel moves instead of capped G1.
    pub use_rapids: bool,
    /// Curve tolerance: max deviation of segments from the true curve, mm.
    pub flatness_mm: f64,
    /// RDP merge tolerance in machine mm (0 = off). Auto-derived if absent.
    pub simplify_mm: Option<f64>,
}

impl Default for JobSettings {
    fn default() -> Self {
        Self {
            machine_width_mm: 297.0,
            machine_height_mm: 420.0,
            safety_margin_mm: 5.0,
            park_corner: ParkCorner::default(),
            pen_up_z: 0.0,
            pen_down_z: 10.0,
            draw_feed: 10_000.0,
            travel_feed: 8_000.0,
            z_feed: 2_500.0,
            use_rapids: true,
            flatness_mm: 0.05,
            simplify_mm: None,
        }
    }
}

impl JobSettings {
    /// Machine coordinates of the park (start) position: the selected
    /// corner inset by the safety margin. Machine origin (0,0) is the
    /// homed top-left; down from there is negative Y, so e.g. top-left
    /// parks at (margin, -margin) and bottom-right at (W-margin, -(H-margin)).
    pub fn park_position(&self) -> (f64, f64) {
        let m = self.safety_margin_mm;
        let x = match self.park_corner {
            ParkCorner::TopLeft | ParkCorner::BottomLeft => m,
            ParkCorner::TopRight | ParkCorner::BottomRight => self.machine_width_mm - m,
        };
        let y = match self.park_corner {
            ParkCorner::TopLeft | ParkCorner::TopRight => -m,
            ParkCorner::BottomLeft | ParkCorner::BottomRight => -(self.machine_height_mm - m),
        };
        (x, y)
    }

    /// Effective RDP tolerance: default scales with curve quality
    /// (mirrors the Python `min(0.05, flatness / 4)`).
    pub fn effective_simplify_mm(&self) -> f64 {
        self.simplify_mm
            .unwrap_or_else(|| (0.05_f64).min(self.flatness_mm / 4.0))
    }

    pub fn load(path: &std::path::Path) -> anyhow::Result<Self> {
        let text = std::fs::read_to_string(path)?;
        Ok(toml::from_str(&text)?)
    }

    pub fn save(&self, path: &std::path::Path) -> anyhow::Result<()> {
        let text = toml::to_string_pretty(self)?;
        std::fs::write(path, text)?;
        Ok(())
    }

    /// Default per-user settings file: `~/.config/plotte.rs/settings.toml`.
    pub fn default_path() -> Option<std::path::PathBuf> {
        std::env::var_os("HOME").map(|home| {
            std::path::PathBuf::from(home)
                .join(".config")
                .join("plotte.rs")
                .join("settings.toml")
        })
    }

    /// Load settings from [`Self::default_path`]; fall back to
    /// `Self::default()` when the file is missing or cannot be parsed.
    pub fn load_or_default() -> Self {
        Self::default_path()
            .and_then(|p| Self::load(&p).ok())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_grbl_settings() {
        let caps = MachineCaps::from_setting_lines([
            "$11=0.010",
            "$22=1",
            "$110=12000.000",
            "$111=8000.000",
            "$120=300.000",
            "$121=300.000",
            "ok",
        ]);
        assert_eq!(caps.max_feed_x, 12000.0);
        assert_eq!(caps.max_feed_y, 8000.0);
        assert!(caps.homing_enabled);
        assert_eq!(caps.feed_cap(), 8000.0);
    }

    #[test]
    fn simplify_scales_with_flatness() {
        let mut s = JobSettings::default();
        assert_eq!(s.effective_simplify_mm(), 0.0125); // 0.05/4
        s.flatness_mm = 0.5;
        assert_eq!(s.effective_simplify_mm(), 0.05); // capped
    }

    #[test]
    fn park_position_respects_margin_and_corner() {
        // Defaults: 297 x 420 mm bed, 5 mm margin, top-left.
        let s = JobSettings::default();
        assert_eq!(s.park_position(), (5.0, -5.0));
        let s = JobSettings {
            park_corner: ParkCorner::TopRight,
            ..Default::default()
        };
        assert_eq!(s.park_position(), (292.0, -5.0));
        let s = JobSettings {
            park_corner: ParkCorner::BottomLeft,
            ..Default::default()
        };
        assert_eq!(s.park_position(), (5.0, -415.0));
        let s = JobSettings {
            park_corner: ParkCorner::BottomRight,
            ..Default::default()
        };
        assert_eq!(s.park_position(), (292.0, -415.0));
    }

    #[test]
    fn settings_roundtrip_toml() {
        let s = JobSettings::default();
        let text = toml::to_string_pretty(&s).unwrap();
        let back: JobSettings = toml::from_str(&text).unwrap();
        assert_eq!(back.pen_down_z, s.pen_down_z);
        assert_eq!(back.flatness_mm, s.flatness_mm);
    }
}
