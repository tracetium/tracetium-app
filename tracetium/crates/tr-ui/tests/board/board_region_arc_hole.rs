//! Q-520: an arc edge on a free region that has a hole. The board file stores such a region without arcs, so the
//! edit gives straight segments within 1 µm of the arc and says so; before this the arc was shown and File › Save
//! refused the file ("a region with arc edges and holes cannot be saved").
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mm, to_mm, Point};
use tr_model::{Board, Contour, Layer, ObjectId, Region, RegionId, RegionKind, Shape, Side};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";
type App = Harness<'static, TracetiumApp>;

fn harness(tag: &str) -> (App, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-archole-{tag}-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn lb(h: &mut App) -> &mut tr_ui::project::LoadedBoard {
    let p = h.state_mut().project.as_mut().unwrap();
    p.boards.get_mut(DOC).unwrap().as_mut().unwrap()
}

fn board(h: &mut App) -> Board {
    lb(h).board().clone()
}

/// A point on the file's 1e-4 mil grid nearest to (x, y) mm.
fn p(x: f64, y: f64) -> Point {
    let g = |v: f64| tr_model::units::from_refeda(tr_model::units::to_refeda(mm(v)));
    Point::new(g(x), g(y))
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    Contour::from_points([p(x0, y0), p(x0, y1), p(x1, y1), p(x1, y0)])
}

/// A 12 × 10 mm region with a 4 × 4 mm hole, selected.
fn holed_region(h: &mut App, layer: Layer, kind: RegionKind) -> RegionId {
    let shape = Shape {
        outer: rect(8.0, 10.0, 20.0, 20.0).cw(),
        holes: vec![rect(11.0, 13.0, 15.0, 17.0).ccw()],
    };
    let id = lb(h).ed.edit_with("Test Region", move |b| {
        b.add_region(layer, shape, kind, None)
    });
    select(h, id.into());
    id
}

fn select(h: &mut App, id: ObjectId) {
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_selection.insert(DOC.to_string(), vec![id]);
    h.run();
    h.run();
}

fn button(h: &mut App, pos: egui::Pos2, pressed: bool) {
    h.event(egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    });
    let _ = h.try_run();
}

/// Drag the handle at `a` to `b` with Shift+Space pressed `modes` times on the way.
fn drag(h: &mut App, a: Point, b: Point, modes: usize) {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let (a, b) = (view.to_screen(a), view.to_screen(b));
    h.hover_at(a);
    let _ = h.try_run();
    button(h, a, true);
    h.hover_at(a + (b - a) * 0.5);
    let _ = h.try_run();
    for _ in 0..modes {
        h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Space);
        let _ = h.try_run();
    }
    for k in 6..=10 {
        h.hover_at(a + (b - a) * (k as f32 / 10.0));
        let _ = h.try_run();
    }
    button(h, b, false);
    h.run();
    h.run();
}

fn save_and_compare(h: &mut App, dir: &std::path::Path) -> Board {
    let model = board(h);
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    let said: Vec<_> = h.state().messages.iter().rev().take(2).cloned().collect();
    let dirty = h.state().project.as_ref().unwrap().is_dirty(DOC);
    assert!(!dirty, "saved: {said:?}");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let diff = tr_io_refeda::pcbwrite::board_difference_by_value(&back, &model);
    assert_eq!(diff, None);
    back
}

fn segment_notes(h: &App) -> usize {
    let hit = |m: &&String| m.contains("the arc edges became straight segments");
    h.state().messages.iter().filter(hit).count()
}

/// How far (µm) the ring is from the circle through `a`, `m`, `b`, over the corners and the chord middles on the side
/// of the right edge x > `x` (mm). The circle is worked out here, not taken from the app.
fn off_circle_um(c: &Contour, a: (f64, f64), m: (f64, f64), x: f64) -> (usize, f64) {
    // circle through a, its mirror about y = m.1, and m: centre on y = m.1
    let (dy, dx) = (a.1 - m.1, m.0 - a.0);
    let r = (dx * dx + dy * dy) / (2.0 * dx);
    let centre = (m.0 - r, m.1);
    let v: Vec<(f64, f64)> = c
        .vertices
        .iter()
        .map(|v| (to_mm(v.p.x), to_mm(v.p.y)))
        .collect();
    let (mut n, mut worst) = (0, 0.0f64);
    for i in 0..v.len() {
        let (s, e) = (v[i], v[(i + 1) % v.len()]);
        if s.0 < x - 1e-4 || e.0 < x - 1e-4 {
            continue;
        }
        n += 1;
        for q in [s, ((s.0 + e.0) / 2.0, (s.1 + e.1) / 2.0)] {
            let d = (q.0 - centre.0).hypot(q.1 - centre.1) - r;
            worst = worst.max(d.abs() * 1000.0);
        }
    }
    (n, worst)
}

/// The right edge pulled into an arc (Incurvate) on copper, the solder mask, a mechanical layer and a board cutout:
/// segments under 1 µm from the arc, one Messages line, ONE undo step, saved and read back equal.
#[test]
fn an_arc_on_a_region_with_a_hole_becomes_segments_and_is_saved() {
    for (tag, layer, kind) in [
        ("cu", Layer::Copper(0), RegionKind::Copper),
        ("mask", Layer::SolderMask(Side::Top), RegionKind::Copper),
        ("mech", Layer::Mechanical(1), RegionKind::Copper),
        ("cut", Layer::MultiLayer, RegionKind::BoardCutout),
    ] {
        let (mut h, dir) = harness(tag);
        let id = holed_region(&mut h, layer, kind);
        let before = board(&mut h).region(id).unwrap().clone();
        let depth = lb(&mut h).ed.undo_depth();
        drag(&mut h, p(20.0, 15.0), p(22.0, 15.0), 2);
        let r: Region = board(&mut h).region(id).unwrap().clone();
        assert!(
            !r.shape.outer.has_arcs(),
            "{tag}: {} corners",
            r.shape.outer.len()
        );
        assert_eq!(r.shape.holes, before.shape.holes, "{tag}: the hole stays");
        let right = r.shape.outer.vertices.iter().map(|v| v.p.x).max().unwrap();
        let (n, um) = off_circle_um(&r.shape.outer, (20.0, 20.0), (to_mm(right), 15.0), 20.0);
        assert!(n > 40, "{tag}: {n} segments");
        assert!(um < 1.0, "{tag}: {um} µm from the arc");
        assert_eq!(segment_notes(&h), 1, "{tag}: {:?}", h.state().messages);
        assert_eq!(lb(&mut h).ed.undo_depth(), depth + 1, "{tag}: one step");
        lb(&mut h).ed.undo();
        assert!(
            board(&mut h).region(id).unwrap().shape == before.shape,
            "{tag}"
        );
        lb(&mut h).ed.redo();
        h.run();
        let back = save_and_compare(&mut h, &dir);
        let same = back
            .regions()
            .iter()
            .any(|x| x.shape == r.shape && x.kind == kind);
        assert!(same, "{tag}: the region is in the file");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The way a user gets there without any file from elsewhere: a pour with a cutout inside, Explode Selected Polygons
/// To Free Primitives, then a corner of the copper region mitred to an arc.
#[test]
fn exploded_copper_with_a_hole_takes_a_round_corner_and_is_saved() {
    let (mut h, dir) = harness("explode");
    let gnd = board(&mut h).net_by_name("GND").map(|n| n.id);
    let id = tr_ui::place::polygon_pour(
        &mut lb(&mut h).ed,
        Layer::Copper(0),
        &rect(8.0, 10.0, 20.0, 20.0),
        gnd,
    );
    lb(&mut h).ed.edit_with("Test Cutout", move |b| {
        let cut = Shape::new(rect(11.0, 13.0, 15.0, 17.0).cw());
        b.add_region(Layer::Copper(0), cut, RegionKind::PolygonCutout, None);
        if let Some(x) = b.polygon_mut(id) {
            x.settings.remove_dead_copper = false;
        }
        tr_ui::pour_edit::repour_in(b, &[id]);
    });
    h.run();
    select(&mut h, id.into());
    h.state_mut()
        .pour_cmd(DOC, tr_ui::pour_edit::PourCmd::ExplodeSelected);
    h.run();
    let b = board(&mut h);
    let of_pour = |r: &&Region| r.kind == RegionKind::Copper && !r.shape.holes.is_empty();
    let r = b
        .regions()
        .iter()
        .find(of_pour)
        .expect("copper with a hole")
        .clone();
    // its lower right corner
    let far = |q: &Point| q.x - q.y;
    let corner = r
        .shape
        .outer
        .vertices
        .iter()
        .map(|v| v.p)
        .max_by_key(far)
        .unwrap();
    select(&mut h, r.id.into());
    drag(&mut h, corner, corner + p(1.5, -1.5), 2);
    let now = board(&mut h).region(r.id).unwrap().clone();
    assert!(
        now.shape.outer.len() > r.shape.outer.len() + 10,
        "a round corner"
    );
    assert!(!now.shape.outer.has_arcs());
    assert_eq!(segment_notes(&h), 1);
    save_and_compare(&mut h, &dir);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A region without a hole keeps its true arc, and nothing is said.
#[test]
fn an_arc_on_a_region_without_a_hole_stays_an_arc() {
    let (mut h, dir) = harness("solid");
    let id = holed_region(&mut h, Layer::Copper(0), RegionKind::Copper);
    lb(&mut h).ed.edit_with("No Hole", move |b| {
        b.region_mut(id).unwrap().shape.holes.clear();
    });
    h.run();
    drag(&mut h, p(20.0, 15.0), p(22.0, 15.0), 2);
    assert!(board(&mut h).region(id).unwrap().shape.outer.has_arcs());
    assert_eq!(segment_notes(&h), 0);
    save_and_compare(&mut h, &dir);
    let _ = std::fs::remove_dir_all(&dir);
}
