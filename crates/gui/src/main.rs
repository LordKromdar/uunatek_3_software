//! plotter-gui -- desktop front-end (egui) over the same `grbl`
//! connection actor the CLI uses. The UI holds no serial-port state:
//! it only sends `Command`s and renders `Event`s.

use eframe::egui;
use gui::{app::PlotterApp, theme};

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
