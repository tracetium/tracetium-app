//! A board file read into the model gives what the other program's own exports give (reference results recorded
//! in `fixtures/SOURCE.md`: position file, drill files and IPC-D-356 netlist of the command-line tool).

use tr_io_kicad::pcb_read::{mechanical_number, read_pcb_bytes, Link, ReadError};
use tr_model::units::{mm, to_mm};
use tr_model::{HoleKind, Layer, ObjKind, PadShape, PadShapeKind, PadStack, Point, Side};

fn board() -> tr_io_kicad::pcb_read::BoardFile {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/board7/board.kicad_pcb");
    read_pcb_bytes("board", std::fs::read(p).unwrap()).unwrap()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn footprints_as_the_position_file_lists_them() {
    let f = board();
    let b = &f.board;
    // reference, value, package, x, y, rotation, side – the tool's own position file (mm, Y up)
    let want = [
        ("R2", "10k", "R_0603", 120.0, -60.0, 180.0, Side::Bottom),
        (
            "J1",
            "IN",
            "PinHeader_1x02",
            102.54,
            -57.46,
            270.0,
            Side::Top,
        ),
        ("R1", "10k", "R_0603", 110.0, -60.0, 90.0, Side::Top),
    ];
    for (r, v, pkg, x, y, rot, side) in want {
        let c = b.component_by_designator(r).unwrap();
        assert_eq!((c.comment.as_str(), c.footprint.as_str()), (v, pkg), "{r}");
        assert_eq!(c.library, "syn");
        assert!(
            near(to_mm(c.position.x), x) && near(to_mm(c.position.y), y),
            "{r}"
        );
        assert!(near(c.rotation, rot), "{r} {}", c.rotation);
        assert_eq!(c.side, side, "{r}");
    }
    // the fourth footprint is marked "not in position files" and is still a component here
    let h = b.component_by_designator("H1").unwrap();
    assert_eq!(h.kind, tr_model::ComponentKind::StandardNoBom);
    assert!(h.parameters["KiCadAttr"].contains("exclude_from_pos_files"));
    assert_eq!(b.components().len(), 4);
}

#[test]
fn holes_as_the_drill_files_list_them() {
    let f = board();
    let b = &f.board;
    let pad = |r: &str, n: &str| {
        let c = b.component_by_designator(r).unwrap().id;
        b.pads_of(c).find(|p| p.name == n).unwrap()
    };
    // plated round holes: T3 1.000 at (100, -57.46) and (102.54, -57.46); the via T1 0.400 at (118, -64)
    for (n, x) in [("1", 102.54), ("2", 100.0)] {
        let p = pad("J1", n);
        let h = p.hole.as_ref().unwrap();
        assert!(h.plated && h.kind == HoleKind::Round && h.diameter == mm(1.0));
        assert!(
            near(to_mm(p.position.x), x) && near(to_mm(p.position.y), -57.46),
            "J1.{n}"
        );
    }
    let v = b.vias().iter().next().unwrap();
    assert_eq!(
        (v.position, v.diameter, v.hole),
        (Point::new(mm(118.0), mm(-64.0)), mm(0.8), mm(0.4))
    );
    assert!(v.is_through(2));
    // slots: the unplated one 1.2 wide from (124.221, -70.45) to (125.779, -69.55); the plated one 0.8 wide from
    // (128.93, -66.807) to (129.73, -68.193)
    let ends = |p: &tr_model::Pad| {
        let h = p.hole.as_ref().unwrap();
        let HoleKind::Slot { length, rotation } = h.kind else {
            panic!("slot expected")
        };
        let half = to_mm(length - h.diameter) / 2.0;
        let (s, c) = (p.rotation + rotation).to_radians().sin_cos();
        let (x, y) = (to_mm(p.position.x), to_mm(p.position.y));
        let mut e = [(x - half * c, y - half * s), (x + half * c, y + half * s)];
        e.sort_by(|a, b| a.partial_cmp(b).unwrap());
        (e, to_mm(h.diameter), h.plated)
    };
    let close =
        |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 0.001 && (a.1 - b.1).abs() < 0.001;
    let (e, d, plated) = ends(pad("H1", ""));
    assert!(
        close(e[0], (124.221, -70.45)) && close(e[1], (125.779, -69.55)),
        "{e:?}"
    );
    assert!(near(d, 1.2) && !plated);
    let (e, d, plated) = ends(pad("H1", "1"));
    assert!(
        close(e[0], (128.93, -66.807)) && close(e[1], (129.73, -68.193)),
        "{e:?}"
    );
    assert!(near(d, 0.8) && plated);
}

#[test]
fn pads_nets_and_copper_as_the_netlist_file_lists_them() {
    let f = board();
    let b = &f.board;
    let net = |r: &str, n: &str| {
        let c = b.component_by_designator(r).unwrap().id;
        let p = b.pads_of(c).find(|p| p.name == n).unwrap();
        b.net_name(p.net).unwrap_or("").to_string()
    };
    assert_eq!(
        [
            net("R1", "1"),
            net("R1", "2"),
            net("R2", "1"),
            net("R2", "2"),
            net("J1", "1"),
            net("J1", "2"),
            net("H1", "1"),
            net("H1", "")
        ],
        ["VIN", "/VOUT", "/VOUT", "GND", "VIN", "GND", "GND", ""]
    );
    // R1 pad 1: the footprint stands at 90°, the pad lies 0.825 mm above its centre; copper 0.8 × 0.95 on the top
    let c = b.component_by_designator("R1").unwrap().id;
    let p = b.pads_of(c).find(|p| p.name == "1").unwrap();
    assert_eq!(p.position, Point::new(mm(110.0), mm(-60.0) - mm(0.825)));
    assert!(near(p.rotation, 90.0));
    match &p.stack {
        PadStack::Smd { layer, shape } => {
            assert_eq!(*layer, Layer::Copper(0));
            assert_eq!(
                *shape,
                PadShape::Simple {
                    kind: PadShapeKind::RoundedRect { radius_pct: 50 },
                    size_x: mm(0.8),
                    size_y: mm(0.95),
                    offset: Point::ORIGIN
                }
            );
        }
        other => panic!("{other:?}"),
    }
    // R2 sits on the back: its pads are on the bottom copper layer
    let c = b.component_by_designator("R2").unwrap().id;
    assert!(b.pads_of(c).all(|p| matches!(
        p.stack,
        PadStack::Smd {
            layer: Layer::Copper(1),
            ..
        }
    )));
    // tracks of the nets, the arc, the zone with its settings
    let on_net = |name: &str| {
        let id = b.net_by_name(name).unwrap().id;
        b.tracks().iter().filter(|t| t.net == Some(id)).count()
    };
    assert_eq!((on_net("VIN"), on_net("/VOUT")), (2, 4));
    let a = b.arcs().iter().find(|a| a.net.is_some()).unwrap();
    // the file gives the middle point with six decimals of mm: centre and radius within 5 nm
    let within = |a: tr_model::Coord, b: tr_model::Coord| (a - b).abs() <= 500;
    assert!(
        within(a.center.x, mm(112.0)) && within(a.center.y, mm(-62.0)) && within(a.radius, mm(2.0)),
        "{a:?}"
    );
    assert_eq!(a.width, mm(0.25));
    assert!(
        (a.start_angle - 180.0).abs() < 1e-4 && (a.end_angle - 270.0).abs() < 1e-4,
        "{} {}",
        a.start_angle,
        a.end_angle
    );
    let z = b.polygons().iter().next().unwrap();
    assert_eq!(z.layer, Layer::Copper(1));
    assert_eq!(b.net_name(z.net), Some("GND"));
    assert_eq!(
        (
            z.settings.priority,
            z.settings.clearance,
            z.settings.min_neck
        ),
        (2, Some(mm(0.3)), mm(0.25))
    );
    assert_eq!(z.outline.len(), 4);
}

#[test]
fn layers_outline_links_and_what_stays_in_the_file() {
    let f = board();
    let b = &f.board;
    assert_eq!(f.version, 20221018);
    assert_eq!(b.copper_count(), 2);
    assert_eq!(b.stackup().layer_name(Layer::Copper(0)), "F.Cu");
    assert_eq!(b.stackup().layer_name(Layer::Copper(1)), "B.Cu");
    assert_eq!(b.stackup().layer_name(Layer::Mechanical(1)), "Edge.Cuts");
    assert_eq!(mechanical_number("F.CrtYd"), Some(15));
    assert_eq!(mechanical_number("User.3"), Some(19));
    assert_eq!(mechanical_number("F.Cu"), None);
    let silk = f.layers.iter().find(|r| r.name == "F.SilkS").unwrap();
    assert_eq!(
        (silk.ordinal, silk.user_name.as_deref(), silk.layer),
        (37, Some("F.Silkscreen"), Some(Layer::Overlay(Side::Top)))
    );
    // the outline: four lines and the corner arc; the circle is a cut-out
    assert_eq!(b.outline().len(), 5);
    assert_eq!(
        b.outline()
            .vertices
            .iter()
            .filter(|v| v.arc.is_some())
            .count(),
        1
    );
    assert_eq!(b.shape().cutouts.len(), 1);
    let r = b.bbox();
    assert!(to_mm(r.min.x) <= 100.0 && to_mm(r.max.x) >= 130.0);
    // every model object has its list; a footprint child points into the footprint
    let objects = b.components().len()
        + b.pads().len()
        + b.tracks().len()
        + b.arcs().len()
        + b.vias().len()
        + b.regions().len()
        + b.polygons().len()
        + b.texts().len();
    assert_eq!(f.links.len(), objects);
    let pad_links = f
        .links
        .iter()
        .filter(|(id, _)| b.kind_of(*id) == Some(ObjKind::Pad));
    assert!(
        pad_links.clone().count() == 8
            && pad_links
                .into_iter()
                .all(|(_, l)| matches!(l, Link::InFootprint(..)))
    );
    assert_eq!(
        f.kept,
        [("title_block".to_string(), 1), ("setup".to_string(), 1)]
    );
    // the file itself is untouched by reading
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/board7/board.kicad_pcb");
    assert_eq!(f.doc.write().as_bytes(), std::fs::read(p).unwrap());
}

#[test]
fn other_files_give_a_sentence() {
    let e = |t: &str| read_pcb_bytes("x", t.as_bytes().to_vec()).unwrap_err();
    assert!(matches!(
        e("(kicad_sch (version 20230121))"),
        ReadError::NotBoard(_)
    ));
    assert!(matches!(
        e("(kicad_pcb (version 20171130) (host pcbnew 5.1.9))"),
        ReadError::TooOld(20171130)
    ));
    assert!(e("(kicad_pcb (version 20171130))")
        .to_string()
        .contains("KiCad 5 or older"));
    assert!(matches!(
        e("(kicad_pcb (version 20221018)"),
        ReadError::Parse(_)
    ));
}
