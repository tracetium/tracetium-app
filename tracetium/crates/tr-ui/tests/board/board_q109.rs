//! Q-109 (Q-053 spec §12 E–G): Design › Board Shape › Move Board (the shape with everything on it), Modify Board
//! Shape (a new piece of border outside adds area, inside cuts the smaller piece off) and Create Primitives from
//! Board Shape (tracks / arcs along the outline and its cutouts, Route Tool Outline, Delete Existing). Each: one undo
//! step, saved → reopened equal.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
use tr_model::{Layer, ObjectId};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-q109-{tag}-{}-{:?}",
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

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    match h.state().project.as_ref().unwrap().boards.get(DOC) {
        Some(Ok(lb)) => lb.board().clone(),
        _ => panic!("board"),
    }
}

fn lb<'a>(h: &'a mut Harness<'static, TracetiumApp>) -> &'a mut tr_ui::project::LoadedBoard {
    match h.state_mut().project.as_mut().unwrap().boards.get_mut(DOC) {
        Some(Ok(lb)) => lb,
        _ => panic!("board"),
    }
}

fn label(h: &mut Harness<'static, TracetiumApp>) -> String {
    lb(h).ed.undo_label().unwrap_or_default().to_string()
}

fn save_and_compare(h: &mut Harness<'static, TracetiumApp>, dir: &std::path::Path) {
    let model = board(h);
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
}

fn area_mm2(c: &tr_model::Contour) -> f64 {
    c.signed_area().abs() / (mm(1.0) as f64).powi(2)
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

/// Move Board from the menu: the board shape and everything on it (components, free tracks, the pour WITH its copper)
/// move so the outline's lower-left corner lands on the click – one undo step "Move Board"; Esc cancels; undo puts
/// all back; saved → reopened equal.
#[test]
fn move_board_takes_everything_on_it() {
    let (mut h, dir) = harness("moveboard");
    let b0 = board(&h);
    let bb0 = b0.outline().bbox();
    // the tool from the menu, then Esc: nothing changes
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label("Board Shape ⏵").click();
    h.run();
    h.get_by_label("Move Board").click();
    h.run();
    assert_eq!(
        h.state().tool.as_ref().map(|t| t.name()),
        Some("Move Board")
    );
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(h.state().tool.is_none());
    assert_eq!(board(&h).outline(), b0.outline());
    // put it down 5 mm right and 3 mm up (the click is snapped to the grid: take a grid point)
    let target = Point::new(bb0.min.x + mm(5.08), bb0.min.y + mm(2.54));
    let depth = lb(&mut h).ed.undo_depth();
    let m = tr_ui::boardops::move_board(lb(&mut h), target).expect("moved");
    h.run();
    assert!(m.starts_with("Move Board: the board shape and"), "{m}");
    let b1 = board(&h);
    let d = target - bb0.min;
    assert_eq!(b1.outline().bbox().min, target);
    assert_eq!(
        (lb(&mut h).ed.undo_depth(), label(&mut h)),
        (depth + 1, "Move Board".to_string())
    );
    for c in b0.components().iter() {
        assert_eq!(
            b1.component(c.id).unwrap().position,
            c.position + d,
            "{}",
            c.designator
        );
    }
    for t in b0.tracks().iter().filter(|t| t.component.is_none()) {
        assert_eq!(b1.track(t.id).unwrap().start, t.start + d);
    }
    for p in b0.polygons().iter() {
        let q = b1.polygon(p.id).unwrap();
        assert_eq!(q.outline, p.outline.translated(d));
        // the copper moved with it – nothing was poured again
        assert_eq!(
            q.fill.as_ref().map(|f| f.len()),
            p.fill.as_ref().map(|f| f.len())
        );
        if let (Some(a), Some(b)) = (&p.fill, &q.fill) {
            assert_eq!(b[0].outer, a[0].outer.translated(d).cw());
        }
    }
    // undo: everything back
    lb(&mut h).ed.undo();
    h.run();
    let b2 = board(&h);
    assert_eq!(b2.outline(), b0.outline());
    assert_eq!(
        tr_io_refeda::pcbwrite::board_difference_by_value(&b2, &b0),
        None
    );
    lb(&mut h).ed.redo();
    h.run();
    save_and_compare(&mut h, &dir);
}

/// Modify Board Shape: a new border outside adds exactly the area between it and the old border, one inside cuts
/// the smaller piece off; partly inside / partly outside and ends off the border are refused with the reason and
/// change nothing; the tool takes its clicks from the canvas.
#[test]
fn modify_board_shape_adds_and_removes_area() {
    let (mut h, dir) = harness("modify");
    let bb = board(&h).outline().bbox();
    let a0 = area_mm2(board(&h).outline());
    let at = |dx: f64, dy: f64| Point::new(bb.min.x + mm(dx), bb.min.y + mm(dy));
    let w = tr_model::units::to_mm(bb.width());
    let reach = mil(5.0);
    // outward: a 5 × 10 mm bump on the right edge
    let depth = lb(&mut h).ed.undo_depth();
    let m = tr_ui::boardops::modify_board_shape(
        lb(&mut h),
        &[
            at(w, 10.0),
            at(w + 5.0, 10.0),
            at(w + 5.0, 20.0),
            at(w, 20.0),
        ],
        reach,
        true,
    )
    .expect("added");
    h.run();
    assert!(m.starts_with("Modify Board Shape: added 50.000 mm²"), "{m}");
    // the corners sit on the file grid (1e-4 mil): the area is exact to 1e-3 mm²
    assert!(
        (area_mm2(board(&h).outline()) - (a0 + 50.0)).abs() < 1e-3,
        "{a0} → {}",
        area_mm2(board(&h).outline())
    );
    assert_eq!(
        (lb(&mut h).ed.undo_depth(), label(&mut h)),
        (depth + 1, "Modify Board Shape".to_string())
    );
    // inward: a 10 × 5 mm notch from the bottom edge
    let m = tr_ui::boardops::modify_board_shape(
        lb(&mut h),
        &[at(10.0, 0.0), at(10.0, 5.0), at(20.0, 5.0), at(20.0, 0.0)],
        reach,
        true,
    )
    .expect("removed");
    h.run();
    assert!(
        m.starts_with("Modify Board Shape: removed 50.000 mm²"),
        "{m}"
    );
    assert!((area_mm2(board(&h).outline()) - a0).abs() < 1e-3);
    // refusals change nothing
    let before = board(&h).outline().clone();
    let e = tr_ui::boardops::modify_board_shape(
        lb(&mut h),
        &[at(30.0, 0.0), at(30.0, 5.0), at(35.0, -5.0), at(36.0, 0.0)],
        reach,
        true,
    )
    .unwrap_err();
    assert!(e.contains("partly inside and partly outside"), "{e}");
    let e = tr_ui::boardops::modify_board_shape(
        lb(&mut h),
        &[at(30.0, 3.0), at(30.0, 5.0), at(31.0, 0.0)],
        reach,
        true,
    )
    .unwrap_err();
    assert!(e.contains("start and end on the board border"), "{e}");
    assert_eq!(board(&h).outline(), &before);
    // the tool: a first click off the border is refused, then border – corner – border applies
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label("Board Shape ⏵").click();
    h.run();
    h.get_by_label("Modify Board Shape").click();
    h.run();
    assert_eq!(
        h.state().tool.as_ref().map(|t| t.name()),
        Some("Modify Board Shape")
    );
    click(&mut h, at(15.0, 15.0));
    assert!(h
        .state()
        .messages
        .last()
        .is_some_and(|m| m.contains("start on the board border")));
    let a1 = area_mm2(board(&h).outline());
    // a notch from the top edge, all clicks on the canvas
    let top = tr_model::units::to_mm(bb.height());
    click(&mut h, at(10.16, top));
    click(&mut h, at(10.16, top - 5.08));
    click(&mut h, at(20.32, top - 5.08));
    click(&mut h, at(20.32, top));
    assert!(
        h.state().tool.is_none(),
        "the last click on the border finishes: {:?}",
        h.state().messages.last()
    );
    let a2 = area_mm2(board(&h).outline());
    // the clicks are snapped to the board's snap grid: about 5 × 10 mm cut off
    assert!((45.0..58.0).contains(&(a1 - a2)), "{a1} → {a2}");
    save_and_compare(&mut h, &dir);
}

/// Create Primitives from Board Shape: a track per edge on the chosen layer; Route Tool Outline gives the path of
/// a round tool (straight edges moved out by half the width, a quarter arc at each corner); Delete Existing removes
/// the earlier net-less lines of the layer in the same step; the window makes them with OK.
#[test]
fn primitives_from_board_shape() {
    let (mut h, dir) = harness("prims");
    let b0 = board(&h);
    let n_edges = b0.outline().len();
    let opts = tr_ui::boardops::PrimOpts {
        width: mil(10.0),
        layer: Layer::Mechanical(1),
        include_cutouts: true,
        route_tool_outline: false,
        delete_existing: false,
    };
    let on = |b: &tr_model::Board| {
        (
            b.tracks()
                .iter()
                .filter(|t| t.layer == Layer::Mechanical(1))
                .count(),
            b.arcs()
                .iter()
                .filter(|a| a.layer == Layer::Mechanical(1))
                .count(),
        )
    };
    let (t0, a0) = on(&b0);
    let m = tr_ui::boardops::primitives_from_shape(lb(&mut h), opts).unwrap();
    h.run();
    assert!(m.starts_with("Create Primitives from Board Shape:"), "{m}");
    let b1 = board(&h);
    assert_eq!(on(&b1), (t0 + n_edges, a0));
    assert_eq!(label(&mut h), "Create Primitives from Board Shape");
    // every new track lies on an outline edge (centre line = the edge)
    for t in b1
        .tracks()
        .iter()
        .filter(|t| t.layer == Layer::Mechanical(1) && b0.track(t.id).is_none())
    {
        assert!(
            b0.outline().vertices.iter().any(|v| v.p == t.start),
            "{t:?}"
        );
        assert_eq!(t.width, mil(10.0));
    }
    // Route Tool Outline + Delete Existing: the old ones go, four arcs about the corners come
    let opts = tr_ui::boardops::PrimOpts {
        route_tool_outline: true,
        delete_existing: true,
        ..opts
    };
    tr_ui::boardops::primitives_from_shape(lb(&mut h), opts).unwrap();
    h.run();
    let b2 = board(&h);
    let (t2, a2) = on(&b2);
    assert_eq!(
        a2,
        b0.outline().len(),
        "a quarter arc at every corner of the rectangle"
    );
    assert_eq!(t2, b0.outline().len());
    let bb = b0.outline().bbox();
    for a in b2.arcs().iter().filter(|a| a.layer == Layer::Mechanical(1)) {
        // centre and radius on the file grid (1e-4 mil steps)
        assert!((a.radius - mil(5.0)).abs() <= 300, "{a:?}");
        assert!(
            b0.outline()
                .vertices
                .iter()
                .any(|v| (v.p - a.center).len() <= 300.0),
            "{a:?}"
        );
    }
    for t in b2
        .tracks()
        .iter()
        .filter(|t| t.layer == Layer::Mechanical(1))
    {
        let outside = t.start.x < bb.min.x
            || t.start.x > bb.max.x
            || t.start.y < bb.min.y
            || t.start.y > bb.max.y;
        assert!(outside, "half the width outside the board: {t:?}");
    }
    // the window
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label("Board Shape ⏵").click();
    h.run();
    h.get_by_label("Create Primitives from Board Shape…")
        .click();
    h.run();
    assert!(h.state().prims_dialog.is_some());
    h.get_by_label("OK").click();
    h.run();
    h.run();
    assert!(h.state().prims_dialog.is_none());
    let (t3, _) = on(&board(&h));
    assert_eq!(t3, t2 + n_edges);
    let _ = ObjectId(0);
    save_and_compare(&mut h, &dir);
}

/// Cavity kind (Q-109 I): a polygon cutout re-kinded to Cavity keeps the pour away by the clearance rule (Q-520,
/// measured: as a region without a net) in the same undo step, moved it takes the gap along, deleted it gives the
/// copper back; it carries a Cavity Height, keeps no net; File › Save stores it (Q-143: `KIND=4` +
/// `CAVITYHEIGHT`, RefEDA measured) and the reopened file equals the model.
#[test]
fn a_cavity_keeps_the_pour_away_and_is_saved() {
    /// The clearance rule of the sample board (mil).
    const GAP: f64 = 10.0;
    let (mut h, dir) = harness("cavity");
    let pour = board(&h)
        .polygons()
        .iter()
        .next()
        .expect("the sample's pour")
        .id;
    let layer = board(&h).polygon(pour).unwrap().layer;
    // pour it whole first (its stored fill is a small piece)
    lb(&mut h).ed.edit_with("Repour", move |b| {
        tr_ui::pour_edit::repour_in(b, &[pour]);
    });
    h.run();
    let bb = board(&h).polygon(pour).unwrap().outline.bbox();
    let c = Point::new((bb.min.x + bb.max.x) / 2, (bb.min.y + bb.max.y) / 2);
    let sq = tr_ui::pour_edit::region_ring(&tr_model::Contour::from_points([
        c + Point::new(-mm(2.0), -mm(2.0)),
        c + Point::new(mm(2.0), -mm(2.0)),
        c + Point::new(mm(2.0), mm(2.0)),
        c + Point::new(-mm(2.0), mm(2.0)),
    ]));
    let rid = lb(&mut h).ed.edit_with("Cutout", move |b| {
        b.add_region(
            layer,
            tr_model::Shape::new(sq),
            tr_model::RegionKind::PolygonCutout,
            None,
        )
    });
    h.run();
    h.run();
    let copper_at = |b: &tr_model::Board, q: Point| {
        b.polygon(pour).unwrap().fill.iter().flatten().any(|s| {
            tr_ui::pour_edit::inside(&s.outer, q)
                && !s.holes.iter().any(|x| tr_ui::pour_edit::inside(x, q))
        })
    };
    assert!(!copper_at(&board(&h), c), "the cutout cuts the pour");
    let depth = lb(&mut h).ed.undo_depth();
    lb(&mut h).ed.edit_with("Change Region Kind", move |b| {
        if let Some(x) = b.region_mut(rid) {
            tr_ui::pour_edit::set_region_kind(x, tr_model::RegionKind::Cavity, None);
            x.cavity_height = mil(12.5);
        }
    });
    h.run();
    h.run();
    let b = board(&h);
    let r = b.region(rid).unwrap();
    assert_eq!(
        (r.kind, r.net, r.cavity_height),
        (tr_model::RegionKind::Cavity, None, mil(12.5))
    );
    let beside = |mils: f64| c + Point::new(mm(2.0) + mil(mils), 0);
    assert!(!copper_at(&b, c), "no copper in the cavity");
    assert!(!copper_at(&b, beside(GAP - 0.5)), "nor within the rule");
    assert!(copper_at(&b, beside(GAP + 1.0)), "copper beyond it");
    assert_eq!(
        lb(&mut h).ed.undo_depth(),
        depth + 1,
        "one step with its repour"
    );
    // moved and deleted, each one step with its repour; Undo brings the copper back as it was
    let fill = b.polygon(pour).unwrap().fill.clone();
    for (what, by) in [("Move", Some(Point::new(mm(5.0), 0))), ("Delete", None)] {
        lb(&mut h).ed.edit_with(what, move |b| match by {
            Some(d) => b.translate(rid, d),
            None => b.remove(rid).is_some(),
        });
        h.run();
        h.run();
        assert!(copper_at(&board(&h), c), "{what}: copper where it was");
        if let Some(d) = by {
            let near = c + d + Point::new(mm(2.0) + mil(GAP - 0.5), 0);
            assert!(!copper_at(&board(&h), near), "the gap goes along");
        }
        assert_eq!(lb(&mut h).ed.undo_depth(), depth + 2, "{what}: one step");
        assert!(lb(&mut h).ed.undo());
        h.run();
        assert_eq!(board(&h).polygon(pour).unwrap().fill, fill, "{what}");
    }
    save_and_compare(&mut h, &dir);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let cav: Vec<_> = back
        .regions()
        .iter()
        .filter(|r| r.kind == tr_model::RegionKind::Cavity)
        .map(|r| r.cavity_height)
        .collect();
    assert_eq!(cav, vec![mil(12.5)], "one Cavity of 12.5 mil read back");
}

/// Define Board Shape from 3D Body (Q-109 H): a click inside a 3D body makes its outline (the projection stored with
/// the body) the board shape – one undo step; a click beside every body changes nothing and says why.
#[test]
fn board_shape_from_a_3d_body() {
    let (mut h, _dir) = harness("from3d");
    let bb = board(&h).outline().bbox();
    let o = bb.min;
    let outline = tr_model::Contour::from_points([
        o + Point::new(mm(2.0), mm(3.0)),
        o + Point::new(mm(32.0), mm(3.0)),
        o + Point::new(mm(32.0), mm(23.0)),
        o + Point::new(mm(2.0), mm(23.0)),
    ]);
    let ol = outline.clone();
    lb(&mut h).ed.edit_with("Body", move |b| {
        let id = b.add_body(
            None,
            Layer::Mechanical(1),
            tr_model::Side::Top,
            tr_model::BodyModel::Extruded,
            ol.vertices[0].p,
            [0.0; 3],
            0,
        );
        if let Some(x) = b.body_mut(id) {
            x.outline = ol.clone();
            x.overall = mm(1.6);
        }
    });
    h.run();
    // beside every body: refused
    let e = tr_ui::boardops::shape_from_body(lb(&mut h), o + Point::new(mm(39.0), mm(29.0)), true)
        .unwrap_err();
    assert!(e.contains("click inside a 3D body"), "{e}");
    // the tool from the menu, a click inside the body
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label("Board Shape ⏵").click();
    h.run();
    h.get_by_label("Define Board Shape from 3D Body").click();
    h.run();
    assert_eq!(
        h.state().tool.as_ref().map(|t| t.name()),
        Some("Define Board Shape from 3D Body")
    );
    let depth = lb(&mut h).ed.undo_depth();
    click(&mut h, o + Point::new(mm(15.0), mm(12.0)));
    assert!(h.state().tool.is_none());
    let nb = board(&h).outline().bbox();
    let near = |a: Point, b: Point| (a - b).len() <= 600.0;
    assert!(
        near(nb.min, outline.bbox().min) && near(nb.max, outline.bbox().max),
        "{nb:?}"
    );
    assert_eq!(
        (lb(&mut h).ed.undo_depth(), label(&mut h)),
        (depth + 1, "Define Board Shape from 3D Body".to_string())
    );
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.contains("the board is the outline of the 3D body")));
}

fn key_mod(h: &mut Harness<'static, TracetiumApp>, m: egui::Modifiers, k: egui::Key) {
    h.key_press_modifiers(m, k);
    h.run();
}

/// Q-126: Modify Board Shape places its corners with the outline editor – Shift+Space steps the corner mode (45° →
/// 45° with arc → 90° → 90° with arc), Space flips the legs; a notch drawn in 90° with arc gets a tangent arc of
/// the default radius (100 mil) in its bend: the outline keeps the arc edge, the area removed is the notch less
/// the rounded corner, one undo step, saved → reopened equal.
#[test]
fn modify_board_shape_with_corner_modes() {
    let (mut h, dir) = harness("modifyarc");
    let bb = board(&h).outline().bbox();
    let at = |dx: f64, dy: f64| Point::new(bb.min.x + mm(dx), bb.min.y + mm(dy));
    let top = tr_model::units::to_mm(bb.height());
    let a0 = area_mm2(board(&h).outline());
    let depth = lb(&mut h).ed.undo_depth();
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label("Board Shape ⏵").click();
    h.run();
    h.get_by_label("Modify Board Shape").click();
    h.run();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    h.hover_at(view.to_screen(at(15.0, top - 2.0)));
    h.run();
    for _ in 0..3 {
        key_mod(&mut h, egui::Modifiers::SHIFT, egui::Key::Space);
    }
    let mode = |h: &Harness<'static, TracetiumApp>| match h.state().tool.as_ref() {
        Some(tr_ui::Tool::BoardModifyShape(op)) => Some((op.mode, op.flip)),
        _ => None,
    };
    assert_eq!(
        mode(&h),
        Some((tr_ui::outline_edit::CornerMode::Deg90Arc, false))
    );
    // start on the top edge, Space: the vertical leg first, the corner at the inner point, end on the edge above it
    click(&mut h, at(10.16, top));
    key_mod(&mut h, egui::Modifiers::NONE, egui::Key::Space);
    assert_eq!(
        mode(&h),
        Some((tr_ui::outline_edit::CornerMode::Deg90Arc, true))
    );
    click(&mut h, at(20.32, top - 5.08));
    click(&mut h, at(20.32, top));
    assert!(
        h.state().tool.is_none(),
        "the click on the border finishes: {:?}",
        h.state().messages.last()
    );
    let o = board(&h).outline().clone();
    assert!(o.has_arcs(), "the bend is an arc edge: {o:?}");
    // the clicks snap to the snap grid: the notch is measured on the new outline's vertices below the top edge
    // (the tangent points of the arc and the inner corner)
    let low: Vec<Point> = o
        .vertices
        .iter()
        .map(|v| v.p)
        .filter(|p| p.y < bb.max.y - mm(0.001) && p.y > bb.max.y - mm(6.0))
        .collect();
    let (x0, x1) = (
        low.iter().map(|p| p.x).min().unwrap(),
        low.iter().map(|p| p.x).max().unwrap(),
    );
    let y0 = low.iter().map(|p| p.y).min().unwrap();
    let (nw, nh) = (
        tr_model::units::to_mm(x1 - x0),
        tr_model::units::to_mm(bb.max.y - y0),
    );
    assert!(
        (nw - 10.16).abs() < 0.2 && (nh - 5.08).abs() < 0.2,
        "{nw} × {nh}"
    );
    let r = 2.54_f64;
    let want = nw * nh - r * r * (1.0 - std::f64::consts::FRAC_PI_4);
    let got = a0 - area_mm2(&o);
    assert!((got - want).abs() < 0.01, "removed {got} mm², want {want}");
    assert_eq!(
        (lb(&mut h).ed.undo_depth(), label(&mut h)),
        (depth + 1, "Modify Board Shape".to_string())
    );
    save_and_compare(&mut h, &dir);
}

/// Q-126: the same arc chain drawn in either direction gives the same outline area (the reversed chain carries its
/// arcs on the other end with the other turn), outward and inward.
#[test]
fn modified_shape_arc_chain_both_directions() {
    let (h, _dir) = harness("modifyarc2");
    let b = board(&h);
    let bb = b.outline().bbox();
    let at = |dx: f64, dy: f64| Point::new(bb.min.x + mm(dx), bb.min.y + mm(dy));
    let w = tr_model::units::to_mm(bb.width());
    let reach = mil(5.0);
    let a0 = area_mm2(b.outline());
    for (sign, cuts) in [(1.0, false), (-1.0, true)] {
        let mut op = tr_ui::outline_edit::OutlinePlace::default();
        op.mode = tr_ui::outline_edit::CornerMode::Deg90Arc;
        op.click(at(w, 10.0));
        op.flip = false;
        op.click(at(w + sign * 5.0, 20.0));
        op.flip = true;
        op.click(at(w, 30.0));
        let fwd = tr_ui::boardops::modified_shape_v(&b, &op.corners, reach).expect("forward");
        // the same border drawn from the other end
        let mut back = tr_ui::outline_edit::OutlinePlace::default();
        back.mode = tr_ui::outline_edit::CornerMode::Deg90Arc;
        back.click(at(w, 30.0));
        back.flip = false;
        back.click(at(w + sign * 5.0, 20.0));
        back.flip = true;
        back.click(at(w, 10.0));
        let rev = tr_ui::boardops::modified_shape_v(&b, &back.corners, reach).expect("back");
        assert!(fwd.has_arcs() && rev.has_arcs());
        let (af, ar) = (area_mm2(&fwd), area_mm2(&rev));
        assert!((af - ar).abs() < 1e-3, "{af} vs {ar}");
        // two rounded 90° corners: 5 × 20 mm less two corner pieces
        let r = 2.54_f64;
        let piece = 5.0 * 20.0 - 2.0 * r * r * (1.0 - std::f64::consts::FRAC_PI_4);
        let d = if cuts { a0 - af } else { af - a0 };
        assert!((d - piece).abs() < 0.05, "{d} vs {piece}");
    }
}
