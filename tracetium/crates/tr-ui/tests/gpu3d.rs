//! GPU path of the board 3D view (gpu3d.rs) on a headless wgpu device: depth order, sample board coverage, the
//! picture of a two-board assembly (`gpu3d/assembly.rs`), and the corpus frame-time budget (local only,
//! `TR_VIEW3D_BOARD=<PcbDoc>`). Every test is skipped (with a note) when the machine has no wgpu adapter at all, or
//! when `TR_SKIP_GPU_TESTS` is set: the Windows build runs these tests in their own step with a 5 min limit (QUEUE
//! Q-002) and skips them in the main `cargo test --workspace` step, so a hanging GPU driver is reported by its own step
//! instead of blocking the whole test step.
//!
//! The tests run ONE AT A TIME (`serial()`): each one creates and releases its own wgpu device, and on the Windows
//! build machine (Vulkan, integrated GPU) the step hung twice right after all pixel checks had passed, with three
//! tests releasing their devices within the same 70 ms (CI desktop runs 42826755444 and 43312342741). The guard is
//! taken first in every test, so it is released last – after the device of that test is gone.
#[path = "gpu3d/assembly.rs"]
mod assembly;
#[path = "gpu3d/board2d.rs"]
mod board2d;

use tr_model::{Contour, Layer, Side};
use tr_ui::golden3d;
use tr_ui::gpu3d::{read_rgba, Core};
use tr_ui::view3d::{
    build_scene, Camera, Scene3d, Tri, BOARD, BOTTOM_BODY, FLAT, TOP_ART, TOP_BODY,
};

/// One GPU test at a time, device release included (see the file comment). A test that panicked does not block the rest.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

fn device() -> Option<(wgpu_dev::Adapter, wgpu_dev::Device, wgpu_dev::Queue)> {
    if std::env::var_os("TR_SKIP_GPU_TESTS").is_some() {
        eprintln!("TR_SKIP_GPU_TESTS is set – GPU tests run in their own CI step");
        return None;
    }
    // the app's own backend choice (Q-265: Windows DX12 + GL, never Vulkan unless WGPU_BACKEND asks for it)
    let mut desc = wgpu_dev::InstanceDescriptor::new_without_display_handle_from_env();
    desc.backends = tr_ui::gpu3d::backends();
    let inst = wgpu_dev::Instance::new(desc);
    let adapter = pollster::block_on(inst.request_adapter(&Default::default())).ok()?;
    let (d, q) = pollster::block_on(adapter.request_device(&Default::default())).ok()?;
    eprintln!("adapter: {:?}", adapter.get_info());
    Some((adapter, d, q))
}

use egui_wgpu::wgpu as wgpu_dev;

const BG: egui::Color32 = egui::Color32::from_rgb(10, 20, 30);

fn quad(z: f32, color: [f32; 3], group: u8) -> [Tri; 2] {
    let p = |x: f32, y: f32| [x, y, z];
    [
        Tri {
            p: [p(0.0, 0.0), p(10.0, 0.0), p(10.0, 10.0)],
            color,
            group,
            n: FLAT,
        },
        Tri {
            p: [p(0.0, 0.0), p(10.0, 10.0), p(0.0, 10.0)],
            color,
            group,
            n: FLAT,
        },
    ]
}

fn pixel(img: &[u8], w: u32, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * w + x) * 4) as usize;
    [img[i], img[i + 1], img[i + 2]]
}

#[test]
fn depth_buffer_shows_the_nearer_surface_from_either_side() {
    let _serial = serial();
    let Some((adapter, dev, q)) = device() else {
        eprintln!("no wgpu adapter – skipped");
        return;
    };
    // red at z = 1 listed FIRST, blue at z = 0 after it: without a depth buffer blue would cover red from above
    let mut s = Scene3d::default();
    s.tris.extend(quad(1.0, [1.0, 0.0, 0.0], TOP_ART));
    s.tris.extend(quad(0.0, [0.0, 0.0, 1.0], TOP_ART));
    s.min = [0.0, 0.0, 0.0];
    s.max = [10.0, 10.0, 1.0];
    let core = Core::new(&dev, Core::samples_for(&adapter));
    let mesh = core.upload(&dev, &q, &s);
    assert_eq!(mesh.vertices, 12);
    let (w, h) = (64u32, 48u32);
    let t = core.target(&dev, [w, h]);
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(w as f32, h as f32));
    let top = Camera::fit(&s, rect);
    core.render(&dev, &q, &t, &mesh, &s, &top, [w as f32, h as f32], BG);
    let img = read_rgba(&dev, &q, &t);
    let c = pixel(&img, w, w / 2, h / 2);
    assert!(c[0] > 100 && c[2] < 30, "top view centre {c:?}");
    // corner outside the quads = background
    assert_eq!(pixel(&img, w, 0, 0), [10, 20, 30]);
    let below = Camera {
        pitch: std::f32::consts::PI,
        ..top
    };
    core.render(&dev, &q, &t, &mesh, &s, &below, [w as f32, h as f32], BG);
    let img = read_rgba(&dev, &q, &t);
    let c = pixel(&img, w, w / 2, h / 2);
    assert!(c[2] > 100 && c[0] < 30, "bottom view centre {c:?}");
}

#[test]
fn a_scene_larger_than_one_vertex_buffer_draws_only_its_triangles() {
    // QUEUE Q-226 (owner report 18c / 18d: grey wedges and lines across the board): the vertices go to the GPU in
    // buffers of CHUNK_VERTICES, each drawn as its own triangle list. Filler triangles (green, in the corner box
    // 0..10) fill the first buffer and spill one triangle over its end, then a red quad (box 45..55) follows. A buffer
    // that does not end on a triangle boundary joins corner and centre vertices into wedges outside both boxes.
    let _serial = serial();
    let Some((adapter, dev, q)) = device() else {
        eprintln!("no wgpu adapter – skipped");
        return;
    };
    let mut s = Scene3d::default();
    let filler = tr_ui::gpu3d::CHUNK_VERTICES / 3 + 1;
    let green = [0.0, 1.0, 0.0];
    s.tris.reserve(filler + 2);
    for i in 0..filler {
        // distinct, non-degenerate triangles inside the corner box
        let d = (i % 7) as f32;
        s.tris.push(Tri {
            p: [[d, 0.0, 0.0], [10.0, d, 0.0], [0.0, 10.0 - d, 0.0]],
            color: green,
            group: TOP_ART,
            n: FLAT,
        });
    }
    let red = [1.0, 0.0, 0.0];
    for mut t in quad(0.0, red, TOP_ART) {
        for p in t.p.iter_mut() {
            p[0] += 45.0;
            p[1] += 45.0;
        }
        s.tris.push(t);
    }
    s.min = [0.0, 0.0, 0.0];
    s.max = [100.0, 100.0, 0.0];
    let core = Core::new(&dev, Core::samples_for(&adapter));
    let mesh = core.upload(&dev, &q, &s);
    assert!(
        mesh.vertices as usize > tr_ui::gpu3d::CHUNK_VERTICES,
        "{} vertices",
        mesh.vertices
    );
    let (w, h) = (200u32, 200u32);
    let t = core.target(&dev, [w, h]);
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(w as f32, h as f32));
    let top = Camera::fit(&s, rect);
    core.render(&dev, &q, &t, &mesh, &s, &top, [w as f32, h as f32], BG);
    let img = read_rgba(&dev, &q, &t);
    // world (x, y) of a pixel centre: the view fits 0..100 into the target, y up
    let world = |px: u32, py: u32| {
        let c = egui::pos2(w as f32 / 2.0, h as f32 / 2.0);
        (
            top.target[0] + (px as f32 + 0.5 - c.x) / top.scale,
            top.target[1] - (py as f32 + 0.5 - c.y) / top.scale,
        )
    };
    let inside = |x: f32, y: f32, lo: f32, hi: f32| {
        x > lo - 1.0 && x < hi + 1.0 && y > lo - 1.0 && y < hi + 1.0
    };
    let mut stray = 0;
    for py in 0..h {
        for px in 0..w {
            let (x, y) = world(px, py);
            if !inside(x, y, 0.0, 10.0)
                && !inside(x, y, 45.0, 55.0)
                && pixel(&img, w, px, py) != [10, 20, 30]
            {
                stray += 1;
            }
        }
    }
    assert_eq!(stray, 0, "pixels drawn outside the filler and quad boxes");
    let (cx, cy) = (
        ((50.0 - top.target[0]) * top.scale + w as f32 / 2.0) as u32,
        (h as f32 / 2.0 - (50.0 - top.target[1]) * top.scale) as u32,
    );
    let c = pixel(&img, w, cx, cy);
    assert!(c[0] > 100 && c[1] < 30, "the red quad at the centre: {c:?}");
}

/// The bytes of the view are sRGB-encoded, as egui shows them: a mid grey in linear light is 188 of 255, not 128.
#[test]
fn a_colour_comes_out_encoded_for_the_screen() {
    let _serial = serial();
    let Some((adapter, dev, q)) = device() else {
        eprintln!("no wgpu adapter – skipped");
        return;
    };
    let mut s = Scene3d::default();
    // seen from above the light falls on it with k = 0.35 + 0.65 / |(-0.35, 0.45, 1)|
    let k = 0.35 + 0.65 / (0.35f32 * 0.35 + 0.45 * 0.45 + 1.0).sqrt();
    s.tris.extend(quad(0.0, [0.5 / k, 0.0, 0.0], TOP_ART));
    s.min = [0.0; 3];
    s.max = [10.0, 10.0, 0.0];
    let core = Core::new(&dev, Core::samples_for(&adapter));
    let mesh = core.upload(&dev, &q, &s);
    let t = core.target(&dev, [32, 32]);
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(32.0, 32.0));
    let top = Camera::fit(&s, rect);
    core.render(&dev, &q, &t, &mesh, &s, &top, [32.0, 32.0], BG);
    let c = pixel(&read_rgba(&dev, &q, &t), 32, 16, 16);
    assert!((186..=190).contains(&c[0]) && c[1] == 0, "{c:?}");
}

#[test]
fn board_solid_back_faces_are_culled() {
    let _serial = serial();
    let Some((adapter, dev, q)) = device() else {
        eprintln!("no wgpu adapter – skipped");
        return;
    };
    // a BOARD quad wound clockwise seen from above (normal −z) is a back face from the top: not drawn
    let mut s = Scene3d::default();
    for mut t in quad(0.0, [0.0, 1.0, 0.0], BOARD) {
        t.p.swap(1, 2);
        s.tris.push(t);
    }
    s.min = [0.0; 3];
    s.max = [10.0, 10.0, 0.0];
    let core = Core::new(&dev, Core::samples_for(&adapter));
    let mesh = core.upload(&dev, &q, &s);
    let t = core.target(&dev, [32, 32]);
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(32.0, 32.0));
    let top = Camera::fit(&s, rect);
    core.render(&dev, &q, &t, &mesh, &s, &top, [32.0, 32.0], BG);
    assert_eq!(pixel(&read_rgba(&dev, &q, &t), 32, 16, 16), [10, 20, 30]);
    let below = Camera {
        pitch: std::f32::consts::PI,
        ..top
    };
    core.render(&dev, &q, &t, &mesh, &s, &below, [32.0, 32.0], BG);
    let c = pixel(&read_rgba(&dev, &q, &t), 32, 16, 16);
    assert!(c[1] > 100, "seen from below the face is drawn: {c:?}");
}

#[test]
fn vertex_normals_shade_a_facet_smoothly_across_its_width() {
    let _serial = serial();
    let Some((adapter, dev, q)) = device() else {
        eprintln!("no wgpu adapter – skipped");
        return;
    };
    // one facet of a coarse cylinder seen from above: the vertex normals at x = 0 lean 30° to −X, at x = 10 30° to
    // +X (QUEUE Q-226, striped cylinders). Flat shading would paint the facet in one colour; per-vertex shading
    // brightens it towards the light (upper left) and darkens it towards the right.
    let (l, r) = ([-64i8, 0, 110], [64i8, 0, 110]);
    let mut s = Scene3d::default();
    let [mut a, mut b] = quad(0.0, [0.8, 0.8, 0.8], TOP_ART);
    a.n = [l, r, r];
    b.n = [l, r, l];
    s.tris.extend([a, b]);
    s.min = [0.0; 3];
    s.max = [10.0, 10.0, 0.0];
    let core = Core::new(&dev, Core::samples_for(&adapter));
    let mesh = core.upload(&dev, &q, &s);
    let (w, h) = (64u32, 64u32);
    let t = core.target(&dev, [w, h]);
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(w as f32, h as f32));
    let top = Camera::fit(&s, rect);
    core.render(&dev, &q, &t, &mesh, &s, &top, [w as f32, h as f32], BG);
    let img = read_rgba(&dev, &q, &t);
    // sample along the middle row inside the facet
    let (x0, x1) = (
        top.project([1.0, 5.0, 0.0], rect).0.x,
        top.project([9.0, 5.0, 0.0], rect).0.x,
    );
    let at = |x: f32| pixel(&img, w, x.round() as u32, h / 2)[0] as i32;
    let (left, mid, right) = (at(x0), at((x0 + x1) / 2.0), at(x1));
    assert!(
        left > mid + 5 && mid > right + 5,
        "left {left} mid {mid} right {right}"
    );
}

#[test]
fn sample_board_covers_its_outline_in_the_top_view() {
    let _serial = serial();
    let Some((adapter, dev, q)) = device() else {
        eprintln!("no wgpu adapter – skipped");
        return;
    };
    let dir = std::env::temp_dir().join(format!("tr-ui-gpu3d-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let pcb = dir.join("Demo.PcbDoc");
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&pcb).unwrap();
    let s = build_scene(&b, Some(&pcb));
    let core = Core::new(&dev, Core::samples_for(&adapter));
    let mesh = core.upload(&dev, &q, &s);
    let (w, h) = (400u32, 300u32);
    let t = core.target(&dev, [w, h]);
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(w as f32, h as f32));
    let cam = Camera::fit(&s, rect);
    core.render(&dev, &q, &t, &mesh, &s, &cam, [w as f32, h as f32], BG);
    let img = read_rgba(&dev, &q, &t);
    let covered = img
        .chunks_exact(4)
        .filter(|p| [p[0], p[1], p[2]] != [10, 20, 30])
        .count() as f32;
    // the top view of the board = its bounding rectangle (sample outline is a rectangle) × scale²
    let want = (s.max[0] - s.min[0]) * (s.max[1] - s.min[1]) * cam.scale * cam.scale;
    let ratio = covered / want;
    eprintln!("covered {covered} px, outline {want} px, ratio {ratio:.3}");
    assert!((0.95..1.05).contains(&ratio), "ratio {ratio}");
    let _ = std::fs::remove_dir_all(&dir);
    // a hang after this line is in the release of the GPU objects, not in the test itself
    eprintln!("sample board checked, temp folder removed – releasing the device");
}

/// Frame-time budget on the largest corpus board (local only): build, upload, then 40 frames of an orbiting camera
/// at 1600 × 1000, each waited for on the GPU. Prints the numbers; asserts nothing about the time (the cloud has a
/// software adapter only – the budget is judged on real hardware).
#[test]
fn corpus_board_gpu_frame_time() {
    let Some(path) = std::env::var_os("TR_VIEW3D_BOARD").map(std::path::PathBuf::from) else {
        eprintln!("TR_VIEW3D_BOARD not set – skipped");
        return;
    };
    let _serial = serial();
    let Some((adapter, dev, q)) = device() else {
        eprintln!("no wgpu adapter – skipped");
        return;
    };
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let t0 = std::time::Instant::now();
    let s = build_scene(&b, Some(&path));
    let build = t0.elapsed().as_secs_f64();
    let core = Core::new(&dev, Core::samples_for(&adapter));
    let t1 = std::time::Instant::now();
    let mesh = core.upload(&dev, &q, &s);
    let _ = dev.poll(wgpu_dev::PollType::wait_indefinitely());
    let upload = t1.elapsed().as_secs_f64() * 1000.0;
    let (w, h) = (1600u32, 1000u32);
    let t = core.target(&dev, [w, h]);
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(w as f32, h as f32));
    let mut cam = Camera::fit(&s, rect);
    let mut cpu = vec![];
    let mut gpu = vec![];
    for i in 0..40 {
        cam.orbit(egui::vec2(9.0, if i < 20 { 4.0 } else { -4.0 }));
        let a = std::time::Instant::now();
        core.render(&dev, &q, &t, &mesh, &s, &cam, [w as f32, h as f32], BG);
        cpu.push(a.elapsed().as_secs_f64() * 1000.0);
        let _ = dev.poll(wgpu_dev::PollType::wait_indefinitely());
        gpu.push(a.elapsed().as_secs_f64() * 1000.0);
    }
    let p95 = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[(v.len() * 95 / 100).min(v.len() - 1)]
    };
    eprintln!(
        "GPU3D adapter={:?} samples={} tris={} vertices={} build_s={:.2} upload_ms={:.1} cpu_submit_p95_ms={:.3} frame_done_p95_ms={:.1} frame_done_median_ms={:.1}",
        adapter.get_info().name,
        Core::samples_for(&adapter),
        s.tris.len(),
        mesh.vertices,
        build,
        upload,
        p95(&mut cpu),
        p95(&mut gpu.clone()),
        {
            let mut g = gpu.clone();
            g.sort_by(f64::total_cmp);
            g[g.len() / 2]
        }
    );
    assert!(mesh.vertices > 0);
}

/// Renders `s` from every golden camera (QUEUE Q-227 phase 5d) and returns the golden form + the pictures.
fn golden_views(
    core: &Core,
    dev: &wgpu_dev::Device,
    q: &wgpu_dev::Queue,
    s: &Scene3d,
) -> (golden3d::Golden, Vec<(String, Vec<u8>)>) {
    let mesh = core.upload(dev, q, s);
    let t = core.target(dev, [golden3d::WIDTH, golden3d::HEIGHT]);
    let size = [golden3d::WIDTH as f32, golden3d::HEIGHT as f32];
    let mut views = vec![];
    let mut pics = vec![];
    for v in golden3d::VIEWS {
        let cam = golden3d::camera(s, &v);
        core.render(dev, q, &t, &mesh, s, &cam, size, golden3d::BG);
        let img = read_rgba(dev, q, &t);
        views.push((
            v.name.to_string(),
            golden3d::signature(&img, golden3d::WIDTH, golden3d::HEIGHT),
        ));
        pics.push((v.name.to_string(), img));
    }
    let g = golden3d::Golden {
        groups: golden3d::group_stats(s),
        views,
    };
    (g, pics)
}

fn save_pictures(dir: &std::path::Path, pics: &[(String, Vec<u8>)]) {
    let _ = std::fs::create_dir_all(dir);
    for (name, img) in pics {
        let _ = image::save_buffer(
            dir.join(format!("{name}.png")),
            img,
            golden3d::WIDTH,
            golden3d::HEIGHT,
            image::ExtendedColorType::Rgba8,
        );
    }
}

/// The sample board with 3D bodies (the sample itself has none): from the synthetic library `SampleBody.PcbLib`
/// R0603B (extruded box + cylinder) and C0603M (embedded STEP box) twice each, one of each flipped to the bottom,
/// plus two larger extruded bodies made here (an 8 × 3 × 4 mm block on top, an L-shaped 2 mm body below) so that a
/// lost body shows in more than one block of every view.
fn sample_board_with_bodies() -> Scene3d {
    use tr_model::units::{mm, Point};
    let dir = std::env::temp_dir().join(format!("tr-ui-golden3d-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let lib = dir.join("SampleBody.PcbLib");
    tr_io_refeda::sample::write_sample_body_pcblib(&lib).unwrap();
    let fps = tr_io_refeda::pcblib::read_pcblib(&lib).unwrap();
    let pcb = dir.join("Demo.PcbDoc");
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&pcb).unwrap();
    let mut b = tr_model::BoardBuilder::from_board(board);
    let mut place = |name: &str, des: &str, at: Point, bottom: bool| {
        let fp = fps
            .iter()
            .find(|f| f.name == name)
            .unwrap()
            .placed("SampleBody.PcbLib");
        let mut comp = fp.component.clone();
        comp.designator = des.into();
        let id = b.add_component_copy(&comp, &fp.parts);
        b.set_footprint_records(id, fp.records.clone());
        assert!(b.translate(id, at));
        if bottom {
            assert!(b.flip_component(id, at.x));
        }
    };
    place("R0603B", "R91", Point::mm(9.0, 20.0), false);
    place("C0603M", "C91", Point::mm(14.0, 20.0), false);
    place("R0603B", "R92", Point::mm(30.0, 8.0), true);
    place("C0603M", "C92", Point::mm(34.0, 8.0), true);
    let block = Contour::from_points([
        Point::mm(22.0, 24.0),
        Point::mm(30.0, 24.0),
        Point::mm(30.0, 27.0),
        Point::mm(22.0, 27.0),
    ]);
    let ell = Contour::from_points([
        Point::mm(6.0, 4.0),
        Point::mm(14.0, 4.0),
        Point::mm(14.0, 7.0),
        Point::mm(9.0, 7.0),
        Point::mm(9.0, 11.0),
        Point::mm(6.0, 11.0),
    ]);
    for (outline, side, layer, h) in [
        (block, Side::Top, Layer::Mechanical(13), 4.0),
        (ell, Side::Bottom, Layer::Mechanical(14), 2.0),
    ] {
        let id = b.add_body(
            None,
            layer,
            side,
            tr_model::BodyModel::Extruded,
            outline.vertices[0].p,
            [0.0; 3],
            0,
        );
        let x = b.body_mut(id).unwrap();
        x.outline = outline;
        x.standoff = 0;
        x.overall = mm(h);
    }
    let board = b.build();
    let s = build_scene(&board, Some(&pcb));
    let _ = std::fs::remove_dir_all(&dir);
    s
}

/// 3D golden views of the sample board (QUEUE Q-227 phase 5d): six fixed cameras, block signatures compared with
/// OUR OWN stored golden `tests/golden3d/sample_board.txt` (regression, not parity), plus the scene's mesh numbers
/// per draw group. On a difference the pictures + the actual golden text are written to a temp folder (path in the
/// message). A deliberate change of the 3D look: `TR_UPDATE_GOLDEN3D=1 cargo test -p tr-ui --test gpu3d sample_board`
/// rewrites the golden (pictures go to `target/golden3d/` for a look) and the commit says why.
/// The gate must not be blind: the same scene without the component bodies of one side fails it.
#[test]
fn sample_board_matches_its_golden_3d_views() {
    let _serial = serial();
    let Some((adapter, dev, q)) = device() else {
        eprintln!("no wgpu adapter – skipped");
        return;
    };
    let s = sample_board_with_bodies();
    eprintln!(
        "fixture bodies {} models ok {} failed {}",
        s.bodies, s.models_ok, s.models_failed
    );
    let core = Core::new(&dev, Core::samples_for(&adapter));
    let (actual, pics) = golden_views(&core, &dev, &q, &s);
    let file =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden3d/sample_board.txt");
    if std::env::var_os("TR_UPDATE_GOLDEN3D").is_some() {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, actual.to_text()).unwrap();
        let shots = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/golden3d");
        save_pictures(&shots, &pics);
        eprintln!(
            "golden rewritten: {} (pictures in {})",
            file.display(),
            shots.display()
        );
        return;
    }
    let golden = golden3d::Golden::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
    // every body is in the group of its own side (Q-249)
    for g in [TOP_BODY, BOTTOM_BODY] {
        assert!(
            golden.groups.iter().any(|x| x.group == g),
            "the golden has bodies of group {g}"
        );
    }
    for (name, sig) in &golden.views {
        assert!(
            sig.blocks.iter().any(|b| b[3] > 0),
            "golden view {name} shows something"
        );
    }
    let diffs = golden3d::compare(&golden, &actual, 8);
    if !diffs.is_empty() {
        let out =
            std::env::temp_dir().join(format!("tr-ui-golden3d-actual-{}", std::process::id()));
        save_pictures(&out, &pics);
        let _ = std::fs::write(out.join("sample_board.txt"), actual.to_text());
        panic!(
            "3D golden views differ (adapter {:?}); actual pictures + golden text in {}:\n{}",
            adapter.get_info().name,
            out.display(),
            diffs.join("\n")
        );
    }
    // the other sample count of this adapter (4 × MSAA where it is supported) passes the same golden: the golden
    // is made without MSAA (software adapter) and checked with it (the Windows build machine)
    let other = if Core::samples_for(&adapter) == 1 {
        4
    } else {
        1
    };
    let fmt_ok = |f: wgpu_dev::TextureFormat| {
        adapter
            .get_texture_format_features(f)
            .flags
            .sample_count_supported(other)
    };
    if fmt_ok(tr_ui::gpu3d::COLOR_FORMAT) && fmt_ok(wgpu_dev::TextureFormat::Depth32Float) {
        let (msaa, _) = golden_views(&Core::new(&dev, other), &dev, &q, &s);
        let d = golden3d::compare(&golden, &msaa, 8);
        assert!(d.is_empty(), "with {other} samples:\n{}", d.join("\n"));
        let (dc, dv) = golden3d::worst(&golden, &msaa);
        eprintln!("golden views equal with {other} samples too (largest block difference: colour {dc}, cover {dv} %)");
    } else {
        eprintln!("{other} samples not supported by this adapter – cross-check skipped");
    }
    eprintln!(
        "golden views equal: {} views, {} groups, {} triangles",
        actual.views.len(),
        actual.groups.len(),
        s.tris.len()
    );
    // not blind: without the component bodies of one side the board fails the gate in the pictures that see that side,
    // not only in the numbers
    let sides: [(u8, &str, &[&str]); 2] = [
        (
            TOP_BODY,
            "top-body",
            &["top", "front", "iso-front-left", "iso-back-right"],
        ),
        (
            BOTTOM_BODY,
            "bottom-body",
            &["bottom", "front", "iso-under"],
        ),
    ];
    for (group, name, seen_in) in sides {
        let mut bare = s.clone();
        bare.tris.retain(|t| t.group != group);
        let (without, _) = golden_views(&core, &dev, &q, &bare);
        let d = golden3d::compare(&golden, &without, 0);
        assert!(
            d.iter()
                .any(|l| l.starts_with(&format!("group {name}: missing"))),
            "{d:?}"
        );
        for v in seen_in {
            assert!(
                d.iter().any(|l| l.starts_with(&format!("view {v}: "))),
                "view {v} sees the missing {name}: {d:?}"
            );
        }
        eprintln!("golden gate sees missing {name}: {}", d.join(" | "));
    }
}

/// Mechanical parts of an assembly with less than full opacity: what lies behind one shows through, also another one
/// of them, whatever their order in the scene.
#[test]
fn parts_with_less_than_full_opacity_let_the_ones_behind_them_through() {
    let _serial = serial();
    let Some((adapter, dev, q)) = device() else {
        eprintln!("no wgpu adapter – skipped");
        return;
    };
    let core = Core::new(&dev, Core::samples_for(&adapter));
    let t = core.target(&dev, [32, 32]);
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(32.0, 32.0));
    // what the middle of the view shows of parts listed in this order, from above and from below
    let shots = |parts: &[(Vec<Tri>, f32)]| {
        let mut s = Scene3d::default();
        for (tris, alpha) in parts {
            let start = s.tris.len();
            s.tris.extend(tris);
            s.parts.push(tr_ui::view3d::Part {
                start,
                end: s.tris.len(),
                normal: [0.0, 0.0, 1.0],
                center: [5.0, 5.0, tris[0].p[0][2]],
                alpha: *alpha,
            });
        }
        s.max = [10.0, 10.0, 3.0];
        let mesh = core.upload(&dev, &q, &s);
        let top = Camera::fit(&s, rect);
        let below = Camera {
            pitch: std::f32::consts::PI,
            ..top
        };
        [top, below].map(|cam| {
            core.render(&dev, &q, &t, &mesh, &s, &cam, [32.0, 32.0], BG);
            pixel(&read_rgba(&dev, &q, &t), 32, 16, 16)
        })
    };
    let plate = |z: f32, color: [f32; 3]| quad(z, color, TOP_ART).to_vec();
    let (red, green, blue) = ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);

    // red 50 % over green 90 % over blue; from below only blue
    let mut parts = [
        (plate(2.0, red), 0.5),
        (plate(1.0, green), 0.9),
        (plate(0.0, blue), 1.0),
    ];
    for _ in 0..2 {
        let [c, under] = shots(&parts);
        assert!(c[0] > 60 && c[1] > 60 && c[2] < c[1], "from above: {c:?}");
        assert!(under[2] > 100 && under[0] + under[1] < 30, "{under:?}");
        parts.reverse();
    }

    // a box around a plate that lies nearer to the viewer than the middle of the box
    let mut case = plate(3.0, red);
    case.extend(plate(0.0, red));
    let mut parts = [(case, 0.5), (plate(2.5, green), 0.5)];
    for _ in 0..2 {
        let [above, below] = shots(&parts);
        assert!(above[1] > 40 && above[0] > above[1], "{above:?}");
        assert!(below[1] > 40 && below[0] > below[1], "{below:?}");
        parts.reverse();
    }
}
