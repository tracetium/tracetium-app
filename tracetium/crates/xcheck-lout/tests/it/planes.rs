#![allow(clippy::type_complexity)]
//! tr-geom plane copper == LOUT plane image (within `EPS`) on synthetic boards.

use tr_geom::boolean::Shapes;
use tr_geom::plane::{PlaneCache, PlaneOpts};
use tr_geom::shape::{MM, UM};
use tr_geom::synth::{generate, GenSpec, Rng};
use tr_geom_xcheck_lout::{compare, image_copper, Diff};
use tr_model::*;
use tr_out::image::{layer_image, OutLayer};

const MIL: Coord = tr_model::units::UNITS_PER_MIL;
/// Allowed disagreement: chord tolerances (1 µm tr-geom, 0.25 µm here, LOUT
/// exact arcs) and nm rounding.
const EPS: Coord = 3 * UM;

fn make_plane(b: &mut BoardBuilder, layer: u8, net: &str) {
    let mut st = b.board().stackup().clone();
    for e in st.entries.iter_mut() {
        if let StackEntry::Copper {
            index,
            kind,
            plane_net,
            ..
        } = e
        {
            if *index == layer {
                *kind = CopperKind::Plane;
                *plane_net = Some(net.to_string());
            }
        }
    }
    b.stackup(st);
}

pub fn diffs(b: &Board, layer: u8) -> (Vec<Diff>, f64) {
    let pc = PlaneCache::build(b, PlaneOpts::default());
    let mine: Shapes = pc.layer(layer).expect("plane layer").merged();
    let img = layer_image(b, OutLayer::Copper(layer));
    let theirs = image_copper(&img).expect("supported image");
    (compare(&mine, &theirs, EPS), tr_geom::boolean::area(&mine))
}

fn show(case: &str, d: &[Diff]) -> String {
    let mut s = format!("{case}: {} disagreements\n", d.len());
    for x in d.iter().take(12) {
        s += &format!(
            "  {} at ({:.3}, {:.3})–({:.3}, {:.3}) mm, area {:.1} µm²\n",
            if x.only_in_a {
                "tr-geom only"
            } else {
                "LOUT only"
            },
            x.bbox.min.x as f64 / MM as f64,
            x.bbox.min.y as f64 / MM as f64,
            x.bbox.max.x as f64 / MM as f64,
            x.bbox.max.y as f64 / MM as f64,
            x.area / (UM * UM) as f64
        );
    }
    s
}

/// 4 layers, 20 × 20 mm, L1 = GND plane.
fn small() -> (BoardBuilder, NetId, NetId) {
    let mut b = Board::builder(4, 16 * MM / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(20 * MM, 20 * MM)));
    let gnd = b.net("GND");
    let sig = b.net("SIG");
    make_plane(&mut b, 1, "GND");
    (b, gnd, sig)
}

#[test]
fn empty_plane() {
    let (b, _, _) = small();
    let (d, a) = diffs(b.board(), 1);
    assert!(a > 0.0);
    assert!(d.is_empty(), "{}", show("empty", &d));
}

#[test]
fn isolated_holes_and_split_line() {
    let (mut b, gnd, sig) = small();
    // other-net via, unnetted via, NPTH, GND relief via, GND TH pad
    b.add_via(
        Point::new(4 * MM, 4 * MM),
        6 * MM / 10,
        3 * MM / 10,
        Some(sig),
    );
    b.add_via(Point::new(8 * MM, 4 * MM), 6 * MM / 10, 3 * MM / 10, None);
    b.add_th_pad(
        None,
        "M",
        Point::new(12 * MM, 4 * MM),
        PadShape::round(3 * MM),
        Hole::round(2 * MM, false),
        None,
    );
    b.add_via(
        Point::new(4 * MM, 14 * MM),
        6 * MM / 10,
        3 * MM / 10,
        Some(gnd),
    );
    b.add_th_pad(
        None,
        "1",
        Point::new(14 * MM, 14 * MM),
        PadShape::round(17 * MM / 10),
        Hole::round(MM, true),
        Some(gnd),
    );
    b.add_track(
        Layer::Copper(1),
        Point::new(MM, 9 * MM),
        Point::new(19 * MM, 10 * MM),
        20 * MIL,
        None,
    );
    let (d, _) = diffs(b.board(), 1);
    assert!(d.is_empty(), "{}", show("isolated", &d));
}

/// The comparison is not vacuous: an image of a board with one via more
/// differs exactly around that via.
#[test]
fn negative_control_detects_a_missing_anti_pad() {
    let (mut b, _, sig) = small();
    let pc = PlaneCache::build(b.board(), PlaneOpts::default());
    let mine = pc.layer(1).unwrap().merged();
    b.add_via(
        Point::new(10 * MM, 10 * MM),
        6 * MM / 10,
        3 * MM / 10,
        Some(sig),
    );
    let theirs = image_copper(&layer_image(b.board(), OutLayer::Copper(1))).unwrap();
    let d = compare(&mine, &theirs, EPS);
    assert_eq!(d.len(), 1, "{}", show("control", &d));
    assert!(d[0].only_in_a);
    let c = d[0].bbox;
    assert!(
        (c.min.x + c.max.x) / 2 - 10 * MM < 10 * UM && (c.min.y + c.max.y) / 2 - 10 * MM < 10 * UM
    );
}

/// Relief rings of the plane on `layer`: (centre, inner radius, spoke width).
fn reliefs(b: &Board, layer: u8) -> Vec<(Point, Coord, Coord)> {
    reliefs_full(b, layer)
        .into_iter()
        .map(|r| (r.0, r.1, r.2))
        .collect()
}

/// (centre, inner radius, spoke width, outer radius).
fn reliefs_full(b: &Board, layer: u8) -> Vec<(Point, Coord, Coord, Coord)> {
    let net = tr_out::plane::plane_net(b, layer);
    let ids: Vec<ObjectId> = b
        .vias()
        .iter()
        .map(|v| ObjectId(v.id.0))
        .chain(b.pads().iter().map(|p| ObjectId(p.id.0)))
        .collect();
    ids.into_iter()
        .filter_map(|id| tr_geom::plane::cut_info(b, id, layer, net, &PlaneOpts::default())?.1)
        .map(|r| {
            let bb = r.hole.bbox();
            let c = Point::new((bb.min.x + bb.max.x) / 2, (bb.min.y + bb.max.y) / 2);
            (
                c,
                (bb.max.x - bb.min.x) / 2 + r.expansion,
                r.conductor_width,
                (bb.max.x - bb.min.x) / 2 + r.expansion + r.air_gap,
            )
        })
        .collect()
}

/// KNOWN DIFFERENCE 2 (reported to LOUT): LOUT strokes a spoke from exactly
/// the inner ring radius outward, so where the spoke edge meets the inner
/// circle (at lateral offset w/2 the circle is at sqrt(r_in² − w²/4) < r_in)
/// a sliver of the air gap stays uncovered – a notch at each inner spoke
/// corner, depth r_in − sqrt(r_in² − w²/4) (≈ 20 µm for w = 0.3 mm,
/// r_in = 0.6 mm). tr-geom's spoke is a rectangle through the whole ring.
/// The notch lies in the ring, inside |x| < r_in along the spoke, so its
/// radius is at most sqrt(r_in² + w²/4).
/// True if `d` is such a notch: tr-geom-only, small, at a relief's inner radius.
fn inner_notch(rel: &[(Point, Coord, Coord)], d: &Diff) -> bool {
    let c = Point::new(
        (d.bbox.min.x + d.bbox.max.x) / 2,
        (d.bbox.min.y + d.bbox.max.y) / 2,
    );
    d.only_in_a
        && rel.iter().any(|&(o, r_in, w)| {
            let dist = ((c.x - o.x) as f64).hypot((c.y - o.y) as f64);
            dist <= (r_in as f64).hypot(w as f64 / 2.0) + EPS as f64
                && dist >= (r_in - w / 2 - EPS) as f64
                && d.area <= (w as f64 / 2.0).powi(2)
        })
}

/// Largest reach of a hole's plane cut beyond the hole edge over every rule
/// set `build_case` makes (expansion 25 + gap 15 mil; clearance ≤ 30 mil).
const REACH: Coord = 41 * MIL;

/// A random plane board. `separated`: every hole cut (anti-pad / relief) keeps
/// clear of every other cut, the split lines, fills, cut-outs and the
/// pulled-back edge, so the two images must agree everywhere.
fn build_case(r: &mut Rng, case: u32, separated: bool) -> BoardBuilder {
    let (mut b, gnd, sig) = small();
    match case % 4 {
        1 => {
            b.add_rule(
                "D",
                1,
                Scope::All,
                Scope::All,
                RuleKind::PlaneConnect {
                    style: ConnectStyle::Direct,
                },
            );
        }
        2 => {
            b.add_rule(
                "PC",
                1,
                Scope::All,
                Scope::All,
                RuleKind::PlaneClearance {
                    gap: r.range(5, 30) * MIL,
                },
            );
        }
        3 => {
            let ang = [0.0, 45.0, 30.0][r.range(0, 2) as usize];
            b.add_rule(
                "PCF",
                1,
                Scope::All,
                Scope::All,
                RuleKind::PlaneConnectFull {
                    pad: ConnectStyle::Relief {
                        conductor_width: r.range(8, 15) * MIL,
                        entries: [2, 4][r.range(0, 1) as usize],
                        air_gap: r.range(8, 15) * MIL,
                    },
                    via: ConnectStyle::Relief {
                        conductor_width: r.range(8, 15) * MIL,
                        entries: 4,
                        air_gap: r.range(8, 15) * MIL,
                    },
                    pad_expansion: r.range(5, 25) * MIL,
                    via_expansion: r.range(5, 25) * MIL,
                    relief_angle: Some(ang),
                },
            );
        }
        _ => {}
    }
    // obstacles drawn on the plane layer (tr-geom shapes for the separation test)
    let mut drawn: Vec<tr_geom::shape::Shape> = Vec::new();
    if r.chance(0.5) {
        let (a, e, w) = (
            Point::new(r.range(MM, 19 * MM), MM),
            Point::new(r.range(MM, 19 * MM), 19 * MM),
            r.range(5, 30) * MIL,
        );
        b.add_track(Layer::Copper(1), a, e, w, None);
        drawn.push(tr_geom::shape::Shape::Capsule { a, b: e, hw: w / 2 });
    }
    if r.chance(0.4) {
        let (rad, s0, s1) = (
            r.range(3, 8) * MM,
            r.range(0, 90) as f64,
            r.range(120, 300) as f64,
        );
        b.add_arc(
            Layer::Copper(1),
            Point::new(10 * MM, 10 * MM),
            rad,
            s0,
            s1,
            15 * MIL,
            None,
        );
        drawn.push(tr_geom::shape::Shape::Arc {
            c: Point::new(10 * MM, 10 * MM),
            radius: rad,
            start_deg: s0,
            sweep_deg: s1 - s0,
            hw: 15 * MIL / 2,
        });
    }
    let rect = |lo: Point, hi: Point| tr_geom::shape::Shape::Rect {
        c: Point::new((lo.x + hi.x) / 2, (lo.y + hi.y) / 2),
        hx: (hi.x - lo.x) / 2,
        hy: (hi.y - lo.y) / 2,
        rot_deg: 0.0,
        corner: tr_geom::shape::Corner::Sharp,
    };
    if r.chance(0.3) {
        b.add_fill(
            Layer::Copper(1),
            Point::new(2 * MM, 2 * MM),
            Point::new(5 * MM, 4 * MM),
            0.0,
            None,
        );
        drawn.push(rect(Point::new(2 * MM, 2 * MM), Point::new(5 * MM, 4 * MM)));
    }
    if r.chance(0.3) {
        let c = Point::new(r.range(5, 15) * MM, r.range(5, 15) * MM);
        let hi = Point::new(c.x + 2 * MM, c.y + 3 * MM);
        b.add_cutout(Contour::rect(Rect::new(c, hi)));
        // the plane is pulled back from cut-out edges too
        drawn.push(rect(
            Point::new(c.x - 20 * MIL, c.y - 20 * MIL),
            Point::new(hi.x + 20 * MIL, hi.y + 20 * MIL),
        ));
    }
    let mut holes: Vec<(Point, Coord)> = Vec::new();
    for _ in 0..r.range(8, 30) {
        let net = match r.range(0, 2) {
            0 => Some(gnd),
            1 => Some(sig),
            _ => None,
        };
        let via = r.chance(0.7);
        let h = if via {
            r.range(2, 5) * MM / 10
        } else {
            r.range(6, 15) * MM / 10
        };
        let reach = h / 2 + REACH + 50 * UM;
        let mut p = Point::new(r.range(2 * MM, 18 * MM), r.range(2 * MM, 18 * MM));
        if separated {
            let ok = |p: Point| {
                let edge = 20 * MIL + reach;
                p.x > edge
                    && p.y > edge
                    && p.x < 20 * MM - edge
                    && p.y < 20 * MM - edge
                    && holes.iter().all(|(q, rq)| {
                        (((p.x - q.x) as f64).hypot((p.y - q.y) as f64)) > (reach + rq) as f64
                    })
                    && drawn.iter().all(|s| {
                        tr_geom::dist::distance(
                            s,
                            &tr_geom::shape::Shape::Circle { c: p, r: reach },
                        ) > 0.0
                    })
            };
            let mut tries = 0;
            while !ok(p) && tries < 200 {
                p = Point::new(r.range(2 * MM, 18 * MM), r.range(2 * MM, 18 * MM));
                tries += 1;
            }
            if tries == 200 {
                continue;
            }
        }
        holes.push((p, reach));
        if via {
            b.add_via(p, 6 * MM / 10, h, net);
        } else {
            b.add_th_pad(
                None,
                "P",
                p,
                PadShape::round(h + MM / 2),
                Hole::round(h, net.is_some()),
                net,
            );
        }
    }
    b
}

/// Every hole cut alone: anti-pad sizes, relief expansion / gap / spoke
/// width, count and angle, pull-back, split lines, arcs, fills, cut-outs,
/// NPTH all agree.
#[test]
fn random_boards_separated_cuts_agree() {
    let mut r = Rng::new(31);
    let mut failures = String::new();
    let mut holes = 0;
    let mut notches = 0;
    for case in 0..32 {
        let b = build_case(&mut r, case, true);
        holes += b.board().vias().len() + b.board().pads().len();
        let (d, _) = diffs(b.board(), 1);
        let rel = reliefs(b.board(), 1);
        let (n, d): (Vec<Diff>, Vec<Diff>) = d.into_iter().partition(|x| inner_notch(&rel, x));
        notches += n.len();
        if !d.is_empty() {
            failures += &show(&format!("case {case}"), &d);
            failures += &near(b.board(), &d[0]);
        }
    }
    eprintln!("separated cuts: {holes} holes, {notches} inner spoke notches (known difference 2)");
    assert!(holes > 300, "only {holes} holes placed");
    assert!(failures.is_empty(), "{failures}");
}

/// KNOWN DIFFERENCE (reported to LOUT): where a thermal relief overlaps
/// another cut, LOUT paints the relief spokes dark after all clears, so a
/// spoke is drawn across the other hole's anti-pad (other net: plane copper
/// inside the anti-pad – a clearance violation in the Gerber) or across a
/// neighbouring relief's air gap. tr-geom treats each relief as a clear
/// ring-with-gaps (the thermal-flash reading of a negative plane), so other
/// cuts stay clear. This test pins the difference: every disagreement is
/// LOUT-only copper. When LOUT clips spokes, the count drops to 0 and this
/// test should become an equality test.
#[test]
fn interacting_cuts_known_difference() {
    let mut r = Rng::new(31);
    let (mut lout_only, mut geom_only, mut tangent) = (0, 0, 0);
    for case in 0..24 {
        let b = build_case(&mut r, case, false);
        let (d, _) = diffs(b.board(), 1);
        let rel = reliefs(b.board(), 1);
        for x in &d {
            if x.only_in_a {
                // run 15: hairline lenses (< 1 µm²) where two cuts almost touch
                // (an anti-pad and an arc cut ~1 µm apart): tr-geom's cuts
                // contain the true shapes (props), so the hairline is real
                // copper between them; LOUT's polygonized flashes overlap
                // there. Seen once after round obstacles became RefEDA's
                // N-gons (multiple of 8 vertices).
                if x.area < (UM * UM) as f64 {
                    tangent += 1;
                } else if !inner_notch(&rel, x) {
                    geom_only += 1;
                    eprintln!(
                        "{}{}{:?}",
                        show(&format!("case {case}"), std::slice::from_ref(x)),
                        near(b.board(), x),
                        rel.iter()
                            .filter(|r| (r.0.x - x.bbox.min.x).abs() < MM
                                && (r.0.y - x.bbox.min.y).abs() < MM)
                            .collect::<Vec<_>>()
                    );
                }
            } else {
                lout_only += 1
            }
        }
    }
    eprintln!("interacting cuts: {lout_only} LOUT-only, {geom_only} tr-geom-only pieces, {tangent} hairline lenses");
    assert!(tangent <= 2, "{tangent} hairline lenses");
    assert_eq!(geom_only, 0);
    assert!(
        lout_only > 0,
        "LOUT now clips spokes: turn this into an equality test"
    );
}

/// The smallest example of the difference: a GND via whose relief spoke
/// points into the anti-pad of a SIG via 0.75 mm away on the 45° diagonal.
#[test]
fn spoke_into_other_net_anti_pad() {
    let (mut b, gnd, sig) = small();
    b.add_via(
        Point::new(10 * MM, 10 * MM),
        6 * MM / 10,
        3 * MM / 10,
        Some(gnd),
    );
    // 0.53 mm in x and y = 0.75 mm
    let sig_at = Point::new(10 * MM + 53 * MM / 100, 10 * MM + 53 * MM / 100);
    b.add_via(sig_at, 6 * MM / 10, 3 * MM / 10, Some(sig));
    let (d, _) = diffs(b.board(), 1);
    eprintln!("{}", show("spoke", &d));
    assert!(!d.is_empty() && d.iter().all(|x| !x.only_in_a));
    // the LOUT-only copper lies inside the SIG via's anti-pad
    // (hole/2 + 20 mil default plane clearance around it)
    let sig_ap = 15 * MM / 100 + 20 * MIL;
    assert!(d.iter().any(|x| {
        let c = Point::new(
            (x.bbox.min.x + x.bbox.max.x) / 2,
            (x.bbox.min.y + x.bbox.max.y) / 2,
        );
        ((c.x - sig_at.x) as f64).hypot((c.y - sig_at.y) as f64) < sig_ap as f64
    }));
}

/// Holes near a disagreement (diagnostics).
fn near(b: &Board, d: &Diff) -> String {
    let c = Point::new(
        (d.bbox.min.x + d.bbox.max.x) / 2,
        (d.bbox.min.y + d.bbox.max.y) / 2,
    );
    let mut s = String::new();
    let netn = |n: Option<NetId>| {
        n.and_then(|n| b.net(n))
            .map_or("-".to_string(), |n| n.name.clone())
    };
    for v in b.vias().iter() {
        let dd = ((v.position.x - c.x) as f64).hypot((v.position.y - c.y) as f64) / MM as f64;
        if dd < 2.0 {
            s += &format!(
                "    via at ({:.3},{:.3}) hole {:.2} net {} dist {dd:.3}\n",
                v.position.x as f64 / MM as f64,
                v.position.y as f64 / MM as f64,
                v.hole as f64 / MM as f64,
                netn(v.net)
            );
        }
    }
    for p in b.pads().iter() {
        let dd = ((p.position.x - c.x) as f64).hypot((p.position.y - c.y) as f64) / MM as f64;
        if dd < 2.0 {
            s += &format!(
                "    pad at ({:.3},{:.3}) hole {:?} net {} dist {dd:.3}\n",
                p.position.x as f64 / MM as f64,
                p.position.y as f64 / MM as f64,
                p.hole
                    .as_ref()
                    .map(|h| (h.diameter as f64 / MM as f64, h.plated)),
                netn(p.net)
            );
        }
    }
    s
}

/// The budget board (100 × 100 mm, 840 drills) with L1 as GND plane: every
/// disagreement is one of the two known spoke differences – tr-geom-only
/// inner notches, LOUT-only copper inside some relief's outer radius.
#[test]
fn budget_board_plane_differences_are_spoke_only() {
    let s = generate(&GenSpec::budget());
    let mut b = BoardBuilder::from_board(s.board);
    let l1: Vec<TrackId> = b
        .board()
        .tracks()
        .iter()
        .filter(|t| t.layer == Layer::Copper(1))
        .map(|t| t.id)
        .collect();
    for t in l1 {
        b.remove(t);
    }
    make_plane(&mut b, 1, "GND");
    let t0 = std::time::Instant::now();
    let (d, a) = diffs(b.board(), 1);
    let el = t0.elapsed();
    let rel = reliefs_full(b.board(), 1);
    let notch_rel: Vec<_> = rel.iter().map(|r| (r.0, r.1, r.2)).collect();
    let in_relief = |x: &Diff| {
        let c = Point::new(
            (x.bbox.min.x + x.bbox.max.x) / 2,
            (x.bbox.min.y + x.bbox.max.y) / 2,
        );
        rel.iter().any(|&(o, _, w, r_out)| {
            (((c.x - o.x) as f64).hypot((c.y - o.y) as f64)) <= (r_out + w / 2 + EPS) as f64
        })
    };
    let notches = d.iter().filter(|x| inner_notch(&notch_rel, x)).count();
    let spokes = d.iter().filter(|x| !x.only_in_a && in_relief(x)).count();
    // copper lenses narrower than the chord tolerances where two cuts almost
    // touch: exact arcs (LOUT) keep a µm sliver, circumscribed polygons
    // (tr-geom obstacles) do not
    let sliver = |x: &Diff| {
        x.bbox.max.x - x.bbox.min.x <= 3 * EPS
            && x.bbox.max.y - x.bbox.min.y <= 3 * EPS
            && x.area <= (EPS * EPS) as f64
    };
    let slivers = d.iter().filter(|x| sliver(x)).count();
    let other: Vec<Diff> = d
        .iter()
        .filter(|x| !inner_notch(&notch_rel, x) && !(!x.only_in_a && in_relief(x)) && !sliver(x))
        .cloned()
        .collect();
    eprintln!(
        "budget plane board: {} reliefs, plane {:.0} mm², {notches} notches, {spokes} LOUT-only spoke pieces, {slivers} µm slivers, {} other, compare {el:?}",
        rel.len(),
        a / (MM * MM) as f64,
        other.len()
    );
    assert!(other.is_empty(), "{}", show("budget", &other));
}
