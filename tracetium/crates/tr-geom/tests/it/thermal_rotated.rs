//! Thermal reliefs on rotated pads against a point oracle (run 48).
//!
//! `pour_props.rs` checks the thermal report's fast path against its own
//! overlay reference; this test checks the relief geometry itself on pads of
//! every rotation (rounded / chamfered rectangles, octagons, circles) with
//! random spoke counts, widths, angles and gaps, each pad alone in a 4 mm
//! cell of a solid zone (no other obstacle):
//!
//! * the thermal report finds every spoke connected;
//! * air gap: a point closer to the pad than `gap − band` and farther than
//!   `spoke_hw + band` from every spoke axis (the ray from the spoke centre)
//!   is no copper;
//! * spokes: a point on each spoke axis, `gap / 2` beyond the pad edge, is
//!   copper (the spoke leaves at a board-absolute angle, run 48 probe P6;
//!   with `SpokeFrame::Pad` at the angle plus the pad's rotation, run 49 –
//!   round pads get a random rotation of their own, invisible in the shape);
//! * beyond the ring (`gap + band` from the pad, still inside the cell) all
//!   is copper;
//! * the pad itself is copper (the pour covers it: pad ∪ spokes connected).

use tr_geom::board::{GeomBoard, Kind, Obj};
use tr_geom::boolean;
use tr_geom::dist::{distance, point_in_rings};
use tr_geom::drc::UniformClearance;
use tr_geom::index::LayerMask;
use tr_geom::pour::{pour, PadConnect, PourOpts, SpokeFrame, Zone};
use tr_geom::shape::*;
use tr_geom::synth::Rng;
use tr_geom::tiled::TiledPour;
use tr_model::NetId;

const ZNET: NetId = NetId(1);
const CELL: Coord = 4 * MM;

fn rand_pad(r: &mut Rng, c: Pt) -> Shape {
    let rot = r.range(0, 3599) as f64 / 10.0;
    match r.range(0, 3) {
        0 | 1 => {
            let (hx, hy) = (r.range(200, 900) * UM, r.range(200, 900) * UM);
            let corner = match r.range(0, 2) {
                0 => Corner::Sharp,
                1 => Corner::Round(r.range(20, 300) * UM),
                _ => Corner::Chamfer(r.range(20, 300) * UM),
            };
            Shape::Rect {
                c,
                hx,
                hy,
                rot_deg: rot,
                corner,
            }
        }
        2 => Shape::Octagon {
            c,
            hx: r.range(250, 800) * UM,
            hy: r.range(250, 800) * UM,
            rot_deg: rot,
        },
        _ => Shape::Circle {
            c,
            r: r.range(200, 800) * UM,
        },
    }
}

fn centre(s: &Shape) -> Pt {
    match s {
        Shape::Rect { c, .. } | Shape::Octagon { c, .. } | Shape::Circle { c, .. } => *c,
        _ => unreachable!(),
    }
}

/// Distance from `p` to the ray from `c` in direction `(ux, uy)` (unit).
fn ray_dist(p: Pt, c: Pt, ux: f64, uy: f64) -> f64 {
    let (dx, dy) = ((p.x - c.x) as f64, (p.y - c.y) as f64);
    let t = dx * ux + dy * uy;
    if t <= 0.0 {
        dx.hypot(dy)
    } else {
        (dx * uy - dy * ux).abs()
    }
}

fn dist_pt(s: &Shape, p: Pt) -> f64 {
    distance(s, &Shape::Circle { c: p, r: 0 })
}

fn pad_rot(s: &Shape) -> Option<f64> {
    match s {
        Shape::Rect { rot_deg, .. } | Shape::Octagon { rot_deg, .. } => Some(*rot_deg),
        _ => None,
    }
}

#[test]
fn rotated_pad_reliefs_match_the_point_oracle() {
    run(SpokeFrame::Board, 0x7e2a_1ef5);
}

#[test]
fn pad_frame_spokes_turn_with_the_pad() {
    run(SpokeFrame::Pad, 0x5b0c_93d1);
}

fn run(frame: SpokeFrame, seed: u64) {
    let mut r = Rng::new(seed);
    let (mut pads_total, mut samples, mut gap_pts, mut spoke_pts) =
        (0usize, 0usize, 0usize, 0usize);
    for case in 0..40 {
        let n = 4; // 4 × 4 cells
        let half = n as Coord * CELL / 2;
        let tol = r.range(1, 5) * UM;
        let mut objs = Vec::new();
        let mut modes = Vec::new();
        // pad overrides carry gap / width / count; the angle is the pour's
        // (`connect_mode`, from the polygon connect rule)
        let angle = r.range(0, 3599) as f64 / 10.0;
        for i in 0..n * n {
            let c = Pt::new(
                -half + CELL / 2 + (i % n) as Coord * CELL,
                -half + CELL / 2 + (i / n) as Coord * CELL,
            );
            let shape = rand_pad(&mut r, c);
            let mode = PadConnect::Thermal {
                gap: r.range(150, 450) * UM,
                spoke_hw: r.range(80, 200) * UM,
                spokes: [1, 2, 3, 4, 6, 8][r.range(0, 5) as usize],
                angle_deg: angle,
            };
            let mut o = Obj::single(i as u64, Kind::Pad, LayerMask::single(0), Some(ZNET), shape);
            o.smd = r.chance(0.5);
            o.connect = Some(mode);
            o.rot_deg = pad_rot(o.shape()).unwrap_or_else(|| r.range(0, 3599) as f64 / 10.0);
            objs.push(o);
            modes.push(mode);
        }
        let b = GeomBoard::new(1, BBox::around(Pt::new(0, 0), half + MM, half + MM), objs);
        let zone = Zone::from_poly(
            &Poly {
                outer: vec![
                    Pt::new(-half, -half),
                    Pt::new(half, -half),
                    Pt::new(half, half),
                    Pt::new(-half, half),
                ],
                holes: vec![],
            },
            tol,
        );
        let opts = PourOpts {
            tol,
            remove_islands: true,
            relief_angles: tr_geom::pour::ReliefAngles::all(angle),
            spoke_frame: frame,
            ..PourOpts::default()
        };
        let rule = UniformClearance(200 * UM);
        let res = pour(&b, 0, Some(ZNET), &zone, &rule, &opts);
        let rings: Vec<Vec<Pt>> = res
            .copper
            .iter()
            .flatten()
            .map(|c| c.iter().map(|p| boolean::pt(*p)).collect())
            .collect();
        let tp = TiledPour::new(&b, 0, Some(ZNET), &zone, &rule, &opts, r.range(2, 6) * MM);
        let report = tp.thermal_report(&b);
        assert_eq!(report.len(), n * n, "case {case}: one relief per pad");
        for t in &report {
            assert!(
                !t.starved(),
                "case {case}: pad {} has {} / {} spokes connected ({:?}, {:?})",
                t.id,
                t.connected,
                t.expected,
                b.get(t.id).unwrap().shape(),
                modes[t.id as usize]
            );
        }
        let band = (3 * tol + 2 * UM) as f64;
        for (i, mode) in modes.iter().enumerate() {
            let PadConnect::Thermal {
                gap,
                spoke_hw,
                spokes,
                angle_deg,
            } = *mode
            else {
                unreachable!()
            };
            let o = b.get(i as u64).unwrap();
            let sh = o.shape();
            let c = centre(sh);
            let turn = if frame == SpokeFrame::Pad {
                o.rot_deg
            } else {
                0.0
            };
            let dirs: Vec<(f64, f64)> = (0..spokes)
                .map(|k| {
                    let a = (angle_deg + turn + 360.0 * k as f64 / spokes as f64).to_radians();
                    (a.cos(), a.sin())
                })
                .collect();
            // the pad is copper
            assert!(
                point_in_rings(c, &rings),
                "case {case}: pad {i} centre is no copper"
            );
            // spokes: gap / 2 beyond the pad edge along each axis
            for &(ux, uy) in &dirs {
                let mut t = 0.0f64;
                let p = loop {
                    let p = Pt::new(
                        c.x + (t * ux).round() as Coord,
                        c.y + (t * uy).round() as Coord,
                    );
                    if dist_pt(sh, p) >= gap as f64 / 2.0 {
                        break p;
                    }
                    t += (5 * UM) as f64;
                };
                spoke_pts += 1;
                assert!(point_in_rings(p, &rings), "case {case}: pad {i} ({sh:?}), spoke dir ({ux:.3}, {uy:.3}) has no copper at {p:?}, mode {mode:?}");
            }
            // random points around the pad
            for _ in 0..300 {
                let p = Pt::new(
                    c.x + r.range(-CELL / 2 + 50 * UM, CELL / 2 - 50 * UM),
                    c.y + r.range(-CELL / 2 + 50 * UM, CELL / 2 - 50 * UM),
                );
                let d = dist_pt(sh, p);
                if d == 0.0 {
                    continue;
                }
                samples += 1;
                let on_spoke = dirs
                    .iter()
                    .any(|&(ux, uy)| ray_dist(p, c, ux, uy) <= spoke_hw as f64 + band);
                let inside = point_in_rings(p, &rings);
                if d < gap as f64 - band && d > band && !on_spoke {
                    gap_pts += 1;
                    assert!(!inside, "case {case}: pad {i} ({sh:?}): copper in the air gap at {p:?} ({:.1} µm from the pad), mode {mode:?}", d / UM as f64);
                } else if d > gap as f64 + band {
                    assert!(inside, "case {case}: pad {i} ({sh:?}): no copper at {p:?} ({:.1} µm from the pad, beyond the ring), mode {mode:?}", d / UM as f64);
                }
            }
        }
        pads_total += n * n;
    }
    println!("rotated reliefs ({frame:?} frame): {pads_total} pads, {spoke_pts} spoke points, {samples} samples ({gap_pts} in air gaps)");
    assert!(gap_pts > 10_000 && spoke_pts > 2_000);
}
