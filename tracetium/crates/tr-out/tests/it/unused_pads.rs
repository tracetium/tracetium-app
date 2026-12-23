//! Unused inner pad shapes (`remove_unused_inner`, MODEL_REQUESTS #14): a flagged through-hole pad keeps its land
//! on an inner signal layer only where same-net copper on that layer touches it. Every connection kind, the
//! exact touching distance, net mismatch, outer layers, plane layers and unflagged pads.

use tr_model::{
    units::mm, Board, BoardBuilder, Contour, CopperKind, Hole, Layer, PadId, PadShape,
    PadShapeKind, PadStack, Point, Rect, RegionKind, Shape,
};
use tr_out::gerber::{write_gerber, GerberOptions, Prim};
use tr_out::image::{layer_image, OutLayer};
use tr_out::unused::removed_on_layer;

fn flag(b: &mut BoardBuilder, p: PadId) {
    if let PadStack::Through {
        remove_unused_inner,
        ..
    } = &mut b.pad_mut(p).unwrap().stack
    {
        *remove_unused_inner = true;
    }
}

fn simple(kind: PadShapeKind, x: f64, y: f64) -> PadShape {
    PadShape::Simple {
        kind,
        size_x: mm(x),
        size_y: mm(y),
        offset: Point::ORIGIN,
    }
}

struct Case {
    board: Board,
    /// (pad, expected kept on L2 (index 1), expected kept on L3 (index 2))
    expect: Vec<(PadId, &'static str, bool, bool)>,
}

fn build(plane_l3: bool) -> Case {
    let mut b = BoardBuilder::new(4, mm(1.6));
    b.outline(Contour::rect(Rect::new(
        Point::ORIGIN,
        Point::mm(60.0, 40.0),
    )));
    if plane_l3 {
        let mut st = tr_model::Stackup::simple(4, mm(1.6));
        let mut k = 0;
        for e in st.entries.iter_mut() {
            if let tr_model::StackEntry::Copper {
                kind, plane_net, ..
            } = e
            {
                if k == 2 {
                    *kind = CopperKind::Plane;
                    *plane_net = Some("N2".into());
                }
                k += 1;
            }
        }
        b.stackup(st);
    }
    let n1 = b.net("N1");
    let n2 = b.net("N2");
    let hole = Hole::round(mm(0.8), true);
    let l2 = Layer::Copper(1);
    let l3 = Layer::Copper(2);
    let mut expect = Vec::new();

    // A: round 1.6 at (5,5), N1 track on L2 ending exactly on the pad edge -> kept on L2; nothing on L3.
    let a = b.add_th_pad(
        None,
        "A",
        Point::mm(5.0, 5.0),
        PadShape::round(mm(1.6)),
        hole,
        Some(n1),
    );
    flag(&mut b, a);
    // track of width 0.2 whose round end touches the pad edge: centre 0.8 + 0.1 from the pad centre
    b.add_track(
        l2,
        Point::mm(5.9, 5.0),
        Point::mm(9.0, 5.0),
        mm(0.2),
        Some(n1),
    );
    expect.push((a, "A touching track", true, false));

    // B: rect 2x1 rotated 30 deg at (15,5), touched by a track of the OTHER net on L2 -> removed on both.
    let bp = b.add_th_pad(
        None,
        "B",
        Point::mm(15.0, 5.0),
        PadShape::rect(mm(2.0), mm(1.0)),
        hole,
        Some(n2),
    );
    flag(&mut b, bp);
    b.pad_mut(bp).unwrap().rotation = 30.0;
    b.add_track(
        l2,
        Point::mm(15.0, 5.0),
        Point::mm(15.0, 9.0),
        mm(0.2),
        Some(n1),
    );
    expect.push((bp, "B other-net track", false, false));

    // C: obround 3x1.2 at (25,5) rotated 90, N2 region on L3 overlapping its tip -> kept on L3 only.
    let c = b.add_th_pad(
        None,
        "C",
        Point::mm(25.0, 5.0),
        simple(PadShapeKind::Round, 3.0, 1.2),
        hole,
        Some(n2),
    );
    flag(&mut b, c);
    b.pad_mut(c).unwrap().rotation = 90.0;
    // tip at y = 5 + 1.5 = 6.5; region from 6.4 upward
    b.add_region(
        l3,
        Shape::new(Contour::rect(Rect::new(
            Point::mm(24.0, 6.4),
            Point::mm(26.0, 9.0),
        ))),
        RegionKind::Copper,
        Some(n2),
    );
    expect.push((c, "C overlapping region", false, true));

    // D: rounded rect 2x2 (50 %) at (35,5): N1 track on L2 ending 1 um short of the rounded corner -> removed;
    // on L3 a track ending 1 um inside the corner -> kept.
    let d = b.add_th_pad(
        None,
        "D",
        Point::mm(35.0, 5.0),
        simple(PadShapeKind::RoundedRect { radius_pct: 50 }, 2.0, 2.0),
        hole,
        Some(n1),
    );
    flag(&mut b, d);
    // corner arc: centre (35.5, 5.5), radius 0.5 -> along the diagonal the edge is at 0.5 + 0.5*sqrt2 from the centre
    let edge = 0.5 * 2f64.sqrt() + 0.5;
    let diag = |r: f64| Point::mm(35.0 + r / 2f64.sqrt(), 5.0 + r / 2f64.sqrt());
    // zero-width-ish track (0.1) whose end is 1 um + 0.05 beyond the edge
    b.add_track(l2, diag(edge + 0.051), diag(edge + 3.0), mm(0.1), Some(n1));
    b.add_track(l3, diag(edge + 0.049), diag(edge + 3.0), mm(0.1), Some(n1));
    expect.push((d, "D near-miss / just-touching", false, true));

    // E: custom L-shaped pad at (45,5), N2 via whose land overlaps the arm on L2 and L3 (through via).
    let lshape = Contour::from_points([
        Point::mm(-1.0, -1.0),
        Point::mm(2.0, -1.0),
        Point::mm(2.0, 0.0),
        Point::mm(0.0, 0.0),
        Point::mm(0.0, 1.0),
        Point::mm(-1.0, 1.0),
    ]);
    let e = b.add_th_pad(
        None,
        "E",
        Point::mm(45.0, 5.0),
        PadShape::Custom {
            shape: Shape::new(lshape),
        },
        Hole::round(mm(0.5), true),
        Some(n2),
    );
    flag(&mut b, e);
    // via land radius 0.3 at (47.0, 0.25 above the arm top 5.0) -> overlaps the arm by 0.05
    b.add_via(Point::mm(47.0, 5.25), mm(0.6), mm(0.3), Some(n2));
    expect.push((e, "E via-in-arm", true, !plane_l3));

    // F: round pad at (5,20), N1 arc on L3 passing through it -> kept on L3 only.
    let f = b.add_th_pad(
        None,
        "F",
        Point::mm(5.0, 20.0),
        PadShape::round(mm(1.2)),
        hole,
        Some(n1),
    );
    flag(&mut b, f);
    b.add_arc(
        l3,
        Point::mm(5.0, 23.0),
        mm(3.0),
        200.0,
        340.0,
        mm(0.2),
        Some(n1),
    );
    expect.push((f, "F arc through", false, true));

    // G: round pad at (15,20), N2, inside a computed pour fill on L2 -> kept on L2.
    let g = b.add_th_pad(
        None,
        "G",
        Point::mm(15.0, 20.0),
        PadShape::round(mm(1.2)),
        hole,
        Some(n2),
    );
    flag(&mut b, g);
    let pid = b.add_polygon(
        "pour",
        l2,
        Contour::rect(Rect::new(Point::mm(12.0, 17.0), Point::mm(18.0, 23.0))),
        Some(n2),
        Default::default(),
    );
    b.polygon_mut(pid).unwrap().fill = Some(vec![Shape::new(Contour::rect(Rect::new(
        Point::mm(12.0, 17.0),
        Point::mm(18.0, 23.0),
    )))]);
    expect.push((g, "G inside pour fill", true, false));

    // H: pad in the HOLE of a same-net region on L2 (region edge 0.2 mm away) -> removed.
    let h = b.add_th_pad(
        None,
        "H",
        Point::mm(25.0, 20.0),
        PadShape::round(mm(1.2)),
        hole,
        Some(n2),
    );
    flag(&mut b, h);
    let mut ring = Shape::new(Contour::rect(Rect::new(
        Point::mm(22.0, 17.0),
        Point::mm(28.0, 23.0),
    )));
    ring.holes
        .push(Contour::circle(Point::mm(25.0, 20.0), mm(0.8)));
    b.add_region(l2, ring, RegionKind::Copper, Some(n2));
    expect.push((h, "H in region hole", false, false));

    // I: NOT flagged, nothing connected -> kept everywhere.
    let i = b.add_th_pad(
        None,
        "I",
        Point::mm(35.0, 20.0),
        PadShape::round(mm(1.2)),
        hole,
        Some(n2),
    );
    expect.push((i, "I unflagged", true, true));

    // J: flagged pad without a net, unnetted fill on L2 overlapping -> kept on L2.
    let j = b.add_th_pad(
        None,
        "J",
        Point::mm(45.0, 20.0),
        PadShape::round(mm(1.2)),
        hole,
        None,
    );
    flag(&mut b, j);
    b.add_fill(l2, Point::mm(45.3, 19.0), Point::mm(47.0, 21.0), 0.0, None);
    expect.push((j, "J unnetted fill", true, false));

    Case {
        board: b.build(),
        expect,
    }
}

fn flashed_at(board: &Board, layer: u8, p: PadId) -> bool {
    let pad = board.pads().get(p).unwrap();
    let at = tr_out::geom::pt(pad.position);
    let img = layer_image(board, OutLayer::Copper(layer));
    img.prims.iter().any(|q| match q {
        Prim::Flash { at: a, ap, .. } => {
            *a == at && img.apertures.list[*ap as usize].1 == tr_out::gerber::ApFunc::ComponentPad
        }
        _ => false,
    })
}

#[test]
fn unused_inner_pads_removed() {
    let case = build(false);
    let bd = &case.board;
    for &(p, what, k2, k3) in &case.expect {
        assert!(flashed_at(bd, 0, p), "{what}: top kept");
        assert!(flashed_at(bd, 3, p), "{what}: bottom kept");
        assert_eq!(flashed_at(bd, 1, p), k2, "{what}: L2");
        assert_eq!(flashed_at(bd, 2, p), k3, "{what}: L3");
    }
    // outer layers never report removals
    assert!(removed_on_layer(bd, 0).is_empty());
    assert!(removed_on_layer(bd, 3).is_empty());
    // the Gerber file says how many were dropped
    let img = layer_image(bd, OutLayer::Copper(1));
    let n2 = case
        .expect
        .iter()
        .filter(|e| e.1 != "I unflagged" && !e.2)
        .count();
    let mut img = img;
    let g = String::from_utf8(write_gerber(&mut img, bd, &GerberOptions::default())).unwrap();
    assert!(
        g.contains(&format!("G04 {n2} unused inner pad shape(s) removed")),
        "{}",
        &g[..600.min(g.len())]
    );
}

#[test]
fn plane_layers_untouched() {
    let case = build(true);
    let bd = &case.board;
    assert!(
        removed_on_layer(bd, 2).is_empty(),
        "plane layer decides in plane.rs"
    );
    // signal layer L2 behaves as before
    for &(p, what, k2, _) in &case.expect {
        assert_eq!(flashed_at(bd, 1, p), k2, "{what}: L2");
    }
}

/// Independent reader: gerbonara (Apache-2.0) parses the four copper files; the pad flashes it finds at the pad
/// centres are exactly the expected kept set. Skipped without gerbonara unless TR_OUT_REQUIRE_GERBONARA=1.
#[test]
fn gerbonara_sees_the_same_lands() {
    let ok = std::process::Command::new("python3")
        .args(["-I", "-c", "import gerbonara"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !ok {
        assert!(
            std::env::var("TR_OUT_REQUIRE_GERBONARA").is_err(),
            "gerbonara required"
        );
        eprintln!("SKIP: gerbonara not installed");
        return;
    }
    let case = build(false);
    let bd = &case.board;
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("unused_pads");
    std::fs::create_dir_all(&dir).unwrap();
    let mut paths = Vec::new();
    for l in 0..4u8 {
        let mut img = layer_image(bd, OutLayer::Copper(l));
        let p = dir.join(format!("L{}.gbr", l + 1));
        std::fs::write(&p, write_gerber(&mut img, bd, &GerberOptions::default())).unwrap();
        paths.push(p);
    }
    let script = r#"
import sys
from gerbonara import GerberFile
from gerbonara.graphic_objects import Flash
from gerbonara.utils import MM
for p in sys.argv[1:]:
    g = GerberFile.open(p)
    pts = sorted({(round(o.converted('mm').x, 4), round(o.converted('mm').y, 4))
                  for o in g.objects if isinstance(o, Flash)})
    print(' '.join(f'{x:.4f},{y:.4f}' for x, y in pts))
"#;
    let out = std::process::Command::new("python3")
        .arg("-I")
        .arg("-c")
        .arg(script)
        .args(&paths)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 4);
    for (l, line) in lines.iter().enumerate() {
        let found: std::collections::BTreeSet<&str> = line.split_whitespace().collect();
        for &(p, what, k2, k3) in &case.expect {
            let pos = bd.pads().get(p).unwrap().position;
            let key = format!("{:.4},{:.4}", pos.x as f64 / 1e8, pos.y as f64 / 1e8);
            let want = match l {
                1 => k2,
                2 => k3,
                _ => true,
            };
            // pad E's flash point is its centre; the via is elsewhere
            assert_eq!(found.contains(key.as_str()), want, "{what} on L{}", l + 1);
        }
    }
}
