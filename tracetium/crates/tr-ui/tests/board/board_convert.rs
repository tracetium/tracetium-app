//! QUEUE Q-053 phase 4 (spec §4.2, acceptance 3): Tools › Convert › Create Polygon / Region / Cutout / Board Cutout
//! from Selected Primitives and Design › Board Shape › Define Board Shape from Selected Objects – the centre lines
//! of the selected tracks and arcs become the outline (arcs kept where the object can hold them), the sources stay
//! selected, one undo step; an outline that does not close opens the window that names the place and offers the
//! outer edges. KB-0073, KB-0318, KB-0302, KB-0174 / KB-0159 as tests.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_model::{Layer, ObjectId, PourFill, RegionKind};
use tr_ui::convert::ConvertKind;
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn editor<'a>(h: &'a mut Harness<'static, TracetiumApp>) -> &'a mut tr_edit::BoardEditor {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
}

fn depth(h: &mut Harness<'static, TracetiumApp>) -> usize {
    editor(h).undo_depth()
}

fn label(h: &mut Harness<'static, TracetiumApp>) -> String {
    editor(h).undo_label().unwrap_or("").to_string()
}

fn selection(h: &Harness<'static, TracetiumApp>) -> Vec<ObjectId> {
    h.state()
        .project
        .as_ref()
        .unwrap()
        .board_selection
        .get(DOC)
        .cloned()
        .unwrap_or_default()
}

fn select(h: &mut Harness<'static, TracetiumApp>, ids: &[ObjectId]) {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_selection
        .insert(DOC.to_string(), ids.to_vec());
    h.run();
}

fn set_layer(h: &mut Harness<'static, TracetiumApp>, l: Layer) {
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

fn undo(h: &mut Harness<'static, TracetiumApp>) {
    editor(h).undo();
    h.run();
    h.run();
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-convert-{tag}-{}-{:?}",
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
    (h, dir)
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

/// Free tracks through the corners `pts` (closed when `close`), 10 mil wide, on `layer`; their ids.
fn add_chain(
    h: &mut Harness<'static, TracetiumApp>,
    layer: Layer,
    pts: &[Point],
    close: bool,
) -> Vec<ObjectId> {
    let n = pts.len();
    let last = if close { n } else { n - 1 };
    let segs: Vec<_> = (0..last)
        .map(|i| (layer, pts[i], pts[(i + 1) % n], mil(10.0), None))
        .collect();
    let ids = editor(h).add_tracks(&segs, "Place Track");
    h.run();
    ids.into_iter().map(ObjectId::from).collect()
}

const SQ: [(f64, f64); 4] = [
    (900.0, 400.0),
    (1100.0, 400.0),
    (1100.0, 600.0),
    (900.0, 600.0),
];

fn sq() -> Vec<Point> {
    SQ.iter().map(|(x, y)| p(*x, *y)).collect()
}

fn corners(c: &tr_model::Contour) -> Vec<Point> {
    let mut v: Vec<Point> = c.vertices.iter().map(|v| v.p).collect();
    v.sort_by_key(|q| (q.x, q.y));
    v
}

fn sorted(mut v: Vec<Point>) -> Vec<Point> {
    v.sort_by_key(|q| (q.x, q.y));
    v
}

fn messages(h: &Harness<'static, TracetiumApp>) -> String {
    h.state().messages.join("\n")
}

/// Acceptance 3, first half: a closed outline of four tracks → each command makes its object with the vertices of
/// the centre lines; the sources stay selected, the new object is not selected; one undo step each.
#[test]
fn closed_outline_of_tracks_becomes_each_kind_of_object() {
    let (mut h, _dir) = harness("closed");
    // the outline is drawn on a mechanical layer (the objects are made on the CURRENT layer)
    let ids = add_chain(&mut h, Layer::Mechanical(1), &sq(), true);
    // a fill among the selection is ignored and counted
    let fill = editor(&mut h).add_fill(
        Layer::Copper(0),
        p(1200.0, 400.0),
        p(1250.0, 450.0),
        "Place Fill",
    );
    let mut sel = ids.clone();
    sel.push(fill.into());
    select(&mut h, &sel);
    set_layer(&mut h, Layer::Copper(0));
    let b0 = board(&h);

    // Create Polygon: a pour on the current layer, no net, Fill Mode None, Auto Naming, poured at once
    let d0 = depth(&mut h);
    assert_eq!(h.state().convert_refused(ConvertKind::Polygon), None);
    h.state_mut().convert_command(ConvertKind::Polygon, false);
    h.run();
    let b1 = board(&h);
    let new: Vec<_> = b1
        .polygons()
        .iter()
        .filter(|x| b0.polygons().get(x.id).is_none())
        .collect();
    assert_eq!(new.len(), 1);
    let g = new[0];
    assert_eq!(
        (g.layer, g.net, g.settings.fill, g.auto_name),
        (Layer::Copper(0), None, PourFill::None, true)
    );
    assert_eq!(
        corners(&g.outline),
        sorted(sq()),
        "the centre-line corners, exactly"
    );
    // poured at once – without a net and with Remove Dead Copper every piece of it is dead copper: none is left
    // until a net is assigned (the message says so)
    assert_eq!(g.fill, None);
    assert!(g.name.starts_with("NONET_L01_P"), "{}", g.name);
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d0 + 1, ConvertKind::Polygon.label().to_string())
    );
    assert_eq!(
        selection(&h),
        sel,
        "the sources stay selected, the pour is not"
    );
    assert_eq!(b1.tracks().len(), b0.tracks().len(), "the tracks stay");
    let m = messages(&h);
    assert!(
        m.contains("Create Polygon from Selected Primitives: 1 polygon pour made on Top Layer (No Net, Fill Mode None: assign a net in its Properties to get copper); 1 other selected object(s) ignored."),
        "{m}"
    );
    undo(&mut h);
    assert_eq!(board(&h).polygons().len(), b0.polygons().len());

    // Create Region / Cutout / Board Cutout: a region of the kind; a board cutout on Multi-Layer
    for (kind, rk, layer) in [
        (ConvertKind::Region, RegionKind::Copper, Layer::Copper(0)),
        (
            ConvertKind::Cutout,
            RegionKind::PolygonCutout,
            Layer::Copper(0),
        ),
        (
            ConvertKind::BoardCutout,
            RegionKind::BoardCutout,
            Layer::MultiLayer,
        ),
    ] {
        let d = depth(&mut h);
        h.state_mut().convert_command(kind, false);
        h.run();
        h.run();
        let b = board(&h);
        let new: Vec<_> = b
            .regions()
            .iter()
            .filter(|x| b0.regions().get(x.id).is_none())
            .collect();
        assert_eq!(new.len(), 1, "{kind:?}");
        assert_eq!((new[0].kind, new[0].layer, new[0].net), (rk, layer, None));
        assert_eq!(corners(&new[0].shape.outer), sorted(sq()), "{kind:?}");
        assert!(new[0].shape.outer.signed_area2() < 0, "stored clockwise");
        assert_eq!(
            (depth(&mut h), label(&mut h)),
            (d + 1, kind.label().to_string())
        );
        assert_eq!(selection(&h), sel);
        undo(&mut h);
        assert_eq!(board(&h).regions().len(), b0.regions().len());
    }

    // the menu: Tools › Convert › Create Cutout from Selected Primitives
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("Convert ⏵").click();
    h.run();
    h.get_by_label("Create Cutout from Selected Primitives")
        .click();
    h.run();
    h.run();
    assert_eq!(board(&h).regions().len(), b0.regions().len() + 1);
    assert_eq!(label(&mut h), "Create Cutout from Selected Primitives");
    undo(&mut h);

    // a polygon pour and a cutout need a copper layer; a region and a board cutout do not
    set_layer(&mut h, Layer::Overlay(tr_model::Side::Top));
    for kind in [ConvertKind::Polygon, ConvertKind::Cutout] {
        let why = h.state().convert_refused(kind).expect("refused");
        assert!(why.contains("copper layer"), "{why}");
        let d = depth(&mut h);
        h.state_mut().convert_command(kind, false);
        h.run();
        assert_eq!(depth(&mut h), d);
    }
    assert_eq!(h.state().convert_refused(ConvertKind::Region), None);
    assert_eq!(h.state().convert_refused(ConvertKind::BoardCutout), None);
    // nothing to trace: refused with the reason
    select(&mut h, &[fill.into()]);
    let why = h
        .state()
        .convert_refused(ConvertKind::Region)
        .expect("refused");
    assert!(why.contains("Select the tracks and arcs"), "{why}");
}

/// Acceptance 3 / KB-0073: an outline with an arc corner – the pour keeps the arc, a region stores chords; an open
/// chain makes no polygon and says where it is open.
#[test]
fn arc_corner_is_kept_in_a_pour_and_in_a_region() {
    let (mut h, dir) = harness("arc");
    // square 900..1100 × 400..600 mil with the corner (1100, 600) rounded by r = 50 mil
    let pts = [p(900.0, 400.0), p(1100.0, 400.0), p(1100.0, 550.0)];
    let mut ids = add_chain(&mut h, Layer::Copper(0), &pts, false);
    ids.extend(add_chain(
        &mut h,
        Layer::Copper(0),
        &[p(1050.0, 600.0), p(900.0, 600.0), p(900.0, 400.0)],
        false,
    ));
    let arc = editor(&mut h).add_arc(
        Layer::Copper(0),
        p(1050.0, 550.0),
        mil(50.0),
        0.0,
        90.0,
        mil(10.0),
        None,
        "Place Arc",
    );
    ids.push(arc.into());
    select(&mut h, &ids);
    set_layer(&mut h, Layer::Copper(0));
    let b0 = board(&h);
    h.state_mut().convert_command(ConvertKind::Polygon, false);
    h.run();
    let b1 = board(&h);
    let g = b1
        .polygons()
        .iter()
        .find(|x| b0.polygons().get(x.id).is_none())
        .expect("the pour");
    assert_eq!(g.outline.len(), 5, "{:?}", g.outline);
    let v = g
        .outline
        .vertices
        .iter()
        .find(|v| v.arc.is_some())
        .expect("the arc edge is kept");
    assert_eq!(v.arc.unwrap().center, p(1050.0, 550.0));
    // KB-0073: the vertex set equals the contour
    for q in [
        p(900.0, 400.0),
        p(1100.0, 400.0),
        p(1100.0, 550.0),
        p(1050.0, 600.0),
        p(900.0, 600.0),
    ] {
        assert!(g.outline.vertices.iter().any(|v| v.p == q), "{q:?}");
    }
    // File › Save (Q-121 part 2): the outline-only pour without a net has no copper – it is saved as it is
    // (HATCHSTYLE=None, no track, no region) with its arc edge
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "{}",
        messages(&h)
    );
    let (back0, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let g0 = back0
        .polygons()
        .iter()
        .find(|x| x.name == g.name)
        .expect("the outline-only pour is in the file");
    assert_eq!(g0.settings.fill, PourFill::None);
    assert_eq!(g0.outline, g.outline);
    assert!(!back0.tracks().iter().any(|t| t.pour == Some(g0.id)));
    // Properties › Fill Mode Solid: saved → reopened equal (the pour with its arc edge); ids are new after the save
    let gid = board(&h)
        .polygons()
        .iter()
        .find(|x| x.name == g.name)
        .unwrap()
        .id;
    editor(&mut h).edit_with("Change Fill Mode", move |b| {
        if let Some(x) = b.polygon_mut(gid) {
            x.settings.fill = PourFill::Solid;
            x.fill = None;
        }
    });
    h.state_mut().repour_all(DOC);
    h.run();
    let model = board(&h);
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "saved: {:?}",
        h.state().messages.iter().rev().take(3).collect::<Vec<_>>()
    );
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&back, &model),
        None
    );
    // the ids are new after the save: select the tracks and the arc again
    let b2 = board(&h);
    let again: Vec<ObjectId> = b2
        .tracks()
        .iter()
        .filter(|t| t.net.is_none() && t.component.is_none() && t.width == mil(10.0))
        .map(|t| ObjectId::from(t.id))
        .chain(
            b2.arcs()
                .iter()
                .filter(|a| a.radius == mil(50.0))
                .map(|a| ObjectId::from(a.id)),
        )
        .collect();
    assert_eq!(again.len(), 5);
    select(&mut h, &again);
    // Q-109: a region keeps the arc too (stored shape-based); five corners, one of them an arc edge
    h.state_mut().convert_command(ConvertKind::Region, false);
    h.run();
    let b3 = board(&h);
    let r = b3
        .regions()
        .iter()
        .find(|x| b2.regions().get(x.id).is_none())
        .expect("the region");
    assert!(r.shape.outer.has_arcs());
    assert_eq!(r.shape.outer.len(), 5, "{:?}", r.shape.outer);
    let full = (mil(200.0) as f64).powi(2);
    let cut = (mil(50.0) as f64).powi(2) * (1.0 - std::f64::consts::FRAC_PI_4);
    let area = r.shape.outer.signed_area().abs();
    assert!(
        (area - (full - cut)).abs() < 1e-6 * full,
        "{area} vs {}",
        full - cut
    );
    // KB-0073: an open chain → no polygon, a clear sentence with the place
    let open: Vec<ObjectId> = again[..4].to_vec();
    select(&mut h, &open);
    let d = depth(&mut h);
    h.state_mut().convert_command(ConvertKind::Polygon, false);
    h.run();
    assert_eq!(depth(&mut h), d, "nothing made");
    let pend = h
        .state()
        .convert_pending
        .clone()
        .expect("the open-outline window");
    assert!(
        pend.text
            .starts_with("The selected primitives do not form a closed outline – open end at ("),
        "{}",
        pend.text
    );
    h.get_by_label("Cancel").click();
    h.run();
    assert!(h.state().convert_pending.is_none());
    assert_eq!(depth(&mut h), d);
    let _ = std::fs::remove_dir_all(dir);
}

/// Acceptance 3, second half: an outline with a 0.1 mm gap → the window names the gap's place and the view centres
/// on it; Cancel changes nothing; Use Outer Edges (also Enter) makes the object from the outer boundary.
#[test]
fn gap_opens_the_window_and_outer_edges_build_the_object() {
    let (mut h, _dir) = harness("gap");
    // the last track stops 0.1 mm short of the first corner
    let mut pts = sq();
    let gap_end = Point::new(pts[0].x, pts[0].y + mm(0.1));
    pts.push(gap_end);
    let ids = add_chain(&mut h, Layer::Copper(0), &pts, false);
    select(&mut h, &ids);
    set_layer(&mut h, Layer::Copper(0));
    let b0 = board(&h);
    let d0 = depth(&mut h);
    h.state_mut().convert_command(ConvertKind::Cutout, false);
    h.run();
    let pend = h.state().convert_pending.clone().expect("the window");
    let o = b0.origin();
    let at = format!(
        "({:.3}, {:.3}) mm",
        tr_model::units::to_mm(pts[0].x - o.x),
        tr_model::units::to_mm(pts[0].y - o.y)
    );
    assert!(
        pend.text.contains(&format!(
            "open end at {at}, 0.100 mm from the nearest other open end"
        )),
        "{} (expected {at})",
        pend.text
    );
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    assert_eq!(
        view.center,
        (pts[0].x as f64, pts[0].y as f64),
        "the view centres on the open end"
    );
    assert_eq!(depth(&mut h), d0, "nothing changed yet");
    // the window: the sentence, two buttons; Cancel changes nothing
    h.get_by_label(&pend.text);
    h.get_by_label("Cancel").click();
    h.run();
    assert!(h.state().convert_pending.is_none());
    assert_eq!(depth(&mut h), d0);
    assert_eq!(board(&h).regions().len(), b0.regions().len());
    assert!(messages(&h).contains("cancelled – nothing changed"));
    // Esc cancels too
    h.state_mut().convert_command(ConvertKind::Cutout, false);
    h.run();
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(h.state().convert_pending.is_none(), "Esc = Cancel");
    assert_eq!(depth(&mut h), d0);
    // Use Outer Edges: the outer boundary of the copper (track width 10 mil → 5 mil outside the centre lines)
    h.state_mut().convert_command(ConvertKind::Cutout, false);
    h.run();
    h.get_by_label("Use Outer Edges").click();
    h.run();
    h.run();
    assert!(h.state().convert_pending.is_none());
    let b1 = board(&h);
    let r = b1
        .regions()
        .iter()
        .find(|x| b0.regions().get(x.id).is_none())
        .expect("the cutout");
    assert_eq!(
        (r.kind, r.layer),
        (RegionKind::PolygonCutout, Layer::Copper(0))
    );
    // Q-109: the round track ends of the outer edge are true arcs now
    assert!(r.shape.outer.has_arcs(), "round ends kept as arcs");
    let bb = r.shape.outer.bbox();
    // the round ends are true arcs (Q-109): `bbox` flattens them within 1 µm
    let near = |a: tr_model::Coord, b: tr_model::Coord| (a - b).abs() <= mil(0.05);
    assert!(
        near(bb.min.x, mil(895.0))
            && near(bb.min.y, mil(395.0))
            && near(bb.max.x, mil(1105.0))
            && near(bb.max.y, mil(605.0)),
        "{bb:?}"
    );
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (d0 + 1, "Create Cutout from Selected Primitives".to_string())
    );
    assert!(messages(&h).contains("from the outer edges of the selection"));
    assert_eq!(selection(&h), ids, "the sources stay selected");
    undo(&mut h);
    // Enter = the default button (Use Outer Edges)
    h.state_mut()
        .convert_command(ConvertKind::BoardCutout, false);
    h.run();
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
    assert!(h.state().convert_pending.is_none());
    let b2 = board(&h);
    assert_eq!(
        b2.board_cutouts().count(),
        1,
        "Enter built the board cutout"
    );
    // a T is refused with its own sentence
    undo(&mut h);
    let mut t = add_chain(&mut h, Layer::Copper(0), &sq(), true);
    t.extend(add_chain(
        &mut h,
        Layer::Copper(0),
        &[p(1100.0, 600.0), p(1200.0, 600.0)],
        false,
    ));
    select(&mut h, &t);
    h.state_mut().convert_command(ConvertKind::Region, false);
    h.run();
    let pend = h.state().convert_pending.clone().expect("the window");
    assert!(
        pend.text.contains("more than two primitives meet at ("),
        "{}",
        pend.text
    );
}

/// Net copper of a fill at a point.
fn copper_at(fill: &[tr_model::Shape], q: Point) -> bool {
    fill.iter().any(|s| {
        tr_ui::pour_edit::inside(&s.outer, q)
            && !s.holes.iter().any(|x| tr_ui::pour_edit::inside(x, q))
    })
}

/// KB-0318: an open U of three lines on a mechanical layer → Create Board Cutout → the window → Use Outer Edges →
/// a board cutout along the U; the pours keep clear of it. KB-0302: a track on the top layer selected, the bottom
/// layer current → Create Cutout from Selected Primitives (outer edges = the swept track) → the pour of the bottom
/// layer is open under the track, the track itself untouched.
#[test]
fn kb_0318_open_u_and_kb_0302_cutout_under_a_track() {
    let (mut h, _dir) = harness("kb");
    // the sample's stored fill is a small piece: pour the board first
    h.state_mut().repour_all(DOC);
    h.run();
    let b0 = board(&h);
    // the sample's bottom pour covers the board
    let gnd = b0
        .polygons()
        .iter()
        .find(|x| x.layer == Layer::Copper(1))
        .expect("the bottom pour")
        .id;
    let fill0 = b0.polygon(gnd).unwrap().fill.clone().expect("poured");
    for q in [
        p(1000.0, 750.0),
        p(900.0, 850.0),
        p(1000.0, 850.0),
        p(900.0, 1050.0),
        p(900.0, 1080.0),
    ] {
        assert!(copper_at(&fill0, q), "bottom copper at {q:?} before");
    }

    // KB-0318
    let u = add_chain(
        &mut h,
        Layer::Mechanical(1),
        &[
            p(900.0, 950.0),
            p(900.0, 750.0),
            p(1100.0, 750.0),
            p(1100.0, 950.0),
        ],
        false,
    );
    select(&mut h, &u);
    h.state_mut()
        .convert_command(ConvertKind::BoardCutout, false);
    h.run();
    assert!(h.state().convert_pending.is_some(), "an open U: the window");
    h.get_by_label("Use Outer Edges").click();
    h.run();
    h.run();
    let b1 = board(&h);
    assert_eq!(b1.board_cutouts().count(), 1);
    let (_, c) = b1.board_cutouts().next().unwrap();
    let a = c.signed_area2().abs() as f64 / 2.0 / (mil(1.0) as f64).powi(2);
    assert!(
        (5900.0..6100.0).contains(&a),
        "the U's own outline ≈ 600 mil × 10 mil: {a}"
    );
    let fill1 = b1.polygon(gnd).unwrap().fill.clone().unwrap();
    assert!(!copper_at(&fill1, p(1000.0, 750.0)), "no copper on the U");
    assert!(!copper_at(&fill1, p(900.0, 850.0)));
    assert!(
        copper_at(&fill1, p(1000.0, 850.0)),
        "the inside of the U stays copper"
    );
    assert_eq!(
        label(&mut h),
        "Create Board Cutout from Selected Primitives"
    );
    assert_eq!(
        depth(&mut h),
        3,
        "Repour All, the U's tracks, the cutout with its repour"
    );

    // KB-0302
    let rf = add_chain(
        &mut h,
        Layer::Copper(0),
        &[p(700.0, 1050.0), p(1100.0, 1050.0)],
        false,
    );
    let track0 = board(&h).track(tr_model::TrackId(rf[0].0)).unwrap().clone();
    select(&mut h, &rf);
    set_layer(&mut h, Layer::Copper(1));
    h.state_mut().convert_command(ConvertKind::Cutout, false);
    h.run();
    h.get_by_label("Use Outer Edges").click();
    h.run();
    h.run();
    let b2 = board(&h);
    let cut = b2
        .regions()
        .iter()
        .find(|r| r.kind == RegionKind::PolygonCutout)
        .expect("the cutout");
    assert_eq!(
        cut.layer,
        Layer::Copper(1),
        "on the current layer, not the track's"
    );
    let bb = cut.shape.outer.bbox();
    // the round ends are true arcs (Q-109): `bbox` flattens them within 1 µm
    let near = |a: tr_model::Coord, b: tr_model::Coord| (a - b).abs() <= mil(0.05);
    assert!(
        near(bb.min.x, mil(695.0))
            && near(bb.max.x, mil(1105.0))
            && near(bb.min.y, mil(1045.0))
            && near(bb.max.y, mil(1055.0)),
        "the swept track shape: {bb:?}"
    );
    let fill2 = b2.polygon(gnd).unwrap().fill.clone().unwrap();
    assert!(
        !copper_at(&fill2, p(900.0, 1050.0)),
        "the bottom pour is open under the track"
    );
    assert!(copper_at(&fill2, p(900.0, 1080.0)));
    assert_eq!(
        b2.track(track0.id).unwrap(),
        &track0,
        "the track is untouched"
    );
}

/// KB-0174 / KB-0159: a closed 50 × 30 mm outline on a mechanical layer → Design › Board Shape › Define Board Shape
/// from Selected Objects → the board is 50 × 30 mm; one undo step; two outlines are refused with the count.
#[test]
fn kb_0174_define_board_shape_from_selected_objects() {
    let (mut h, dir) = harness("shape");
    let b0 = board(&h);
    // corners on the file's 1e-4 mil grid (what the snap grid of the tools gives; 50 × 30 mm within 1.3 nm)
    let fg = |v: f64| tr_model::units::from_refeda(tr_model::units::to_refeda(mm(v)));
    let rect = [
        Point::new(fg(-2.0), fg(-1.0)),
        Point::new(fg(48.0), fg(-1.0)),
        Point::new(fg(48.0), fg(29.0)),
        Point::new(fg(-2.0), fg(29.0)),
    ];
    let ids = add_chain(&mut h, Layer::Mechanical(1), &rect, true);
    select(&mut h, &ids);
    let d0 = depth(&mut h);
    assert_eq!(h.state().convert_refused(ConvertKind::BoardShape), None);
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label("Board Shape ⏵").click();
    h.run();
    h.get_by_label("Define Board Shape from Selected Objects")
        .click();
    h.run();
    h.run();
    let b1 = board(&h);
    // KB-0159: the closed shape matches the outline (exactly: both are on the file grid)
    let got = corners(b1.outline());
    assert_eq!(got, sorted(rect.to_vec()));
    let bb = b1.outline().bbox();
    assert!((bb.width() - mm(50.0)).abs() <= 254 && (bb.height() - mm(30.0)).abs() <= 254);
    assert_eq!(
        (depth(&mut h), label(&mut h)),
        (
            d0 + 1,
            "Define Board Shape from Selected Objects".to_string()
        )
    );
    assert_eq!(selection(&h), ids, "the outline tracks stay selected");
    assert_eq!(b1.tracks().len(), b0.tracks().len() + 4);
    assert!(messages(&h)
        .contains("Define Board Shape from Selected Objects: the board shape is the outline"));
    // saved → reopened equal
    let model = board(&h);
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "saved: {:?}",
        h.state().messages.iter().rev().take(3).collect::<Vec<_>>()
    );
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&back, &model),
        None
    );
    assert_eq!(corners(back.outline()), got);
    // two closed outlines: refused with the count, nothing changed
    let mut two: Vec<ObjectId> = add_chain(&mut h, Layer::Mechanical(1), &sq(), true);
    two.extend(add_chain(
        &mut h,
        Layer::Mechanical(1),
        &[p(200.0, 900.0), p(300.0, 900.0), p(300.0, 1000.0)],
        true,
    ));
    select(&mut h, &two);
    let d1 = depth(&mut h);
    h.state_mut()
        .convert_command(ConvertKind::BoardShape, false);
    h.run();
    assert_eq!(depth(&mut h), d1);
    assert!(
        messages(&h).contains("2 closed outlines are selected – the board shape is exactly one."),
        "{}",
        messages(&h)
    );
    let _ = std::fs::remove_dir_all(dir);
}
