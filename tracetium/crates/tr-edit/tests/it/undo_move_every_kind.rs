//! Undo of a move restores every field of every object: on a board (a component with every kind of part it can own,
//! free pads / tracks / arcs / vias / fills / regions / pours / texts / 3D bodies, keepouts with their restrictions,
//! keepout-flagged primitives, a dimension) and on schematic sheets (every object of the sample sheets). Many moves
//! with generated deltas, each object alone and all together, by a move command and by a drag; Undo gives back the
//! board / sheet exactly, Redo the moved one. Esc while dragging a wire vertex puts the vertex and the wire that
//! follows it back. Synthetic data built here (no private data).
use tr_edit::{BoardEditor, SheetEditor};
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::mil;
use tr_model::*;

const UM: Coord = tr_model::units::UNITS_PER_MM / 1_000;
const MM: Coord = tr_model::units::UNITS_PER_MM;

/// Deterministic deltas (linear congruential generator): odd sizes, both signs, up to ±40 mm.
fn deltas(seed: u64, n: usize) -> Vec<Point> {
    let mut s = seed;
    let mut next = || {
        s = s
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((s >> 33) % (80 * MM as u64)) as Coord - 40 * MM + 1
    };
    (0..n)
        .map(|_| {
            let (x, y) = (next(), next());
            Point::new(x, y)
        })
        .collect()
}

fn p(x: Coord, y: Coord) -> Point {
    Point::new(x, y)
}

fn area(x1: Coord, y1: Coord, x2: Coord, y2: Coord) -> Shape {
    Shape::new(Contour::rect(Rect::new(p(x1, y1), p(x2, y2))))
}

/// A board with every object kind the move command handles, plus keepouts with non-default restrictions.
fn board() -> (Board, Vec<ObjectId>) {
    let mut b = BoardBuilder::new(4, 1_600 * UM);
    let top = Layer::Copper(0);
    let gnd = b.net("GND");
    let sig = b.net("SIG");
    let mut ids: Vec<ObjectId> = Vec::new();

    // a component with a pad, track, arc, fill, region, text, 3D body and via of its own
    let c = b.add_component("U1", "SO8", p(10 * MM, 10 * MM), 90.0, Side::Top);
    b.component_mut(c).unwrap().comment = "chip".into();
    b.add_smd_pad(
        Some(c),
        "1",
        p(9 * MM, 10 * MM),
        top,
        PadShape::rect(600 * UM, 1_200 * UM),
        Some(sig),
    );
    let ct = b.add_track(
        Layer::Overlay(Side::Top),
        p(8 * MM, 8 * MM),
        p(12 * MM, 8 * MM),
        150 * UM,
        None,
    );
    b.track_mut(ct).unwrap().component = Some(c);
    let ca = b.add_arc(
        Layer::Overlay(Side::Top),
        p(10 * MM, 12 * MM),
        MM,
        30.0,
        150.0,
        120 * UM,
        None,
    );
    b.arc_mut(ca).unwrap().component = Some(c);
    let cf = b.add_fill(
        top,
        p(11 * MM, 9 * MM),
        p(12 * MM, 11 * MM),
        15.0,
        Some(gnd),
    );
    b.fill_mut(cf).unwrap().component = Some(c);
    let cr = b.add_region(
        top,
        area(8 * MM, 11 * MM, 9 * MM, 12 * MM),
        RegionKind::Copper,
        Some(gnd),
    );
    b.region_mut(cr).unwrap().component = Some(c);
    let cx = b.add_text(Layer::Overlay(Side::Top), p(10 * MM, 14 * MM), MM, "U1");
    {
        let t = b.text_mut(cx).unwrap();
        t.component = Some(c);
        t.role = TextRole::Designator;
        t.rotation = 90.0;
    }
    b.add_body(
        Some(c),
        Layer::Overlay(Side::Top),
        Side::Top,
        BodyModel::Step {
            model_id: "m".into(),
        },
        p(10 * MM, 10 * MM),
        [0.0, 0.0, 90.0],
        200 * UM,
    );
    let cv = b.add_via(p(10 * MM, 9 * MM), 600 * UM, 300 * UM, Some(gnd));
    b.via_mut(cv).unwrap().component = Some(c);
    ids.push(c.into());

    // free objects of every kind
    ids.push(
        b.add_th_pad(
            None,
            "TP1",
            p(20 * MM, 5 * MM),
            PadShape::round(1_500 * UM),
            Hole::round(800 * UM, true),
            Some(gnd),
        )
        .into(),
    );
    ids.push(
        b.add_track(
            top,
            p(20 * MM, 10 * MM),
            p(30 * MM, 12 * MM),
            250 * UM,
            Some(sig),
        )
        .into(),
    );
    ids.push(
        b.add_arc(
            Layer::Copper(3),
            p(25 * MM, 20 * MM),
            2 * MM,
            200.0,
            10.0,
            200 * UM,
            Some(sig),
        )
        .into(),
    );
    ids.push(
        b.add_via_span(p(30 * MM, 5 * MM), 450 * UM, 200 * UM, 1, 2, Some(sig))
            .into(),
    );
    ids.push(
        b.add_fill(
            Layer::Copper(3),
            p(35 * MM, 5 * MM),
            p(38 * MM, 7 * MM),
            30.0,
            None,
        )
        .into(),
    );
    ids.push(
        b.add_region(
            top,
            area(35 * MM, 10 * MM, 38 * MM, 14 * MM),
            RegionKind::PolygonCutout,
            None,
        )
        .into(),
    );
    let zone = Contour::rect(Rect::new(p(40 * MM, 0), p(50 * MM, 10 * MM)));
    let poly = b.add_polygon(
        "GND_TOP",
        top,
        zone.clone(),
        Some(gnd),
        PourSettings::default(),
    );
    b.polygon_mut(poly).unwrap().fill = Some(vec![Shape::new(zone)]);
    ids.push(poly.into());
    let tx = b.add_text(
        Layer::Overlay(Side::Bottom),
        p(40 * MM, 20 * MM),
        2 * MM,
        "free",
    );
    b.text_mut(tx).unwrap().mirrored = true;
    ids.push(tx.into());
    ids.push(
        b.add_body(
            None,
            Layer::Overlay(Side::Bottom),
            Side::Bottom,
            BodyModel::Step {
                model_id: "n".into(),
            },
            p(45 * MM, 25 * MM),
            [0.0, 0.0, 45.0],
            0,
        )
        .into(),
    );

    // keepouts: a keepout-flagged track and region, each also listed as a keepout with its own restrictions, and a
    // keepout area alone; every restriction differs from the default
    let restrict = KeepoutRestrict {
        tracks: false,
        vias: true,
        pads: false,
        pours: true,
        components: true,
    };
    let (ks, ke) = (p(5 * MM, 30 * MM), p(15 * MM, 30 * MM));
    let kt = b.add_track(top, ks, ke, 300 * UM, None);
    b.track_mut(kt).unwrap().flags.keepout = true;
    ids.push(kt.into());
    ids.push(
        b.add_keepout(
            LayerSet::One(top),
            KeepoutGeom::Track {
                start: ks,
                end: ke,
                width: 300 * UM,
            },
            restrict,
        )
        .into(),
    );
    let ka = area(20 * MM, 30 * MM, 24 * MM, 34 * MM);
    let kr = b.add_region(Layer::Copper(3), ka.clone(), RegionKind::Copper, None);
    b.region_mut(kr).unwrap().flags.keepout = true;
    ids.push(kr.into());
    ids.push(
        b.add_keepout(
            LayerSet::One(Layer::Copper(3)),
            KeepoutGeom::Area(ka),
            KeepoutRestrict {
                pours: false,
                ..restrict
            },
        )
        .into(),
    );
    ids.push(
        b.add_keepout(
            LayerSet::One(top),
            KeepoutGeom::Arc {
                center: p(30 * MM, 30 * MM),
                radius: 3 * MM,
                start_angle: 0.0,
                end_angle: 270.0,
                width: 250 * UM,
            },
            KeepoutRestrict {
                vias: false,
                ..restrict
            },
        )
        .into(),
    );

    // a dimension (dragged along with the objects)
    b.add_dimension(
        Dimension {
            measured: Vec::new(),
            arcs: Vec::new(),
            more_texts: Vec::new(),
            layer: Layer::Mechanical(1),
            kind: 1,
            lines: vec![DimLine {
                start: p(0, 40 * MM),
                end: p(50 * MM, 40 * MM),
                width: 100 * UM,
            }],
            text: Some(DimText {
                text: "50.00mm".into(),
                position: p(25 * MM, 41 * MM),
                height: MM,
                stroke_width: 100 * UM,
                rotation: 0.0,
                font: Font::Stroke,
            }),
        },
        Vec::new(),
    );
    (b.build(), ids)
}

fn kind(b: &Board, id: ObjectId) -> String {
    format!("{:?}", b.kind_of(id))
}

#[test]
fn undo_of_a_board_move_restores_every_field_of_every_object_kind() {
    let (original, ids) = board();
    let mut ed = BoardEditor::new(original.clone());
    let mut moved_any = 0;
    for (k, id) in ids.iter().enumerate() {
        for d in deltas(k as u64 + 1, 12) {
            let depth = ed.undo_depth();
            ed.move_by(&[*id], d, "Move");
            // a free 3D body stays where it is (Q-473: the file writer cannot save a moved one)
            if original.kind_of(*id) == Some(ObjKind::Body) {
                assert_eq!((ed.undo_depth(), &ed.board), (depth, &original));
                continue;
            }
            if ed.board != original {
                moved_any += 1;
            }
            let moved = ed.board.clone();
            assert!(ed.undo(), "{}: undo", kind(&original, *id));
            assert_eq!(
                ed.board,
                original,
                "{}: undo of a move by {d:?} restores everything",
                kind(&original, *id)
            );
            assert!(ed.redo());
            assert_eq!(
                ed.board,
                moved,
                "{}: redo moves again",
                kind(&original, *id)
            );
            assert!(ed.undo());
        }
    }
    assert!(moved_any > 0, "the moves changed the board");
    // the keepout restrictions are never touched by a move
    for d in deltas(99, 8) {
        ed.move_by(&ids, d, "Move");
        let r: Vec<_> = ed
            .board
            .keepouts()
            .iter()
            .map(|k| (k.restrict, k.layers.clone()))
            .collect();
        let r0: Vec<_> = original
            .keepouts()
            .iter()
            .map(|k| (k.restrict, k.layers.clone()))
            .collect();
        assert_eq!(r, r0, "keepout restrictions and layers after a move");
        assert!(ed.undo());
        assert_eq!(ed.board, original, "undo of moving everything by {d:?}");
    }
}

#[test]
fn undo_of_a_board_drag_with_a_dimension_restores_everything() {
    let (original, ids) = board();
    let mut ed = BoardEditor::new(original.clone());
    for d in deltas(7, 10) {
        let depth = ed.undo_depth();
        ed.drag_begin_with_dimensions(&ids, &[0], "Move");
        ed.drag_to(Point::new(d.x / 3, d.y / 2));
        ed.drag_to(d);
        ed.drag_end();
        assert_eq!(ed.undo_depth(), depth + 1, "one undo step per drag");
        assert_ne!(ed.board, original, "the drag moved the board");
        assert!(ed.undo());
        assert_eq!(ed.board, original, "undo of a drag by {d:?}");
        // a plain drag (no dimension), then Esc-like cancel leaves no step and no change
        ed.drag_begin(&ids, "Move");
        ed.drag_to(d);
        ed.drag_cancel();
        assert_eq!(ed.undo_depth(), depth, "a cancelled drag records nothing");
        assert_eq!(ed.board, original, "a cancelled drag changes nothing");
    }
}

#[test]
fn undo_of_a_sheet_move_restores_every_field_of_every_object() {
    let dir = std::env::temp_dir().join(format!("tr_edit_undo_kinds_{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    for name in ["Top.SchDoc", "Child.SchDoc"] {
        let sheet = tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join(name)).unwrap();
        let original = sheet.objects.clone();
        let mut ed = SheetEditor::new(sheet);
        // every top-level object of the sheet (owned objects move with their owner)
        let tops: Vec<(SchId, SchKind)> = original
            .iter()
            .filter(|o| !o.deleted && o.owner.is_none() && o.kind != SchKind::Sheet)
            .map(|o| (o.id, o.kind))
            .collect();
        assert!(tops.len() >= 5, "{name}: sample has objects");
        for (k, (id, kind)) in tops.iter().enumerate() {
            for d in deltas(100 + k as u64, 4) {
                let d = Point::new((d.x / mil(10.0)) * mil(10.0), (d.y / mil(10.0)) * mil(10.0));
                ed.move_by(&[*id], d, "Move");
                let moved = ed.sheet.objects.clone();
                assert!(ed.undo(), "{name} {kind:?}: undo");
                assert_eq!(
                    ed.sheet.objects, original,
                    "{name} {kind:?}: undo of a move by {d:?} restores every field"
                );
                assert!(ed.redo());
                assert_eq!(ed.sheet.objects, moved, "{name} {kind:?}: redo");
                assert!(ed.undo());
            }
        }
        let all: Vec<SchId> = tops.iter().map(|(i, _)| *i).collect();
        ed.move_by(&all, Point::new(mil(300.0), mil(-200.0)), "Move");
        assert_ne!(ed.sheet.objects, original);
        assert!(ed.undo());
        assert_eq!(
            ed.sheet.objects, original,
            "{name}: undo of moving everything"
        );
    }
}

fn wire(id: u32, pts: &[(f64, f64)]) -> SchObject {
    let mut w = SchObject::new(SchId(id), SchKind::Wire);
    w.points = pts.iter().map(|(x, y)| Point::mil(*x, *y)).collect();
    w
}

#[test]
fn esc_while_moving_a_wire_vertex_restores_the_vertex_and_the_wire_that_follows_it() {
    let sheet = Sheet {
        file_name: "w.SchDoc".into(),
        width: mil(11000.0),
        height: mil(8500.0),
        fonts: Vec::new(),
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: true,
        objects: vec![
            SchObject::new(SchId(0), SchKind::Sheet),
            wire(1, &[(100.0, 100.0), (500.0, 100.0), (500.0, 400.0)]),
            wire(2, &[(500.0, 100.0), (900.0, 100.0)]),
        ],
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    };
    let original = sheet.objects.clone();
    let mut ed = SheetEditor::new(sheet);
    for (k, verts) in [vec![1usize], vec![0], vec![2], vec![0, 1]]
        .iter()
        .enumerate()
    {
        let depth = ed.undo_depth();
        ed.drag_vertices_begin(SchId(1), verts, "Move");
        for d in deltas(200 + k as u64, 3) {
            ed.drag_to(Point::new(
                (d.x / mil(100.0)) * mil(100.0),
                (d.y / mil(100.0)) * mil(100.0),
            ));
        }
        ed.drag_cancel();
        assert!(!ed.dragging());
        assert_eq!(
            ed.undo_depth(),
            depth,
            "vertices {verts:?}: Esc records no step"
        );
        assert_eq!(
            ed.sheet.objects, original,
            "vertices {verts:?}: Esc restores the wire and the wire on its vertex"
        );
    }
}
