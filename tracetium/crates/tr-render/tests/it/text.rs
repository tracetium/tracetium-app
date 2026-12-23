//! Board text placement: unmirrored text runs right of its anchor, mirrored (bottom-side) text runs left of it;
//! rotation by 90° turns the run upwards (screen y decreases).
use egui::{pos2, Color32, FontId};
use tr_render::board::text_mesh;

fn layout() -> (std::sync::Arc<egui::Galley>, [usize; 2]) {
    let ctx = egui::Context::default();
    let mut out = None;
    let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
        let ctx = ui.ctx();
        let g = ctx
            .fonts_mut(|f| f.layout_no_wrap("R12".into(), FontId::monospace(20.0), Color32::WHITE));
        let size = ctx.fonts(|f| f.font_image_size());
        out = Some((g, size));
    });
    full.textures_delta.clear();
    out.unwrap()
}

fn span(m: &egui::epaint::Mesh) -> (f32, f32, f32, f32) {
    let xs = m.vertices.iter().map(|v| v.pos.x);
    let ys = m.vertices.iter().map(|v| v.pos.y);
    (
        xs.clone().fold(f32::MAX, f32::min),
        xs.fold(f32::MIN, f32::max),
        ys.clone().fold(f32::MAX, f32::min),
        ys.fold(f32::MIN, f32::max),
    )
}

#[test]
fn mirrored_text_runs_left_of_the_anchor() {
    let (g, tex) = layout();
    let a = pos2(500.0, 500.0);
    let plain = text_mesh(&g, a, 0.0, false, tex, 1.0);
    let mirr = text_mesh(&g, a, 0.0, true, tex, 1.0);
    assert!(!plain.is_empty() && plain.vertices.len() == mirr.vertices.len());
    let (x0, x1, _, y1) = span(&plain);
    assert!(
        x0 >= a.x - 0.5 && x1 > a.x + 10.0,
        "plain runs right: {x0}..{x1}"
    );
    assert!(
        y1 <= a.y + 0.5,
        "text sits above its anchor (anchor = bottom-left)"
    );
    let (m0, m1, _, _) = span(&mirr);
    assert!(
        m1 <= a.x + 0.5 && m0 < a.x - 10.0,
        "mirrored runs left: {m0}..{m1}"
    );
    assert!(
        ((x1 - a.x) - (a.x - m0)).abs() < 0.01,
        "same extent, mirrored about the anchor"
    );
    // uv normalised into the font atlas
    assert!(plain
        .vertices
        .iter()
        .all(|v| (0.0..=1.0).contains(&v.uv.x) && (0.0..=1.0).contains(&v.uv.y)));
    // 90° CCW (board, Y up) = text runs upwards on screen
    let up = text_mesh(&g, a, 90.0, false, tex, 1.0);
    let (_, _, u0, u1) = span(&up);
    assert!(
        u0 < a.y - 10.0 && u1 <= a.y + 0.5,
        "rotated text runs up: {u0}..{u1}"
    );
}

#[test]
fn scaled_text_mesh_scales_about_the_anchor() {
    let (g, tex) = layout();
    let a = pos2(100.0, 100.0);
    let one = span(&text_mesh(&g, a, 0.0, false, tex, 1.0));
    let two = span(&text_mesh(&g, a, 0.0, false, tex, 2.0));
    assert!(((two.1 - a.x) - 2.0 * (one.1 - a.x)).abs() < 0.01);
    assert!(((a.y - two.2) - 2.0 * (a.y - one.2)).abs() < 0.01);
}
