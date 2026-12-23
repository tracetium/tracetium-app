//! Review R-Q-126 (S1-1 of the Q-126 review): Explode of a hatched pour puts its tracks on the copper bars of the
//! lattice the pour engine made (anchored at the ZONE box – the outline clipped by the board edge clearance), never a
//! track shorter than 1 µm, and solid copper stays whole as free regions for every hatch mode; a region turned into a
//! Polygon Cutout stays on copper (the current copper layer); Modify Board Shape finishes a single straight leg on
//! the border, places one leg with look-ahead on, and dashes exactly the look-ahead leg.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mm, Point};
use tr_model::{Layer, ObjectId, PolygonId, RegionKind};
use tr_ui::pour_edit::PourCmd;
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";
const TOP: Layer = Layer::Copper(0);

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-rq126-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    set_current(&mut h, TOP);
    (h, dir)
}

fn set_current(h: &mut Harness<'static, TracetiumApp>, l: Layer) {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .layers
        .entry(DOC.to_string())
        .or_default()
        .current = Some(l);
    h.run();
}

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    match h.state().project.as_ref().unwrap().boards.get(DOC) {
        Some(Ok(lb)) => lb.board().clone(),
        _ => panic!("board"),
    }
}

fn editor<'a>(h: &'a mut Harness<'static, TracetiumApp>) -> &'a mut tr_edit::BoardEditor {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
}

fn select(h: &mut Harness<'static, TracetiumApp>, ids: &[ObjectId]) {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_selection
        .insert(DOC.to_string(), ids.to_vec());
    h.run_steps(6);
    h.run_steps(6);
}

/// A point on the file's 1e-4 mil grid nearest to (x, y) mm.
fn p(x: f64, y: f64) -> Point {
    let g = |v: f64| tr_model::units::from_refeda(tr_model::units::to_refeda(mm(v)));
    Point::new(g(x), g(y))
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<(f64, f64)> {
    vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

/// A hatched pour (0.3 mm bars, 1 mm pitch) on the top layer and GND that keeps its copper (Remove Dead Copper off).
fn hatched_pour(
    h: &mut Harness<'static, TracetiumApp>,
    pts: &[(f64, f64)],
    hatch_45: bool,
) -> PolygonId {
    let gnd = board(h).net_by_name("GND").map(|n| n.id);
    let c = tr_model::Contour::from_points(pts.iter().map(|(x, y)| p(*x, *y)));
    let id = tr_ui::place::polygon_pour(editor(h), TOP, &c, gnd);
    editor(h).edit_with("Hatched", move |b| {
        if let Some(x) = b.polygon_mut(id) {
            x.settings.remove_dead_copper = false;
            x.settings.fill = tr_model::PourFill::Hatched {
                track_width: mm(0.3),
                grid: mm(1.0),
                hatch_45,
                lines: tr_model::HatchLines::Both,
            };
        }
        tr_ui::pour_edit::repour_in(b, &[id]);
    });
    h.run();
    assert!(
        board(h)
            .polygon(id)
            .and_then(|x| x.fill.as_ref())
            .is_some_and(|f| !f.is_empty()),
        "the test pour has copper"
    );
    id
}

fn in_shape(s: &tr_model::Shape, q: Point) -> bool {
    tr_ui::pour_edit::inside(&s.outer, q) && !s.holes.iter().any(|x| tr_ui::pour_edit::inside(x, q))
}

fn seg_dist(q: Point, t: &tr_model::Track) -> f64 {
    let (ax, ay, bx, by) = (
        t.start.x as f64,
        t.start.y as f64,
        t.end.x as f64,
        t.end.y as f64,
    );
    let (dx, dy) = (bx - ax, by - ay);
    let l2 = (dx * dx + dy * dy).max(1.0);
    let u = (((q.x as f64 - ax) * dx + (q.y as f64 - ay) * dy) / l2).clamp(0.0, 1.0);
    ((q.x as f64 - ax - u * dx).powi(2) + (q.y as f64 - ay - u * dy).powi(2)).sqrt()
}

struct Exploded {
    fill: Vec<tr_model::Shape>,
    tracks: Vec<tr_model::Track>,
    regions: Vec<tr_model::Region>,
}

fn explode(h: &mut Harness<'static, TracetiumApp>, id: PolygonId) -> Exploded {
    let g0 = board(h).polygon(id).unwrap().clone();
    let b0 = board(h);
    let t0: std::collections::HashSet<_> = b0.tracks().iter().map(|t| t.id).collect();
    let r0: std::collections::HashSet<_> = b0.regions().iter().map(|r| r.id).collect();
    select(h, &[id.into()]);
    h.state_mut().pour_cmd(DOC, PourCmd::ExplodeSelected);
    h.run();
    let b1 = board(h);
    assert!(b1.polygon(id).is_none(), "{:?}", h.state().messages.last());
    Exploded {
        fill: g0.fill.clone().unwrap(),
        tracks: b1
            .tracks()
            .iter()
            .filter(|t| !t0.contains(&t.id))
            .cloned()
            .collect(),
        regions: b1
            .regions()
            .iter()
            .filter(|r| !r0.contains(&r.id) && r.kind == RegionKind::Copper)
            .cloned()
            .collect(),
    }
}

/// Every track lies on a copper bar: both sides of it, just inside its width, are copper all along – a lattice
/// anchored at the wrong box runs its tracks over the holes; no track is shorter than 1 µm.
fn assert_tracks_on_bars(e: &Exploded) {
    assert!(e.tracks.len() > 10, "{}", e.tracks.len());
    let inside = |q: Point| e.fill.iter().any(|s| in_shape(s, q));
    for t in &e.tracks {
        let (dx, dy) = ((t.end.x - t.start.x) as f64, (t.end.y - t.start.y) as f64);
        let len = (dx * dx + dy * dy).sqrt();
        assert!(len >= mm(0.001) as f64, "a track of {len} units: {t:?}");
        let (nx, ny) = (-dy / len, dx / len);
        let off = (t.width / 2 - mm(0.01)) as f64;
        for k in 0..=8 {
            let u = k as f64 / 8.0;
            let (cx, cy) = (t.start.x as f64 + u * dx, t.start.y as f64 + u * dy);
            for s in [-1.0, 1.0] {
                let q = Point::new(
                    (cx + s * off * nx).round() as i64,
                    (cy + s * off * ny).round() as i64,
                );
                assert!(inside(q), "track {t:?} leaves the copper at {q:?}");
            }
        }
    }
}

/// Tracks and regions together cover the old copper (sampled over `area`, ≥ 99.5 %) and no region reaches outside.
fn assert_covered(e: &Exploded, area: (Point, Point)) {
    let inside = |q: Point| e.fill.iter().any(|s| in_shape(s, q));
    let (lo, hi) = area;
    let (mut cu, mut hit, mut outside) = (0, 0, 0);
    for i in 0..150 {
        for j in 0..150 {
            let q = Point::new(
                lo.x + ((hi.x - lo.x) as f64 * (i as f64 + 0.5) / 150.0) as i64,
                lo.y + ((hi.y - lo.y) as f64 * (j as f64 + 0.5) / 150.0) as i64,
            );
            let in_region = e.regions.iter().any(|r| in_shape(&r.shape, q));
            if inside(q) {
                cu += 1;
                if in_region
                    || e.tracks
                        .iter()
                        .any(|t| seg_dist(q, t) <= (t.width / 2) as f64 + 1.0)
                {
                    hit += 1;
                }
            } else if in_region {
                outside += 1;
            }
        }
    }
    assert!(
        cu > 0 && hit as f64 >= 0.995 * cu as f64,
        "{hit} of {cu} copper samples covered"
    );
    assert_eq!(outside, 0, "region samples outside the old copper");
}

/// No track runs through a free region: the middle half of every track's centre line is outside every region (solid
/// copper is not sliced by the lattice).
fn assert_regions_not_sliced(e: &Exploded) {
    for t in &e.tracks {
        for k in 1..=3 {
            let u = 0.25 + 0.125 * k as f64;
            let q = Point::new(
                t.start.x + ((t.end.x - t.start.x) as f64 * u) as i64,
                t.start.y + ((t.end.y - t.start.y) as f64 * u) as i64,
            );
            assert!(
                !e.regions.iter().any(|r| in_shape(&r.shape, q)),
                "track {t:?} runs through a free region at {q:?}"
            );
        }
    }
}

/// S1-1 (1): a 45° pour drawn over the board's lower-left corner – the zone box starts at the board edge clearance,
/// not at the outline's corner: the tracks lie on the bars of the poured lattice.
#[test]
fn hatched_45_pour_clipped_by_the_board_edge_explodes_onto_its_bars() {
    let (mut h, _dir) = harness("edge45");
    let bb = board(&h).outline().bbox();
    let (x0, y0) = (
        tr_model::units::to_mm(bb.min.x),
        tr_model::units::to_mm(bb.min.y),
    );
    let id = hatched_pour(&mut h, &rect(x0 - 2.0, y0 - 2.0, x0 + 9.0, y0 + 8.0), true);
    let e = explode(&mut h, id);
    assert_tracks_on_bars(&e);
    assert_regions_not_sliced(&e);
    assert_covered(&e, (p(x0, y0), p(x0 + 9.0, y0 + 8.0)));
}

/// S1-1 (1): a 45° rectangle inside the board: the border copper (the band along the box and the corners no whole
/// diamond fills) is not cut into slices – no track runs through a region, and each solid piece is ONE region (at
/// most 10 here; the reviewed build made 115 for a 12 × 10 mm pour).
#[test]
fn hatched_45_border_copper_stays_whole() {
    let (mut h, _dir) = harness("whole45");
    let id = hatched_pour(&mut h, &rect(12.0, 17.5, 24.0, 27.5), true);
    let e = explode(&mut h, id);
    assert_tracks_on_bars(&e);
    assert_regions_not_sliced(&e);
    assert_covered(&e, (p(12.0, 17.5), p(24.0, 27.5)));
    assert!(e.regions.len() <= 10, "{} regions", e.regions.len());
}

/// S1-1 (1): a 90° pour whose box is no whole number of pitches leaves a solid strip along one side – it becomes a
/// free region (the reviewed build made tracks only and lost it), tracks on the bars.
#[test]
fn hatched_90_off_pitch_strip_becomes_a_region() {
    let (mut h, _dir) = harness("strip90");
    let id = hatched_pour(&mut h, &rect(12.0, 17.5, 22.65, 28.15), false);
    let e = explode(&mut h, id);
    assert_tracks_on_bars(&e);
    assert_regions_not_sliced(&e);
    assert!(!e.regions.is_empty(), "the strip is a region");
    assert_covered(&e, (p(12.0, 17.5), p(22.65, 28.15)));
}

fn square(x: f64, y: f64) -> tr_model::Shape {
    tr_model::Shape::new(
        tr_model::Contour::from_points([
            p(x, y),
            p(x + 2.0, y),
            p(x + 2.0, y + 2.0),
            p(x, y + 2.0),
        ])
        .cw(),
    )
}

/// S1-1 (2): Kind → Polygon Cutout of a region on a mechanical layer moves it onto copper (a cutout off copper cuts
/// no pour); a region leaving Board Cutout goes on the CURRENT copper layer (the reviewed build always used top).
#[test]
fn region_kind_keeps_cutouts_on_the_current_copper_layer() {
    let (mut h, _dir) = harness("kind");
    // the rule itself, on clones of a region placed on a mechanical layer
    let m = editor(&mut h).edit_with("Region", move |bb| {
        bb.add_region(
            Layer::Mechanical(1),
            square(20.0, 18.0),
            RegionKind::Copper,
            None,
        )
    });
    h.run();
    let r0 = board(&h).region(m).unwrap().clone();
    let mut r = r0.clone();
    tr_ui::pour_edit::set_region_kind(&mut r, RegionKind::PolygonCutout, Some(Layer::Copper(1)));
    assert_eq!(
        (r.layer, r.kind),
        (Layer::Copper(1), RegionKind::PolygonCutout)
    );
    let mut r = r0.clone();
    r.layer = Layer::Overlay(tr_model::Side::Top);
    tr_ui::pour_edit::set_region_kind(&mut r, RegionKind::PolygonCutout, None);
    assert_eq!(
        r.layer,
        Layer::Copper(0),
        "top when no copper layer is current"
    );
    // a cavity / solid region on a mechanical layer stays there (only a cutout must be on copper)
    let mut r = r0.clone();
    tr_ui::pour_edit::set_region_kind(&mut r, RegionKind::Cavity, Some(Layer::Copper(1)));
    assert_eq!(r.layer, Layer::Mechanical(1));
    // in the Properties panel: bottom copper is current, a board cutout region → Kind Copper lands on bottom
    let bottom = Layer::Copper(board(&h).copper_count() - 1);
    let (a, b) = editor(&mut h).edit_with("Regions", move |bb| {
        (
            bb.add_region(
                Layer::MultiLayer,
                square(12.0, 18.0),
                RegionKind::BoardCutout,
                None,
            ),
            bb.add_region(
                Layer::Mechanical(1),
                square(16.0, 18.0),
                RegionKind::Copper,
                None,
            ),
        )
    });
    set_current(&mut h, bottom);
    select(&mut h, &[a.into()]);
    pick(&mut h, "Board Cutout", "Copper");
    let ra = board(&h).region(a).unwrap().clone();
    assert_eq!((ra.kind, ra.layer), (RegionKind::Copper, bottom));
    // both regions at once: Kind → Polygon Cutout puts the mechanical one on the current copper layer as well
    select(&mut h, &[a.into(), b.into()]);
    pick(&mut h, "Copper", "Polygon Cutout");
    let (ra, rb) = (
        board(&h).region(a).unwrap().clone(),
        board(&h).region(b).unwrap().clone(),
    );
    assert_eq!(
        (ra.kind, ra.layer, rb.kind, rb.layer),
        (
            RegionKind::PolygonCutout,
            bottom,
            RegionKind::PolygonCutout,
            bottom
        )
    );
}

fn pick(h: &mut Harness<'static, TracetiumApp>, combo_value: &str, item: &str) {
    use egui::accesskit::Role;
    use egui_kittest::kittest::by;
    let combo = h
        .query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some(combo_value))
        .unwrap_or_else(|| panic!("combo showing {combo_value:?}"));
    let at = combo.rect().center();
    combo.click();
    h.run_steps(6);
    h.query_all(by().label(item))
        .min_by(|a, b| {
            let d = |n: &egui_kittest::Node<'_>| n.rect().center().distance(at);
            d(a).total_cmp(&d(b))
        })
        .unwrap_or_else(|| panic!("item {item:?}"))
        .click();
    h.run_steps(6);
    h.run_steps(6);
}

fn click(h: &mut Harness<'static, TracetiumApp>, q: Point) {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let pos = view.to_screen(q);
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    h.run();
}

fn start_modify(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label("Board Shape ⏵").click();
    h.run();
    h.get_by_label("Modify Board Shape").click();
    h.run();
}

fn modify_op(h: &Harness<'static, TracetiumApp>) -> Option<tr_ui::outline_edit::OutlinePlace> {
    match h.state().tool.as_ref() {
        Some(tr_ui::Tool::BoardModifyShape(op)) => Some(op.clone()),
        _ => None,
    }
}

fn area_mm2(c: &tr_model::Contour) -> f64 {
    c.signed_area().abs() / (mm(1.0) as f64).powi(2)
}

/// S1-1 (3): a 45° chamfer of the board's lower-left corner – ONE straight leg from the bottom edge to the left edge
/// in the default 45° mode – finishes on the second border click (the reviewed build turned it into a corner).
#[test]
fn modify_board_shape_single_leg_chamfer_finishes() {
    let (mut h, _dir) = harness("chamfer");
    let bb = board(&h).outline().bbox();
    let at = |dx: f64, dy: f64| Point::new(bb.min.x + mm(dx), bb.min.y + mm(dy));
    let a0 = area_mm2(board(&h).outline());
    start_modify(&mut h);
    assert_eq!(
        modify_op(&h).map(|o| o.mode),
        Some(tr_ui::outline_edit::CornerMode::Deg45)
    );
    click(&mut h, at(5.0, 0.0));
    click(&mut h, at(0.0, 5.0));
    assert!(
        h.state().tool.is_none(),
        "the second border click finishes: {:?}",
        h.state().messages.last()
    );
    let got = a0 - area_mm2(board(&h).outline());
    assert!((got - 5.0 * 5.0 / 2.0).abs() < 0.01, "removed {got} mm²");
}

/// S1-1 (3): with look-ahead on (key 1) a border click places the first leg only – the tool stays with the corner;
/// the next border click reached by one leg finishes. The look-ahead leg is the dashed edge of the preview, the placed
/// leg is not; without look-ahead the open chain has no dashed edge.
#[test]
fn modify_board_shape_look_ahead_places_one_leg() {
    let (mut h, _dir) = harness("lookahead");
    let bb = board(&h).outline().bbox();
    let at = |dx: f64, dy: f64| Point::new(bb.min.x + mm(dx), bb.min.y + mm(dy));
    let a0 = area_mm2(board(&h).outline());
    start_modify(&mut h);
    // 90° mode (Shift+Space twice: 45° → 45° with arc → 90°), Space: the vertical leg first
    h.hover_at(h.state().project.as_ref().unwrap().views[DOC].to_screen(at(8.0, 8.0)));
    h.run();
    for _ in 0..2 {
        h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Space);
        h.run();
    }
    h.key_press(egui::Key::Space);
    h.run();
    let op = modify_op(&h).expect("tool");
    assert_eq!(
        (op.mode, op.flip),
        (tr_ui::outline_edit::CornerMode::Deg90, true)
    );
    // start on the bottom edge, look-ahead on
    click(&mut h, at(5.0, 0.0));
    h.key_press(egui::Key::Num1);
    h.run();
    let op = modify_op(&h).expect("tool");
    assert!(op.look_ahead && op.corners.len() == 1, "{op:?}");
    // the preview to the left edge: up to the inner corner (placed by a click, solid), then the look-ahead leg (dashed)
    let pv = op.preview(Some(at(0.0, 5.0)));
    assert_eq!(pv.contour.len(), 3, "{:?}", pv.contour);
    assert!(!pv.is_dashed(0) && pv.is_dashed(1), "{}", pv.dashed_from);
    let mut off = op.clone();
    off.look_ahead = false;
    let pv = off.preview(Some(at(0.0, 5.0)));
    assert!(
        (0..pv.contour.len() - 1).all(|i| !pv.is_dashed(i)),
        "no proposal without look-ahead: {}",
        pv.dashed_from
    );
    // the click on the left edge places the vertical leg only; the tool goes on with the inner corner
    click(&mut h, at(0.0, 5.0));
    let op = modify_op(&h).expect("the tool stays after one leg");
    assert_eq!(op.corners.len(), 2, "{:?}", op.corners);
    let k = op.corners[1].p;
    assert!(
        (k.x - at(5.0, 5.0).x).abs() < mm(0.001) && (k.y - at(5.0, 5.0).y).abs() < mm(0.001),
        "the inner corner {k:?}"
    );
    // the same click again: one leg to the border – finished, a 5.0 mm square cut off the corner
    click(&mut h, at(0.0, 5.0));
    assert!(
        h.state().tool.is_none(),
        "finished: {:?}",
        h.state().messages.last()
    );
    let got = a0 - area_mm2(board(&h).outline());
    assert!((got - 5.0 * 5.0).abs() < 0.01, "removed {got} mm²");
}
