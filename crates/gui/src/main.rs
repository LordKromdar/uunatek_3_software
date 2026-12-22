//! plotter-gui -- desktop front-end (egui) over the same `grbl`
//! connection actor the CLI uses. The UI holds no serial-port state:
//! it only sends `Command`s and renders `Event`s.
//!
//! Module map (issue #7):
//! - `app`    -- application state, machine events, SVG loading
//! - `shell`  -- navigation shell: steps sidebar + step panel + preview
//! - `panels` -- one module per workflow step
//! - `theme`  -- stock dark/light theme following the OS + icon font
//! - `util`   -- small shared helpers (load result, last-dir, hex colors)

mod app;
mod panels;
mod shell;
mod theme;
mod util;

use app::PlotterApp;
use eframe::egui;

fn main() -> eframe::Result<()> {
    env_logger::init();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 820.0])
            .with_title("Plotter -- iDraw / UUNA TEK GRBL plotter"),
        ..Default::default()
    };
    eframe::run_native(
        "plotter-gui",
        options,
        Box::new(|cc| {
            theme::install_theme(&cc.egui_ctx);
            theme::install_icons(&cc.egui_ctx);
            Ok(Box::new(PlotterApp::new()))
        }),
    )
}
