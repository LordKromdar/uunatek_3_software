//! Smoke test: launch the GUI headlessly and verify the shell renders
//! the app name and sidebar step buttons.

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use gui::app::PlotterApp;

#[test]
fn smoke_shell_renders_app_name_and_sidebar() {
    let mut harness = Harness::new_state(
        |ctx, app: &mut PlotterApp| {
            gui::theme::install_theme(ctx);
            gui::theme::install_icons(ctx);
            gui::shell::ui(app, ctx);
        },
        PlotterApp::new(),
    );

    // Run a few frames so the UI is fully laid out.
    harness.run_steps(5);

    // The sidebar header shows the app name.
    assert!(
        harness.query_by_label("plotte.rs").is_some(),
        "app name 'plotte.rs' should be visible"
    );

    // Each sidebar step button should be present (labels include an icon
    // prefix, and the step panel header repeats the title, so use contains).
    for step_title in [
        "Documents",
        "Machine",
        "Pens & layers",
        "Run",
        "Session & log",
    ] {
        assert!(
            harness.query_all_by_label_contains(step_title).count() > 0,
            "sidebar button '{step_title}' should be visible"
        );
    }
}
