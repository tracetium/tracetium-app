//! A board or an object farther from the origin than the polygon engine reaches (1.07 m): no command crashes, the pours
//! that cannot be computed keep their copper and are named, the others are poured as always.
use tr_model::units::mm;
use tr_model::*;
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn app(tag: &str, f: impl FnOnce(&mut BoardBuilder)) -> TracetiumApp {
    let dir = std::env::temp_dir().join(format!("tr-ui-far-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut a = TracetiumApp::new();
    a.open_project(&prj).unwrap();
    a.open_document(DOC);
    let p = a.project.as_mut().unwrap();
    p.load_board(DOC).as_ref().unwrap();
    p.board_editor(DOC).unwrap().edit_with("setup", f);
    a
}

fn show(a: TracetiumApp) -> egui_kittest::Harness<'static, TracetiumApp> {
    let mut h = egui_kittest::Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), a);
    h.run_steps(5);
    h
}

fn board(a: &TracetiumApp) -> &Board {
    let p = a.project.as_ref().unwrap();
    p.boards[DOC].as_ref().unwrap().board()
}

fn square(x: f64, side: f64) -> Contour {
    let at = |x, y| Point::new(mm(x), mm(y));
    Contour::rect(Rect::new(at(x, 0.0), at(x + side, side)))
}

/// A board shape out of range with a rule that keeps pours from its edge: without one a pour does not look at it.
fn far_shape(b: &mut BoardBuilder) {
    b.outline(square(0.0, 1500.0));
    let gap = RuleKind::BoardOutlineClearance { gap: mm(0.25) };
    b.add_rule("Edge", 1, Scope::All, Scope::All, gap);
}

fn pour(b: &mut BoardBuilder, name: &str, x: f64) -> PolygonId {
    let net = b.board().nets().iter().next().map(|n| n.id);
    let set = PourSettings {
        remove_dead_copper: false,
        ..Default::default()
    };
    b.add_polygon(name, Layer::Copper(0), square(x, 10.0), net, set)
}

fn track(b: &mut BoardBuilder, from: (f64, f64), to: (f64, f64)) {
    let at = |(x, y)| Point::new(mm(x), mm(y));
    b.add_track(Layer::Copper(0), at(from), at(to), mm(0.2), None);
}

fn fill_of(a: &TracetiumApp, name: &str) -> Option<Vec<Shape>> {
    let mut all = board(a).polygons().iter();
    all.find(|p| p.name == name).unwrap().fill.clone()
}

#[test]
fn a_far_pour_is_named_and_the_others_are_poured_as_without_it() {
    let outline = |b: &mut BoardBuilder| {
        b.outline(square(-5.0, 60.0));
    };
    let mut sound = app("sound", |b| {
        outline(b);
        pour(b, "NEAR", 0.0);
    });
    sound.repour_all(DOC);
    let want = fill_of(&sound, "NEAR");
    assert!(want.is_some());
    assert!(!sound.messages[0].contains("[Warning]"));

    let mut a = app("pour", |b| {
        outline(b);
        pour(b, "NEAR", 0.0);
        let far = pour(b, "FAR", 1500.0);
        b.polygon_mut(far).unwrap().fill = Some(vec![Shape::new(square(1500.0, 10.0))]);
    });
    a.repour_all(DOC);
    assert_eq!(fill_of(&a, "NEAR"), want);
    let old = Some(vec![Shape::new(square(1500.0, 10.0))]);
    assert_eq!(fill_of(&a, "FAR"), old, "the old copper stays");
    let line = a.messages.last().unwrap();
    assert!(line.starts_with("[Warning] Repour All"), "{line}");
    let why = "FAR (its outline reaches farther than 1.07 m from the origin)";
    assert!(line.contains(why), "{line}");
    assert!(!line.contains("NEAR"), "{line}");
    let far = board(&a).polygons().iter().find(|p| p.name == "FAR");
    let far = far.unwrap().id;
    assert_eq!(a.modified_polygons(DOC), [far], "it waits");
    a.repour_modified(DOC);
    let line = a.messages.last().unwrap();
    assert!(
        line.starts_with("[Warning] Repour Modified") && line.contains(why),
        "{line}"
    );
}

#[test]
fn a_track_that_leaves_the_range_stops_only_the_pours_it_touches() {
    let mut a = app("track", |b| {
        b.outline(square(-5.0, 60.0));
        pour(b, "CROSSED", 0.0);
        pour(b, "BESIDE", 30.0);
        track(b, (5.0, 5.0), (5.0, -3000.0));
    });
    a.repour_all(DOC);
    let line = a.messages.last().unwrap();
    assert!(line.contains("CROSSED (a track in or beside it"), "{line}");
    assert!(!line.contains("BESIDE"), "{line}");
    assert!(fill_of(&a, "CROSSED").is_none());
    assert!(fill_of(&a, "BESIDE").is_some());
}

#[test]
fn the_copper_of_a_pour_that_is_left_is_an_obstacle_whatever_the_order() {
    for kept_first in [true, false] {
        let mut a = app(&format!("order-{kept_first}"), |b| {
            b.outline(square(-5.0, 60.0));
            let (kept, other) = (pour(b, "KEPT", 0.0), pour(b, "OTHER", 5.0));
            let sig = b.net("OTHER_NET");
            b.polygon_mut(other).unwrap().net = Some(sig);
            b.polygon_mut(kept).unwrap().fill = Some(vec![Shape::new(square(0.0, 10.0))]);
            b.polygon_mut(kept).unwrap().settings.priority = u32::from(!kept_first);
            b.polygon_mut(other).unwrap().settings.priority = u32::from(kept_first);
            // beside the kept pour, too far from the other one
            track(b, (-0.5, 5.0), (-0.5, -3000.0));
        });
        a.repour_all(DOC);
        let line = a.messages.last().unwrap();
        assert!(
            line.contains("KEPT (a track") && !line.contains("OTHER ("),
            "{line}"
        );
        let fill = fill_of(&a, "OTHER").unwrap();
        let left = fill.iter().map(|s| s.outer.bbox().min.x).min().unwrap();
        assert!(left > mm(10.0), "kept first {kept_first}: {left}");
    }
}

#[test]
fn an_edit_that_moves_the_board_shape_away_says_so_once() {
    let mut h = show(app("shape", |b| {
        pour(b, "NEAR", 0.0);
        far_shape(b);
    }));
    let told = |a: &TracetiumApp| {
        let of = |m: &&String| m.contains("cannot be poured");
        a.messages.iter().filter(of).cloned().collect::<Vec<_>>()
    };
    let first = told(h.state());
    assert_eq!(first.len(), 1, "{:?}", h.state().messages);
    assert!(
        first[0].contains("NEAR (the board shape reaches"),
        "{first:?}"
    );
    let ed = h.state_mut().project.as_mut().unwrap();
    let ed = ed.board_editor(DOC).unwrap();
    ed.edit_with("more", |b| track(b, (1.0, 1.0), (2.0, 1.0)));
    h.run_steps(5);
    assert_eq!(told(h.state()), first);
}

/// Four copper layers, the second one a plane.
fn with_plane(b: &mut BoardBuilder) {
    let net = b.board().nets().iter().next().unwrap().name.clone();
    let mut s = Board::builder(4, mm(1.6)).board().stackup().clone();
    for e in &mut s.entries {
        if let StackEntry::Copper {
            index: 1,
            kind,
            plane_net,
            ..
        } = e
        {
            (*kind, *plane_net) = (CopperKind::Plane, Some(net.clone()));
        }
    }
    b.stackup(s);
}

#[test]
fn a_board_with_planes_opens_and_says_what_its_connections_do_not_know() {
    let note = |a: &TracetiumApp| {
        let of = |m: &&String| m.contains("Connection lines of");
        a.messages.iter().find(of).cloned()
    };
    let sound = show(app("plane-sound", with_plane));
    assert_eq!(note(sound.state()), None);

    let mut h = show(app("plane-shape", |b| {
        with_plane(b);
        far_shape(b);
    }));
    let text = note(h.state()).unwrap();
    assert!(text.contains("the board shape reaches farther"), "{text}");
    // back in range: the lines are as on the sound board
    let p = h.state_mut().project.as_mut().unwrap();
    let lines = |a: &mut TracetiumApp| a.connections_now(DOC).unwrap().total();
    p.board_editor(DOC).unwrap().undo();
    let ed = p.board_editor(DOC).unwrap();
    ed.edit_with("planes", with_plane);
    h.run_steps(5);
    let mut sound = sound;
    assert_eq!(lines(h.state_mut()), lines(sound.state_mut()));

    // an object put far away while the board is open
    let mut h = show(app("plane-track", with_plane));
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(DOC).unwrap();
    ed.edit_with("far", |b| track(b, (1.0, 1.0), (3000.0, 1.0)));
    h.run_steps(5);
    let text = note(h.state()).unwrap();
    assert!(text.contains("1 object(s) that reach farther"), "{text}");
}

#[test]
fn commands_on_a_board_with_planes_and_a_far_shape_do_not_crash() {
    let mut a = app("plane-commands", |b| {
        with_plane(b);
        pour(b, "NEAR", 0.0);
        far_shape(b);
    });
    a.repour_all(DOC);
    let line = a.messages.last().unwrap();
    assert!(line.contains("NEAR (the board shape reaches"), "{line}");
    a.repour_modified(DOC);
    let line = a.messages.last().unwrap();
    assert!(line.contains("NEAR (the board shape reaches"), "{line}");
    use tr_ui::via_stitching::plan;
    let o = plan::Options {
        net: board(&a).nets().iter().next().unwrap().id,
        layers: [0, 3].into(),
        pitch: mm(2.0),
        offset_rows: false,
        diameter: mm(0.6),
        hole: mm(0.3),
        inside: None,
    };
    let why = plan::plan(board(&a), &o, &false.into()).unwrap_err();
    assert!(why.contains("plane layers is not computed"), "{why}");
    a.design_rule_check(DOC);
    use tr_ui::OutputKind as K;
    for kind in [K::Gerber, K::Odb, K::Ipc2581, K::Dxf, K::DocPdf, K::Step] {
        assert!(!a.generate_outputs(DOC, kind).is_empty(), "{kind:?}");
    }
}

#[test]
fn the_polygon_actions_refuse_a_far_pour_and_name_it() {
    use tr_ui::polyops;
    let mut ids = Vec::new();
    let mut a = app("actions", |b| {
        ids = vec![pour(b, "ONE", 1500.0), pour(b, "TWO", 1505.0)];
    });
    let lb = a.project.as_mut().unwrap().boards.get_mut(DOC).unwrap();
    let lb = lb.as_mut().unwrap();
    let steps = lb.ed.edit_count();
    let why = polyops::combine(lb, &ids, true).unwrap_err();
    assert!(why.starts_with("ONE, TWO reaches farther than"), "{why}");
    let why = polyops::subtract(lb, ids[0], ids[1], true).unwrap_err();
    assert!(why.contains("reaches farther than"), "{why}");
    let at = |x, y| Point::new(mm(x), mm(y));
    let path = [at(1503.0, -5.0), at(1503.0, 15.0)];
    let layer = Layer::Copper(0);
    assert!(polyops::slice_hits(lb.board(), layer, &path, mm(0.3)).is_empty());
    let why = polyops::slice_miss(lb.board(), layer, &path, mm(0.3));
    assert!(why.contains("the line reaches farther than"), "{why}");
    let path = [at(3.0, -5.0), at(3.0, 15.0)];
    let why = polyops::slice_miss(lb.board(), layer, &path, mm(0.3));
    assert!(why.contains("Not looked at: ONE, TWO"), "{why}");
    assert_eq!(lb.ed.edit_count(), steps, "nothing changed");
}

#[test]
fn the_board_shape_and_outer_edge_commands_refuse_what_is_too_far() {
    use tr_ui::{boardops, convert};
    let mut far = Vec::new();
    let mut a = app("shapeops", |b| {
        b.outline(square(1500.0, 50.0));
        track(b, (1500.0, 0.0), (1510.0, 0.0));
        far = vec![b.board().tracks().iter().last().unwrap().id.into()];
    });
    let lb = a.project.as_mut().unwrap().boards.get_mut(DOC).unwrap();
    let lb = lb.as_mut().unwrap();
    let mut o = boardops::PrimOpts {
        width: mm(0.2),
        layer: Layer::Mechanical(1),
        include_cutouts: true,
        route_tool_outline: true,
        delete_existing: false,
    };
    let why = boardops::primitives_from_shape(lb, o).unwrap_err();
    assert!(why.contains("the board shape reaches farther"), "{why}");
    // the centre lines need no polygon engine
    o.route_tool_outline = false;
    boardops::primitives_from_shape(lb, o).unwrap();
    let kind = convert::ConvertKind::Polygon;
    let got = convert::run(lb, kind, &far, Layer::Copper(0), true, true);
    let convert::Outcome::Refused(why) = got else {
        panic!("not refused");
    };
    assert!(why.contains("reach farther than 1.07 m"), "{why}");
}

#[test]
fn saving_a_poured_hatched_pour_on_a_far_board_shape_refuses_with_the_reason() {
    for (tag, fill) in [
        (
            "save-hatched",
            PourFill::Hatched {
                track_width: mm(0.3),
                grid: mm(1.0),
                hatch_45: false,
                lines: Default::default(),
            },
        ),
        ("save-outline", PourFill::None),
    ] {
        let a = app(tag, |b| {
            let id = pour(b, "NEAR", 0.0);
            let p = b.polygon_mut(id).unwrap();
            p.settings.fill = fill;
            p.fill = Some(vec![Shape::new(square(1.0, 8.0))]);
            far_shape(b);
        });
        let why = tr_ui::polyops::file_form(board(&a)).unwrap_err();
        assert!(why.contains("NEAR"), "{why}");
        assert!(why.contains("reaches farther than"), "{why}");
    }
}

#[test]
fn a_flat_keepout_arc_on_the_board_is_not_taken_for_a_far_object() {
    let a = app("flat-keepout-arc", |b| {
        pour(b, "NEAR", 0.0);
        let geom = KeepoutGeom::Arc {
            center: Point::new(mm(-2000.0), mm(10.0)),
            radius: mm(2005.0),
            start_angle: -0.2,
            end_angle: 0.2,
            width: mm(0.2),
        };
        b.add_keepout(LayerSet::AllCopper, geom, Default::default());
    });
    let p = tr_geom::reach::pourable(board(&a));
    assert!(p.left.is_empty(), "{:?}", p.left);
    assert_eq!(p.board.keepouts().iter().count(), 1);
}

#[test]
fn a_far_board_shape_leaves_the_far_objects_out_of_the_plane_board() {
    let a = app("plane-board-far", |b| {
        with_plane(b);
        far_shape(b);
        track(b, (1400.0, 1.0), (1450.0, 1.0));
    });
    let (near, what) = tr_geom::reach::plane_board(board(&a));
    assert!(what.unwrap().contains("the board shape reaches farther"));
    let far = |t: &&Track| t.start.x > mm(1100.0);
    assert_eq!(near.tracks().iter().filter(far).count(), 0);
}

fn hatched() -> PourFill {
    PourFill::Hatched {
        track_width: mm(0.3),
        grid: mm(1.0),
        hatch_45: false,
        lines: Default::default(),
    }
}

#[test]
fn saving_a_pour_with_a_far_copper_hole_refuses_with_the_reason() {
    let a = app("save-far-hole", |b| {
        let id = pour(b, "NEAR", 0.0);
        let p = b.polygon_mut(id).unwrap();
        p.settings.fill = hatched();
        let mut copper = Shape::new(square(1.0, 8.0));
        copper.holes.push(square(1500.0, 1.0));
        p.fill = Some(vec![copper]);
    });
    let b = board(&a);
    let form = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        tr_ui::polyops::file_form(b)
    }));
    let why = form.expect("no panic on a far copper hole").unwrap_err();
    assert!(
        why.contains("NEAR") && why.contains("reaches farther than"),
        "{why}"
    );
}

#[test]
fn a_refused_save_copy_as_leaves_no_file_at_the_destination() {
    let mut a = app("copy-as-refused", |b| {
        let id = pour(b, "NEAR", 0.0);
        let p = b.polygon_mut(id).unwrap();
        p.settings.fill = hatched();
        p.fill = Some(vec![Shape::new(square(1.0, 8.0))]);
        far_shape(b);
    });
    let p = a.project.as_mut().unwrap();
    let source = p.resolve(DOC);
    let before = std::fs::read(&source).unwrap();
    let target = source.with_file_name("Refused.PcbDoc");
    let why = p.save_copy_as(DOC, &target).unwrap_err();
    assert!(why.contains("reaches farther than"), "{why}");
    assert!(
        !target.exists(),
        "a refused Save Copy As left a file at the destination"
    );
    assert_eq!(std::fs::read(&source).unwrap(), before);
    // the retry with the same destination is not blocked by a leftover file
    let again = p.save_copy_as(DOC, &target).unwrap_err();
    assert!(!again.contains("exists"), "{again}");
}

/// Puts one object on the board, from inside the pour to 1.5 m away.
type FarObject = (&'static str, fn(&mut BoardBuilder));

const FAR_OBJECTS: [FarObject; 10] = [
    ("track", |b| track(b, (10.3, 5.0), (10.3, -1500.0))),
    ("via", |b| {
        b.add_via(Point::new(mm(5.0), mm(-1500.0)), mm(3100.0), mm(1.0), None);
    }),
    ("fill", |b| {
        let far = far_strip().bbox();
        b.add_fill(Layer::Copper(0), far.min, far.max, 0.0, None);
    }),
    ("copper region", |b| {
        far_region(b, Layer::Copper(0), RegionKind::Copper)
    }),
    ("polygon cut-out", |b| {
        far_region(b, Layer::Copper(0), RegionKind::PolygonCutout)
    }),
    ("board cut-out region", |b| {
        far_region(b, Layer::MultiLayer, RegionKind::BoardCutout)
    }),
    ("board cut-out", |b| {
        b.add_cutout(far_strip());
    }),
    ("keep-out area", |b| {
        let geom = KeepoutGeom::Area(Shape::new(far_strip()));
        b.add_keepout(LayerSet::AllCopper, geom, Default::default());
    }),
    ("keep-out track", |b| {
        let geom = KeepoutGeom::Track {
            start: Point::new(mm(5.0), mm(5.0)),
            end: Point::new(mm(5.0), mm(-1500.0)),
            width: mm(0.2),
        };
        b.add_keepout(LayerSet::AllCopper, geom, Default::default());
    }),
    ("track on the keep-out layer", |b| {
        let at = |y| Point::new(mm(5.0), mm(y));
        b.add_track(Layer::KeepOut, at(5.0), at(-1500.0), mm(0.2), None);
    }),
];

/// Over the left part of the pour and far below it.
fn far_strip() -> Contour {
    let at = |x, y| Point::new(mm(x), mm(y));
    Contour::rect(Rect::new(at(-1.0, -1500.0), at(3.0, 11.0)))
}

fn far_region(b: &mut BoardBuilder, layer: Layer, kind: RegionKind) {
    b.add_region(layer, Shape::new(far_strip()), kind, None);
}

/// The ends of the tracks a poured pour is saved as.
fn saved_tracks(b: &Board) -> Vec<(Point, Point, Coord)> {
    let of_pour = b.tracks().iter().filter(|t| t.pour.is_some());
    of_pour.map(|t| (t.start, t.end, t.width)).collect()
}

#[test]
fn a_far_object_beside_a_hatched_pour_does_not_keep_the_board_from_being_saved() {
    // lengths on the grid of the file, so that the board can be written
    let hatched = PourFill::Hatched {
        track_width: units::mil(12.0),
        grid: units::mil(40.0),
        hatch_45: false,
        lines: Default::default(),
    };
    for (tag, fill) in [("far-hatched", hatched), ("far-outline", PourFill::None)] {
        let mut a = app(tag, |b| {
            let rect = |lo, hi| Contour::rect(Rect::new(Point::mil(lo, lo), Point::mil(hi, hi)));
            b.outline(rect(-200.0, 2400.0));
            let id = pour(b, "NEAR", 0.0);
            let p = b.polygon_mut(id).unwrap();
            p.outline = rect(0.0, 400.0);
            p.settings.fill = fill;
            p.settings.outline_width = units::mil(12.0);
        });
        a.repour_all(DOC);
        assert!(fill_of(&a, "NEAR").is_some());
        let form = |a: &TracetiumApp| tr_ui::polyops::file_form(board(a));
        let want = saved_tracks(&form(&a).unwrap().unwrap());
        assert!(want.len() >= 4, "{tag}: {}", want.len());
        for (what, add) in FAR_OBJECTS {
            let p = a.project.as_mut().unwrap();
            p.board_editor(DOC).unwrap().edit_with(what, add);
            // the pour is left with the copper it had, and that copper is what the file gets
            let left = tr_geom::reach::pourable(board(&a)).left;
            let name = |id| board(&a).polygon(id).unwrap().name.as_str();
            assert!(left.keys().any(|id| name(*id) == "NEAR"), "{tag}: {what}");
            let b = form(&a).unwrap_or_else(|why| panic!("{tag}: {what}: {why}"));
            assert_eq!(saved_tracks(&b.unwrap()), want, "{tag}: {what}");
            let p = a.project.as_mut().unwrap();
            assert!(p.board_editor(DOC).unwrap().undo());
        }
        // and all the way to a file: the far track and the copper are in it
        let p = a.project.as_mut().unwrap();
        p.board_editor(DOC)
            .unwrap()
            .edit_with("far", FAR_OBJECTS[0].1);
        let target = p.resolve(DOC).with_file_name("Far.PcbDoc");
        p.save_copy_as(DOC, &target).unwrap();
        let (file, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&target).unwrap();
        assert!(file
            .tracks()
            .iter()
            .any(|t| (t.end.y - mm(-1500.0)).abs() < mm(0.001)));
        assert_eq!(saved_tracks(&file).len(), want.len(), "{tag}");
    }
}

#[test]
fn a_far_board_shape_that_limits_no_pour_stops_neither_pouring_nor_saving() {
    let poured = |tag: &str, side: f64| {
        let mut a = app(tag, |b| {
            b.outline(square(-5.0, side));
            let id = pour(b, "NEAR", 0.0);
            b.polygon_mut(id).unwrap().settings.fill = hatched();
        });
        a.repour_all(DOC);
        assert!(!a.messages[0].contains("[Warning]"), "{:?}", a.messages);
        let form = tr_ui::polyops::file_form(board(&a)).unwrap().unwrap();
        (fill_of(&a, "NEAR").unwrap(), saved_tracks(&form))
    };
    assert_eq!(poured("wide-shape", 1500.0), poured("small-shape", 60.0));
}

/// Puts an object over the left 3.3 mm of the pour, from above it down to `y` mm, and gives its id.
type Strip = (&'static str, fn(&mut BoardBuilder, f64) -> ObjectId);

const STRIPS: [Strip; 14] = [
    ("polygon cut-out", |b, y| {
        strip_region(b, Layer::Copper(0), y, RegionKind::PolygonCutout)
    }),
    ("board cut-out region", |b, y| {
        strip_region(b, Layer::MultiLayer, y, RegionKind::BoardCutout)
    }),
    ("board cut-out", |b, y| b.add_cutout(strip(y)).into()),
    ("keep-out area", |b, y| {
        strip_keepout(b, KeepoutGeom::Area(Shape::new(strip(y))))
    }),
    ("keep-out track", |b, y| {
        let (start, end, width) = strip_line(y);
        strip_keepout(b, KeepoutGeom::Track { start, end, width })
    }),
    ("keep-out arc", |b, y| {
        let (center, radius, start_angle, end_angle, width) = strip_arc(y);
        let geom = KeepoutGeom::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            width,
        };
        strip_keepout(b, geom)
    }),
    ("region on the keep-out layer", |b, y| {
        strip_region(b, Layer::KeepOut, y, RegionKind::Copper)
    }),
    ("fill on the keep-out layer", |b, y| {
        let r = strip(y).bbox();
        b.add_fill(Layer::KeepOut, r.min, r.max, 0.0, None).into()
    }),
    ("turned fill on the keep-out layer", |b, y| {
        // lying on its side, turned upright
        let (c, len) = (strip(y).bbox().center(), mm(11.0 - y) / 2);
        let half = Point::new(len, mm(2.15));
        b.add_fill(Layer::KeepOut, c - half, c + half, 90.0, None)
            .into()
    }),
    ("track on the keep-out layer", |b, y| {
        let (start, end, width) = strip_line(y);
        b.add_track(Layer::KeepOut, start, end, width, None).into()
    }),
    ("arc on the keep-out layer", |b, y| {
        let (c, r, from, to, width) = strip_arc(y);
        b.add_arc(Layer::KeepOut, c, r, from, to, width, None)
            .into()
    }),
    ("fill", |b, y| {
        let r = strip(y).bbox();
        b.add_fill(Layer::Copper(0), r.min, r.max, 0.0, None).into()
    }),
    ("copper region", |b, y| {
        strip_region(b, Layer::Copper(0), y, RegionKind::Copper)
    }),
    ("track", |b, y| {
        let (start, end, width) = strip_line(y);
        b.add_track(Layer::Copper(0), start, end, width, None)
            .into()
    }),
];

fn strip(y: f64) -> Contour {
    let at = |x, y| Point::new(mm(x), mm(y));
    Contour::rect(Rect::new(at(-1.0, y), at(3.3, 11.0)))
}

fn strip_line(y: f64) -> (Point, Point, Coord) {
    let at = |y| Point::new(mm(1.15), mm(y));
    (at(12.0), at(y), mm(4.3))
}

/// Nearly upright beside the pour, its centre 2 m to the left.
fn strip_arc(y: f64) -> (Point, Coord, f64, f64, Coord) {
    let r = 2001.15f64;
    let to_y = |y: f64| (y / r).asin().to_degrees();
    let c = Point::new(mm(-2000.0), 0);
    (c, mm(r), to_y(y), to_y(12.0), mm(4.3))
}

fn strip_region(b: &mut BoardBuilder, layer: Layer, y: f64, kind: RegionKind) -> ObjectId {
    b.add_region(layer, Shape::new(strip(y)), kind, None).into()
}

fn strip_keepout(b: &mut BoardBuilder, geom: KeepoutGeom) -> ObjectId {
    b.add_keepout(LayerSet::AllCopper, geom, Default::default())
        .into()
}

/// The pour NEAR, hatched, poured beside what `add` puts on the board.
fn hatched_beside(tag: &str, add: impl Fn(&mut BoardBuilder)) -> Board {
    let mut a = app(tag, |b| {
        let id = pour(b, "NEAR", 0.0);
        b.polygon_mut(id).unwrap().settings.fill = hatched();
        add(b);
    });
    a.repour_all(DOC);
    assert!(fill_of(&a, "NEAR").is_some(), "{tag}");
    board(&a).clone()
}

/// How many tracks the hatch is saved as and their length in mm.
fn saved_hatch(b: &Board) -> (usize, f64) {
    let t = saved_tracks(&tr_ui::polyops::file_form(b).unwrap().unwrap());
    let len = t.iter().map(|(a, b, _)| (*b - *a).len());
    (t.len(), units::to_mm(len.sum::<f64>() as Coord))
}

fn same_hatch(got: (usize, f64), want: (usize, f64), what: &str) {
    let same = got.0 == want.0 && (got.1 - want.1).abs() < 0.05;
    assert!(same, "{what}: saved {got:?}, poured {want:?}");
}

#[test]
fn an_object_that_grows_out_of_reach_after_the_pour_costs_no_hatch_in_the_file() {
    for (what, add) in STRIPS {
        // both in range when the pour was computed
        let poured = hatched_beside("grown", |b| {
            add(b, -500.0);
        });
        let want = saved_hatch(&poured);
        assert!(want.0 > 10, "{what}: {want:?}");
        // the same object, now 1.5 m long, beside the copper from before
        let mut b = BoardBuilder::from_board(hatched_beside("grown-far", |_| ()));
        let near = |b: &Board| b.polygons().iter().find(|p| p.name == "NEAR").cloned();
        let id = near(b.board()).unwrap().id;
        b.polygon_mut(id).unwrap().fill = near(&poured).unwrap().fill;
        add(&mut b, -1500.0);
        let b = b.build();
        same_hatch(saved_hatch(&b), want, what);
        // found from the object itself to 1 µm, not only from the copper (a turned one is only near)
        let boxes = |b: &Board| tr_geom::reach_cut::lattice_boxes(b, &near(b).unwrap());
        let corner = boxes(&poured)[0].min;
        let close = |r: &Rect| (r.min - corner).len() < units::UNITS_PER_UM as f64;
        let found = boxes(&b).iter().take(2).any(close);
        assert!(found || what.starts_with("turned"), "{what}");
    }
}

#[test]
fn a_hatch_with_one_far_object_from_before_the_pour_and_one_from_after_it_is_saved_whole() {
    let across = |b: &mut BoardBuilder| {
        let at = |x, y| Point::new(mm(x), mm(y));
        let c = Contour::rect(Rect::new(at(-1500.0, -1.0), at(11.0, 2.7)));
        b.add_region(
            Layer::Copper(0),
            Shape::new(c),
            RegionKind::PolygonCutout,
            None,
        );
    };
    let poured = hatched_beside("mixed", |b| {
        STRIPS[0].1(b, -500.0);
    });
    let want = saved_hatch(&poured);
    let old = poured.regions().iter().next().unwrap().id;
    let mut b = BoardBuilder::from_board(poured);
    b.remove(old);
    STRIPS[0].1(&mut b, -1500.0);
    across(&mut b);
    same_hatch(saved_hatch(&b.build()), want, "one before, one after");
}

#[test]
fn a_hatch_that_is_not_found_in_its_copper_beside_a_far_object_is_not_saved() {
    let poured = hatched_beside("not-found", |_| ());
    let id = |b: &Board| {
        let near = b.polygons().iter().find(|p| p.name == "NEAR");
        near.unwrap().id
    };
    let id = id(&poured);
    let mut b = BoardBuilder::from_board(poured);
    STRIPS[0].1(&mut b, -1500.0);
    // the hatch was changed, the copper is still the old one
    if let PourFill::Hatched { grid, .. } = &mut b.polygon_mut(id).unwrap().settings.fill {
        *grid = mm(1.7);
    }
    let why = tr_ui::polyops::file_form(&b.build()).unwrap_err();
    let says = |s| assert!(why.contains(s), "{why}");
    says("NEAR");
    says("reaches farther than 1.07 m");
    says("then repour");
}

/// Gaps set on the pad or via itself, 5 mm, more than twice what the rules ask for.
type OwnGap = (&'static str, fn(&mut BoardBuilder, Point, Coord));

const OWN_GAPS: [OwnGap; 6] = [
    ("relief of a pad", |b, at, len| {
        let id = wide_pad(b, at, len);
        b.pad_mut(id).unwrap().connect = Some(relief_5());
    }),
    ("relief of a pad on one layer", |b, at, len| {
        let id = wide_pad(b, at, len);
        b.pad_mut(id).unwrap().layer_connects.top = Some(LayerConnect {
            style: relief_5(),
            detail: Default::default(),
        });
    }),
    ("closed gap of a pad", |b, at, len| {
        let id = wide_pad(b, at, len);
        let p = b.pad_mut(id).unwrap();
        p.connect = Some(ConnectStyle::NoConnect);
        p.connect_detail.closed_gap = Some(mm(5.0));
    }),
    ("clearance of a pad", |b, at, len| {
        let id = wide_pad(b, at, len);
        let p = b.pad_mut(id).unwrap();
        (p.net, p.clearance) = (None, Some(mm(5.0)));
    }),
    ("relief of a via", |b, at, len| {
        let net = b.board().nets().iter().next().map(|n| n.id);
        let id = b.add_via(at, len, mm(1.0), net);
        b.via_mut(id).unwrap().connect = Some(relief_5());
    }),
    ("closed gap of a via", |b, at, len| {
        let net = b.board().nets().iter().next().map(|n| n.id);
        let id = b.add_via(at, len, mm(1.0), net);
        let v = b.via_mut(id).unwrap();
        v.connect = Some(ConnectStyle::NoConnect);
        v.connect_detail.closed_gap = Some(mm(5.0));
    }),
];

fn relief_5() -> ConnectStyle {
    ConnectStyle::Relief {
        conductor_width: mm(0.3),
        entries: 4,
        air_gap: mm(5.0),
    }
}

/// A pad of the net of the pour, `len` long to the right and left of `at`.
fn wide_pad(b: &mut BoardBuilder, at: Point, len: Coord) -> PadId {
    let net = b.board().nets().iter().next().map(|n| n.id);
    let shape = PadShape::rect(len, mm(4.0));
    b.add_smd_pad(None, "1", at, Layer::Copper(0), shape, net)
}

#[test]
fn a_far_pad_with_a_gap_of_its_own_is_not_passed_over_by_the_pour() {
    // the near edge 2 mm beside the pour, `len` mm long
    let made = |add: fn(&mut BoardBuilder, Point, Coord), len: f64| {
        let mut a = app("own-gap", |b| {
            b.outline(square(-5.0, 60.0));
            let id = pour(b, "NEAR", 0.0);
            b.polygon_mut(id).unwrap().settings.connect = Some(ConnectStyle::Direct);
            add(b, Point::new(mm(12.0 + len / 2.0), mm(5.0)), mm(len));
        });
        a.repour_all(DOC);
        let line = a.messages.last().unwrap().clone();
        // is there copper 3 mm from the object?
        let at = Point::new(mm(9.0), mm(5.0));
        let there = |f: Vec<Shape>| f.iter().any(|s| tr_ui::pour_edit::inside(&s.outer, at));
        (fill_of(&a, "NEAR").map(there), line)
    };
    for (what, add) in OWN_GAPS {
        // in range the pour keeps the gap of the object
        let (near, line) = made(add, 100.0);
        assert!(!line.contains("[Warning]"), "{what}: {line}");
        assert_eq!(near, Some(false), "{what}: copper in the gap");
        let (far, line) = made(add, 1500.0);
        assert!(far.is_none(), "{what}: poured without the far object");
        assert!(line.contains("NEAR (a "), "{what}: {line}");
    }
}
