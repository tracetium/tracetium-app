//! Board profile validation (run 16, DESIGN §2c): IPC-2581 `Profile` and ODB++ `profile` must be a simple polygon
//! with cut-outs strictly inside it, whatever the editor's outline looks like. Each hostile board is written, the
//! profile polygons are parsed back from the produced text and checked with `regions::is_valid`; the problem must
//! be reported in `skipped`. A valid board with arcs keeps its exact arcs (`PolyStepCurve` / `OC`).

use std::collections::BTreeSet;
use tr_model::{
    mm, ArcEdge, Board, BoardBuilder, Contour, Layer, Point, RegionKind, Shape, Vertex,
};
use tr_out::assembly::Variant;
use tr_out::drillmap::drill_map_image_with_legend;
use tr_out::gbrjob::gerber_job;
use tr_out::geom::Pt;
use tr_out::gerber::{LayerImage, Prim};
use tr_out::image::{layer_image, OutLayer};
use tr_out::ipc2581::ipc2581;
use tr_out::odbpp::{odbpp, OdbOptions};
use tr_out::regions::is_valid;

fn pts(v: &[(f64, f64)]) -> Contour {
    Contour::from_points(v.iter().map(|&(x, y)| Point::mm(x, y)))
}

fn board(outline: Contour, cutouts: &[Contour], region_cutouts: &[Contour]) -> Board {
    let mut b = BoardBuilder::new(2, mm(1.6));
    b.outline(outline);
    for c in cutouts {
        b.add_cutout(c.clone());
    }
    for c in region_cutouts {
        b.add_region(
            Layer::Copper(0),
            Shape::new(c.clone()),
            RegionKind::BoardCutout,
            None,
        );
    }
    b.build()
}

/// `Polygon` / `Cutout` vertex lists of the IPC-2581 `Profile` (µm-rounded nm) and whether a curve was written.
fn ipc_profile(xml: &str) -> (Vec<Vec<Pt>>, bool) {
    let s = xml.find("<Profile").expect("Profile");
    let e = s + xml[s..].find("</Profile>").expect("/Profile");
    let prof = &xml[s..e];
    let attr = |t: &str, k: &str| -> i64 {
        let i = t.find(&format!(" {k}=\"")).unwrap() + k.len() + 3;
        let j = i + t[i..].find('"').unwrap();
        (t[i..j].parse::<f64>().unwrap() * 1e6).round() as i64
    };
    let mut out: Vec<Vec<Pt>> = Vec::new();
    let mut curve = false;
    for tag in prof.split('<').skip(1) {
        if tag.starts_with("Polygon") || tag.starts_with("Cutout") {
            out.push(Vec::new());
        } else if tag.starts_with("PolyBegin") || tag.starts_with("PolyStep") {
            curve |= tag.starts_with("PolyStepCurve");
            out.last_mut()
                .unwrap()
                .push(Pt::new(attr(tag, "x"), attr(tag, "y")));
        }
    }
    for c in &mut out {
        if c.len() > 1 && c.first() == c.last() {
            c.pop();
        }
    }
    (out, curve)
}

/// `OB` … `OE` contours of the ODB++ `profile` file and whether an `OC` was written.
fn odb_profile(text: &str) -> (Vec<Vec<Pt>>, bool) {
    let mut out: Vec<Vec<Pt>> = Vec::new();
    let mut curve = false;
    for l in text.lines() {
        let t: Vec<&str> = l.split_whitespace().collect();
        let p = |i: usize| {
            Pt::new(
                (t[i].parse::<f64>().unwrap() * 1e6).round() as i64,
                (t[i + 1].parse::<f64>().unwrap() * 1e6).round() as i64,
            )
        };
        match t.first() {
            Some(&"OB") => out.push(vec![p(1)]),
            Some(&"OS") => out.last_mut().unwrap().push(p(1)),
            Some(&"OC") => {
                curve = true;
                out.last_mut().unwrap().push(p(1));
            }
            _ => {}
        }
    }
    for c in &mut out {
        if c.len() > 1 && c.first() == c.last() {
            c.pop();
        }
    }
    (out, curve)
}

struct Checked {
    ipc: Vec<Vec<Pt>>,
    ipc_curve: bool,
    odb: Vec<Vec<Pt>>,
    odb_curve: bool,
    ipc_skipped: Vec<&'static str>,
    odb_skipped: Vec<&'static str>,
}

fn check(name: &str, b: &Board) -> Checked {
    let i = ipc2581(b, &Variant::default(), &Default::default());
    let xml = String::from_utf8(i.bytes).unwrap();
    let (ipc, ipc_curve) = ipc_profile(&xml);
    let job = odbpp(b, &OdbOptions::default());
    let prof = job
        .files
        .iter()
        .find(|(n, _)| n.ends_with("/profile"))
        .expect("profile file");
    let (odb, odb_curve) = odb_profile(std::str::from_utf8(&prof.1).unwrap());
    // arcs are written exactly on valid boards – validity is checked on the vertices only when there is no curve
    if !ipc_curve {
        assert!(is_valid(&ipc), "{name}: IPC-2581 profile invalid: {ipc:?}");
    }
    if !odb_curve {
        assert!(is_valid(&odb), "{name}: ODB++ profile invalid: {odb:?}");
    }
    assert_eq!(
        ipc.len(),
        odb.len(),
        "{name}: contour count IPC-2581 vs ODB++"
    );
    // run 17: the Gerber profile layer and the drill map stroke the same (validated) profile: every straight
    // stroke's end points are profile vertices and every profile vertex is a stroke end point (µm grid)
    let um = |p: Pt| {
        (
            (p.x as f64 / 1e3).round() as i64,
            (p.y as f64 / 1e3).round() as i64,
        )
    };
    let verts: BTreeSet<(i64, i64)> = ipc.iter().flatten().map(|&p| um(p)).collect();
    let ends = |img: &LayerImage| -> (BTreeSet<(i64, i64)>, bool) {
        let mut set = BTreeSet::new();
        let mut arc = false;
        for p in &img.prims {
            match p {
                Prim::Line { a, b, .. } => {
                    set.insert(um(*a));
                    set.insert(um(*b));
                }
                Prim::Arc { .. } => arc = true,
                _ => {}
            }
        }
        (set, arc)
    };
    let prof_img = layer_image(b, OutLayer::Profile);
    let (pe, parc) = ends(&prof_img);
    assert_eq!(
        parc, ipc_curve,
        "{name}: profile layer arcs vs IPC-2581 curves"
    );
    if !ipc_curve {
        assert_eq!(
            pe, verts,
            "{name}: Gerber profile layer vs IPC-2581 profile"
        );
        // the job file's board size is the profile extent
        let job = gerber_job(b, &[], &Default::default());
        let j = String::from_utf8(job.bytes).unwrap();
        let num = |k: &str| -> f64 {
            let i = j.find("\"Size\"").unwrap();
            let i = i + j[i..].find(&format!("\"{k}\": ")).unwrap() + k.len() + 4;
            let e = i + j[i..]
                .find(|c: char| c != '.' && !c.is_ascii_digit())
                .unwrap();
            j[i..e].parse().unwrap()
        };
        let span = |f: fn(&(i64, i64)) -> i64| {
            let v: Vec<i64> = verts.iter().map(f).collect();
            (v.iter().max().unwrap() - v.iter().min().unwrap()) as f64 / 1e3
        };
        assert!(
            (num("X") - span(|p| p.0)).abs() < 0.0011 && (num("Y") - span(|p| p.1)).abs() < 0.0011,
            "{name}: job Size {} x {} vs profile",
            num("X"),
            num("Y")
        );
        let map = drill_map_image_with_legend(b);
        let (me, _) = ends(&map);
        assert!(
            verts.is_subset(&me),
            "{name}: drill map misses profile vertices"
        );
    }
    let prof_skipped: Vec<&'static str> = prof_img.skipped.keys().copied().collect();
    let mut ipc_keys: Vec<&'static str> = i.skipped.keys().copied().collect();
    ipc_keys.retain(|k| k.contains("outline") || k.contains("cut-out"));
    assert_eq!(prof_skipped, ipc_keys, "{name}: profile layer report");
    Checked {
        ipc,
        ipc_curve,
        odb,
        odb_curve,
        ipc_skipped: i.skipped.keys().copied().collect(),
        odb_skipped: job.skipped.keys().copied().collect(),
    }
}

fn reported(c: &Checked, what: &str) -> bool {
    c.ipc_skipped.iter().any(|k| k.contains(what)) && c.odb_skipped.iter().any(|k| k.contains(what))
}

#[test]
fn valid_board_unchanged() {
    // rounded rectangle (exact arcs) with a slot cut-out and a region cut-out
    let r = 2.0;
    let mut o = Contour::default();
    let corners = [
        (40.0 - r, 0.0, 40.0 - r, r),
        (40.0, 30.0 - r, 40.0 - r, 30.0 - r),
        (r, 30.0, r, 30.0 - r),
        (0.0, r, r, r),
    ];
    let starts = [(r, 0.0), (40.0, r), (40.0 - r, 30.0), (0.0, 30.0 - r)];
    for k in 0..4 {
        o.vertices.push(Vertex {
            p: Point::mm(starts[k].0, starts[k].1),
            arc: None,
        });
        o.vertices.push(Vertex {
            p: Point::mm(corners[k].0, corners[k].1),
            arc: Some(ArcEdge {
                center: Point::mm(corners[k].2, corners[k].3),
                ccw: true,
            }),
        });
    }
    let b = board(
        o,
        &[pts(&[(5.0, 5.0), (10.0, 5.0), (10.0, 8.0), (5.0, 8.0)])],
        &[pts(&[(20.0, 20.0), (25.0, 20.0), (25.0, 25.0)])],
    );
    let c = check("valid", &b);
    assert!(c.ipc_curve && c.odb_curve, "exact arcs kept");
    assert_eq!(c.ipc.len(), 3);
    assert!(
        c.ipc_skipped.is_empty() && c.odb_skipped.is_empty(),
        "{:?} {:?}",
        c.ipc_skipped,
        c.odb_skipped
    );
    // a plain rectangle with an inside cut-out: vertices exactly as given
    let b = board(
        pts(&[(0.0, 0.0), (30.0, 0.0), (30.0, 20.0), (0.0, 20.0)]),
        &[pts(&[(5.0, 5.0), (10.0, 5.0), (10.0, 8.0), (5.0, 8.0)])],
        &[],
    );
    let c = check("rect", &b);
    assert_eq!(c.ipc[0].len(), 4);
    assert_eq!(c.odb.len(), 2);
    assert!(c.ipc_skipped.is_empty());
}

#[test]
fn bow_tie_outline_rebuilt() {
    // figure eight: two triangles meeting at (20, 10) – two pieces, the larger is kept
    let b = board(
        pts(&[(0.0, 0.0), (30.0, 20.0), (30.0, 0.0), (0.0, 20.0)]),
        &[],
        &[],
    );
    let c = check("bow-tie", &b);
    assert!(reported(&c, "invalid board outline"), "{:?}", c.ipc_skipped);
    assert!(!c.ipc_curve && !c.odb_curve);
    assert_eq!(c.ipc.len(), 1);
    assert!(reported(&c, "largest"), "{:?}", c.ipc_skipped);
}

#[test]
fn crossing_and_overlapping_cutouts() {
    // cut-out crossing the right edge (becomes a notch), two overlapping cut-outs (merged into one hole),
    // a cut-out touching another one's edge, a two-point cut-out (dropped)
    let b = board(
        pts(&[(0.0, 0.0), (40.0, 0.0), (40.0, 30.0), (0.0, 30.0)]),
        &[
            pts(&[(35.0, 10.0), (45.0, 10.0), (45.0, 15.0), (35.0, 15.0)]),
            pts(&[(5.0, 5.0), (15.0, 5.0), (15.0, 10.0), (5.0, 10.0)]),
            pts(&[(10.0, 7.0), (20.0, 7.0), (20.0, 12.0), (10.0, 12.0)]),
            pts(&[(1.0, 1.0), (2.0, 2.0)]),
        ],
        &[pts(&[
            (20.0, 20.0),
            (25.0, 20.0),
            (25.0, 25.0),
            (20.0, 25.0),
        ])],
    );
    let c = check("cutouts", &b);
    assert!(reported(&c, "invalid board outline"), "{:?}", c.ipc_skipped);
    assert!(reported(&c, "cut-out without area"), "{:?}", c.ipc_skipped);
    // outer with notch + merged hole + region hole
    assert_eq!(c.ipc.len(), 3, "{:?}", c.ipc);
    assert!(c.ipc[0].len() >= 8, "notch in the outline: {:?}", c.ipc[0]);
    assert!(
        c.ipc[0].iter().all(|p| p.x <= 40_000_000),
        "nothing beyond the old edge"
    );
    assert_eq!(c.odb.len(), 3);
}

#[test]
fn cutout_outside_board_dropped_and_spike() {
    // outline with a spike folding back along an edge + a cut-out completely outside
    let b = board(
        pts(&[
            (0.0, 0.0),
            (30.0, 0.0),
            (20.0, 0.0),
            (20.0, 20.0),
            (0.0, 20.0),
        ]),
        &[pts(&[(50.0, 5.0), (55.0, 5.0), (55.0, 8.0)])],
        &[],
    );
    let c = check("spike", &b);
    assert!(reported(&c, "invalid board outline"), "{:?}", c.ipc_skipped);
    assert_eq!(c.ipc.len(), 1, "outside cut-out removed: {:?}", c.ipc);
    assert!(
        c.ipc[0].iter().all(|p| p.x <= 20_000_000),
        "spike removed: {:?}",
        c.ipc[0]
    );
}
