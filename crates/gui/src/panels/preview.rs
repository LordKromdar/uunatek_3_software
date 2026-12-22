//! Live preview: the always-visible central panel showing the machine
//! bed, safety margin, page, artwork, park position and dimensions.
//! It reads settings + artwork directly every frame, so it updates live
//! on any settings change. (Simulation, zoom/pan and view toggles are
//! issue #5 and will extend this panel.)

use eframe::egui;

use crate::app::PlotterApp;
use crate::util::hex_rgb;

pub(crate) fn ui(app: &mut PlotterApp, ui: &mut egui::Ui) {
    let Some(doc) = app.active_document() else {
        ui.centered_and_justified(|ui| ui.label("Open an SVG to see the preview."));
        return;
    };
    let Some(art) = &doc.artwork else {
        ui.centered_and_justified(|ui| ui.label("Loading..."));
        return;
    };
    let s = &app.settings;
    // Artwork space: SVG user units are mm, drawn as-is (Y-down).
    // The bed spans (0,0)..(W,H) here (machine Y is negated). Like the
    // G-code mapping, the artwork is inset by the safety margin, so
    // the page's top-left (the svg's 0,0) sits at (margin, margin).
    let m = s.safety_margin_mm;
    let page_x0 = m;
    let page_y0 = m;
    let page_w = art.page_w;
    let page_h = art.page_h;
    // Park position: machine coords -> artwork space (machine Y = -svg Y).
    let (park_mx, park_my) = s.park_position();
    let park = (park_mx, -park_my);

    // Span covers the bed, the (inset) page and artwork, the park marker.
    let x0 = (art.min_x + m).min(0.0).min(park.0);
    let y0 = (art.min_y + m).min(0.0).min(park.1);
    let x1 = (art.max_x + m)
        .max(page_x0 + page_w)
        .max(s.machine_width_mm)
        .max(park.0);
    let y1 = (art.max_y + m)
        .max(page_y0 + page_h)
        .max(s.machine_height_mm)
        .max(park.1);

    let size = ui.available_size();
    let panel_origin = ui.cursor().left_top();
    let painter = ui.painter_at(egui::Rect::from_min_size(panel_origin, size));
    let pad = 24.0_f64;
    let margin = 30.0_f64;
    let span_x = (x1 - x0) + 2.0 * margin;
    let span_y = (y1 - y0) + 2.0 * margin;
    let scale = ((size.x as f64 - 2.0 * pad) / span_x)
        .min((size.y as f64 - 2.0 * pad) / span_y)
        .max(1e-6);
    let to_screen = |mx: f64, my: f64| -> egui::Pos2 {
        let x = panel_origin.x as f64 + (mx - (x0 - margin)) * scale + pad;
        let y = panel_origin.y as f64 + (my - (y0 - margin)) * scale + pad;
        egui::pos2(x as f32, y as f32)
    };

    // Machine bed (light grey).
    let bed_a = to_screen(0.0, 0.0);
    let bed_b = to_screen(s.machine_width_mm, s.machine_height_mm);
    painter.rect_filled(
        egui::Rect::from_two_pos(bed_a, bed_b),
        1.0,
        egui::Color32::from_gray(245),
    );
    painter.rect_stroke(
        egui::Rect::from_two_pos(bed_a, bed_b),
        1.0,
        egui::Stroke::new(1.0_f32, egui::Color32::LIGHT_GRAY),
        egui::StrokeKind::Middle,
    );
    // Safety margin: light red rectangle inset by the margin from the
    // bed edges, plus two lines from the bed's left/top edges to the
    // image's top-left corner.
    let margin_color = egui::Color32::from_rgb(255, 170, 170);
    let margin_stroke = egui::Stroke::new(1.5_f32, margin_color);
    let mc_a = to_screen(m, m);
    let mc_b = to_screen(s.machine_width_mm - m, s.machine_height_mm - m);
    painter.rect_stroke(
        egui::Rect::from_two_pos(mc_a, mc_b),
        0.0,
        margin_stroke,
        egui::StrokeKind::Middle,
    );
    let img_corner = to_screen(m, m);
    painter.line_segment([to_screen(0.0, m), img_corner], margin_stroke);
    painter.line_segment([to_screen(m, 0.0), img_corner], margin_stroke);

    // Paper page, inset by the margin (white), on top.
    let a = to_screen(page_x0, page_y0);
    let b = to_screen(page_x0 + page_w, page_y0 + page_h);
    painter.rect_filled(egui::Rect::from_two_pos(a, b), 1.0, egui::Color32::WHITE);
    painter.rect_stroke(
        egui::Rect::from_two_pos(a, b),
        1.0,
        egui::Stroke::new(1.0_f32, egui::Color32::GRAY),
        egui::StrokeKind::Middle,
    );

    // Artwork polylines.
    let selected: Vec<usize> = app.selected_layers();
    for idx in selected {
        let layer = &art.layers[idx];
        let (r, g, b) = hex_rgb(&layer.color);
        let color = egui::Color32::from_rgb(r, g, b);
        let stroke = egui::Stroke::new(1.0_f32, color);
        for pl in &layer.polylines {
            let mut prev: Option<egui::Pos2> = None;
            for p in pl {
                let sp = to_screen(p.x + m, p.y + m);
                if let Some(pp) = prev {
                    painter.line_segment([pp, sp], stroke);
                }
                prev = Some(sp);
            }
        }
    }

    // Dimension arrows (grey): page width above the image, height left.
    let dim_stroke = egui::Stroke::new(1.0_f32, egui::Color32::DARK_GRAY);
    let arrow = |p1: egui::Pos2, p2: egui::Pos2| {
        painter.line_segment([p1, p2], dim_stroke);
        let d = (p2 - p1).normalized();
        let perp = egui::vec2(-d.y, d.x);
        let h = 7.0_f32;
        painter.line_segment([p2, p2 - d * h + perp * (h * 0.5)], dim_stroke);
        painter.line_segment([p2, p2 - d * h - perp * (h * 0.5)], dim_stroke);
        painter.line_segment([p1, p1 + d * h + perp * (h * 0.5)], dim_stroke);
        painter.line_segment([p1, p1 + d * h - perp * (h * 0.5)], dim_stroke);
    };
    let dim_font = egui::FontId::proportional(12.0);
    let dim_color = egui::Color32::DARK_GRAY;
    let dim_off = 14.0_f32;

    // Width, above the image.
    let wy = a.y - dim_off;
    arrow(egui::pos2(a.x, wy), egui::pos2(b.x, wy));
    painter.text(
        egui::pos2((a.x + b.x) / 2.0, wy - 3.0),
        egui::Align2::CENTER_BOTTOM,
        format!("{} mm", svg2gcode::fmt_num(page_w)),
        dim_font.clone(),
        dim_color,
    );

    // Height, left of the image.
    let hx = a.x - dim_off;
    arrow(egui::pos2(hx, a.y), egui::pos2(hx, b.y));
    painter.text(
        egui::pos2(hx - 4.0, (a.y + b.y) / 2.0),
        egui::Align2::RIGHT_CENTER,
        format!("{} mm", svg2gcode::fmt_num(page_h)),
        dim_font.clone(),
        dim_color,
    );

    // Origin (0,0): grey L aside the image's top-left corner -- one
    // line up from the left edge, one left from the top edge -- with
    // the "0,0" label in the pit. Same style as the dimension arrows.
    let o = to_screen(0.0, 0.0);
    let leg = 14.0_f32;
    painter.line_segment([o, egui::pos2(o.x, o.y - leg)], dim_stroke);
    painter.line_segment([o, egui::pos2(o.x - leg, o.y)], dim_stroke);
    painter.text(
        egui::pos2(o.x - leg, o.y - leg),
        egui::Align2::RIGHT_BOTTOM,
        "0,0",
        dim_font.clone(),
        dim_color,
    );

    // Park position: red bullseye where the pen will wait.
    let p = to_screen(park.0, park.1);
    let marker = egui::Color32::from_rgb(204, 68, 68);
    let marker_stroke = egui::Stroke::new(1.5_f32, marker);
    painter.circle_filled(p, 3.0, marker);
    painter.circle_stroke(p, 7.0, marker_stroke);
    let tick = 11.0_f32;
    painter.line_segment(
        [egui::pos2(p.x - tick, p.y), egui::pos2(p.x + tick, p.y)],
        marker_stroke,
    );
    painter.line_segment(
        [egui::pos2(p.x, p.y - tick), egui::pos2(p.x, p.y + tick)],
        marker_stroke,
    );
}
