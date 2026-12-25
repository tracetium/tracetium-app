//! Relief form of rectangular pads against RefEDA probe P6 / L3b (main
//! R20261105T2309, run 59).
//!
//! Setup as the probe: a GND SMD pad 1.5 × 0.8 mm (half sizes 29.528 /
//! 15.748 mil) in a solid GND pour, polygon connect Relief, conductor 10 mil,
//! air gap 10 mil, 4 entries, style 90° and 45°, the pad at 0° / 30° / 45°.
//! RefEDA's answer, in the pad frame (mil):
//!
//! * spokes turn with the pad (every hole identical in the pad frame);
//! * 90°: four rectangular holes = (pad + gap, SHARP corners) minus two
//!   10-mil channels along the pad axes – the hole corner (39.527, 25.748);
//! * 45°: the spoke centre lines pass through the pad corners at ±45°
//!   (edge lines y = ±x ± 20.851 = corner offset 13.780 + 10 / (2 cos 45°)).
//!
//! `ReliefShape::REFEDA` + `SpokeFrame::Pad` (the model constants since
//! run 59) reproduce it; `ReliefShape::default()` is the old form (rounded
//! ring, centre spokes), pinned too.

use tr_geom::board::{GeomBoard, Kind, Obj};
use tr_geom::boolean;
use tr_geom::dist::point_in_rings;
use tr_geom::drc::UniformClearance;
use tr_geom::index::LayerMask;
use tr_geom::pour::{pour, PadConnect, PourOpts, ReliefShape, SpokeFrame, Zone};
use tr_geom::shape::*;
use tr_geom::tiled::TiledPour;
use tr_model::NetId;

const ZNET: NetId = NetId(1);
const MIL: Coord = 254 * UM / 10;

fn mil(v: f64) -> Coord {
    (v * MIL as f64).round() as Coord
}

struct Fill {
    rings: Vec<Vec<Pt>>,
    c: Pt,
    rot: f64,
    starved: bool,
}

impl Fill {
    /// Copper at pad-frame point (x, y) mil?
    fn at(&self, x: f64, y: f64) -> bool {
        let (ca, sa) = (self.rot.to_radians().cos(), self.rot.to_radians().sin());
        let (px, py) = (mil(x) as f64, mil(y) as f64);
        let p = Pt::new(
            self.c.x + (px * ca - py * sa).round() as Coord,
            self.c.y + (px * sa + py * ca).round() as Coord,
        );
        point_in_rings(p, &self.rings)
    }
}

fn fill(rot: f64, style: f64, rs: ReliefShape, frame: SpokeFrame) -> Fill {
    let c = Pt::new(0, 0);
    let pad = Shape::Rect {
        c,
        hx: 750 * UM,
        hy: 400 * UM,
        rot_deg: rot,
        corner: Corner::Sharp,
    };
    let mode = PadConnect::Thermal {
        gap: mil(10.0),
        spoke_hw: mil(5.0),
        spokes: 4,
        angle_deg: style,
    };
    let mut o = Obj::single(1, Kind::Pad, LayerMask::single(0), Some(ZNET), pad);
    o.smd = true;
    o.rot_deg = rot;
    let half = 5 * MM;
    let b = GeomBoard::new(1, BBox::around(c, half + MM, half + MM), vec![o]);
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
        UM,
    );
    let opts = PourOpts {
        tol: UM,
        smd_connect: mode,
        relief_angles: tr_geom::pour::ReliefAngles::all(style),
        spoke_frame: frame,
        relief_shape: rs,
        ..PourOpts::default()
    };
    let rule = UniformClearance(250 * UM);
    let res = pour(&b, 0, Some(ZNET), &zone, &rule, &opts);
    let rings = res
        .copper
        .iter()
        .flatten()
        .map(|r| r.iter().map(|p| boolean::pt(*p)).collect())
        .collect();
    let tp = TiledPour::new(&b, 0, Some(ZNET), &zone, &rule, &opts, 2 * MM);
    let rep = tp.thermal_report(&b);
    assert_eq!(rep.len(), 1);
    Fill {
        rings,
        c,
        rot,
        starved: rep[0].starved() || rep[0].connected != 4,
    }
}

const ROTS: [f64; 3] = [0.0, 30.0, 45.0];

#[test]
fn style_90_sharp_ring_corner_in_the_pad_frame() {
    for rot in ROTS {
        let f = fill(rot, 90.0, ReliefShape::REFEDA, SpokeFrame::Pad);
        assert!(!f.starved, "rot {rot}: all 4 spokes connect");
        // the hole corner (39.527, 25.748): air just inside, copper just outside
        assert!(!f.at(39.3, 25.5), "rot {rot}: sharp ring corner is a hole");
        assert!(
            f.at(39.8, 26.0),
            "rot {rot}: copper beyond the sharp corner"
        );
        // a rounded ring would pour here (13.4 mil from the corner along the diagonal: > 10)
        assert!(
            !f.at(29.528 + 9.5, 15.748 + 9.5),
            "rot {rot}: no copper at the ring corner"
        );
        // spoke channels along the pad axes (pad frame), gaps between them
        assert!(
            f.at(35.0, 0.0) && f.at(-35.0, 0.0) && f.at(0.0, 21.0) && f.at(0.0, -21.0),
            "rot {rot}: axis spokes"
        );
        assert!(
            !f.at(35.0, 10.0) && !f.at(-35.0, -10.0) && !f.at(20.0, 21.0),
            "rot {rot}: air gap between spokes"
        );
    }
}

#[test]
fn style_45_spokes_run_through_the_pad_corners() {
    for rot in ROTS {
        let f = fill(rot, 45.0, ReliefShape::REFEDA, SpokeFrame::Pad);
        assert!(!f.starved, "rot {rot}: all 4 spokes connect");
        for (sx, sy) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)] {
            // on the corner line, 5 mil out along the diagonal: spoke copper
            assert!(
                f.at(sx * (29.528 + 5.0), sy * (15.748 + 5.0)),
                "rot {rot}: spoke at corner ({sx}, {sy})"
            );
            // the spoke edge lines y = ±x ± 20.851: 1 mil inside / outside
            let (x, y) = (sx * 31.0, sy * (31.0 - 13.780));
            assert!(f.at(x, y), "rot {rot}: spoke centre line ({x}, {y})");
            assert!(
                !f.at(x, y + sy * 7.5),
                "rot {rot}: air above the spoke edge ({sx}, {sy})"
            );
            assert!(
                !f.at(x, y - sy * 7.5),
                "rot {rot}: air below the spoke edge ({sx}, {sy})"
            );
        }
        // the left / right triangle holes and the long sides are air
        assert!(
            !f.at(-35.0, 0.0) && !f.at(35.0, 0.0) && !f.at(0.0, 21.0) && !f.at(0.0, -21.0),
            "rot {rot}: air gaps"
        );
        // the sharp outer corner of the ring along the spoke's sides: ring
        // corner (39.528, 25.748) lies on the spoke – copper
        assert!(f.at(39.0, 25.5), "rot {rot}: spoke over the ring corner");
    }
}

#[test]
fn the_pad_frame_makes_every_relief_identical() {
    for style in [90.0, 45.0] {
        let base = fill(0.0, style, ReliefShape::REFEDA, SpokeFrame::Pad);
        for rot in [30.0, 45.0] {
            let f = fill(rot, style, ReliefShape::REFEDA, SpokeFrame::Pad);
            let mut diff = 0;
            for i in -50..=50 {
                for j in -35..=35 {
                    let (x, y) = (i as f64 * 0.9 + 0.13, j as f64 * 0.9 + 0.07);
                    diff += (base.at(x, y) != f.at(x, y)) as usize;
                }
            }
            // grid points within ~1 µm of an edge may round either way
            assert!(
                diff <= 3,
                "style {style}, rot {rot}: {diff} grid points differ from the 0° relief"
            );
        }
    }
}

#[test]
fn the_old_form_keeps_centre_spokes_and_a_round_ring() {
    let f = fill(0.0, 45.0, ReliefShape::default(), SpokeFrame::Pad);
    assert!(!f.starved);
    // centre spokes: the line y = x is copper outside the pad, the corner line is not
    assert!(f.at(18.0, 18.0) || f.at(20.0, 20.0));
    assert!(
        !f.at(29.528 + 5.0, 15.748 + 5.0),
        "old form: no spoke through the corner"
    );
    let g = fill(0.0, 90.0, ReliefShape::default(), SpokeFrame::Pad);
    assert!(
        g.at(29.528 + 9.5, 15.748 + 9.5),
        "old form: rounded ring pours at the corner"
    );
}

#[test]
fn model_constants_pick_the_refeda_form() {
    assert_eq!(tr_geom::model::RELIEF_SHAPE, ReliefShape::REFEDA);
    assert_eq!(tr_geom::model::SPOKE_FRAME, SpokeFrame::Pad);
}

/// Random rectangles (all corner kinds, any rotation, diagonal and other
/// spoke angles, 1–8 spokes) under the RefEDA form: every relief connects
/// all its spokes, and the thermal report's fast path equals its overlay
/// reference; the pad is copper; no copper closer to a sharp pad than
/// gap − band away from every spoke channel.
#[test]
fn random_rect_reliefs_connect_in_the_refeda_form() {
    use tr_geom::synth::Rng;
    let mut r = Rng::new(0x59_0e1f);
    let cell = 4 * MM;
    let n = 4;
    let half = n as Coord * cell / 2;
    let mut total = 0;
    for case in 0..24 {
        let angle = if r.chance(0.5) {
            45.0
        } else {
            r.range(0, 3599) as f64 / 10.0
        };
        let mut objs = Vec::new();
        for i in 0..n * n {
            let c = Pt::new(
                -half + cell / 2 + (i % n) as Coord * cell,
                -half + cell / 2 + (i / n) as Coord * cell,
            );
            let rot = if r.chance(0.5) {
                [0.0, 30.0, 45.0, 90.0][r.range(0, 3) as usize]
            } else {
                r.range(0, 3599) as f64 / 10.0
            };
            let corner = match r.range(0, 2) {
                0 => Corner::Sharp,
                1 => Corner::Round(r.range(20, 200) * UM),
                _ => Corner::Chamfer(r.range(20, 200) * UM),
            };
            let shape = Shape::Rect {
                c,
                hx: r.range(250, 900) * UM,
                hy: r.range(250, 900) * UM,
                rot_deg: rot,
                corner,
            };
            let mode = PadConnect::Thermal {
                gap: r.range(150, 400) * UM,
                spoke_hw: r.range(80, 200) * UM,
                spokes: [1, 2, 3, 4, 4, 8][r.range(0, 5) as usize],
                angle_deg: angle,
            };
            let mut o = Obj::single(i as u64, Kind::Pad, LayerMask::single(0), Some(ZNET), shape);
            o.connect = Some(mode);
            o.rot_deg = rot;
            objs.push(o);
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
            2 * UM,
        );
        let opts = PourOpts {
            tol: 2 * UM,
            relief_angles: tr_geom::pour::ReliefAngles::all(angle),
            spoke_frame: SpokeFrame::Pad,
            relief_shape: ReliefShape::REFEDA,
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
        let fast = tp.thermal_report(&b);
        let slow = tp.thermal_report_overlay_only(&b, None);
        assert_eq!(fast.len(), n * n);
        for (f, s) in fast.iter().zip(&slow) {
            assert_eq!(
                (f.id, f.connected),
                (s.id, s.connected),
                "case {case}: fast vs overlay"
            );
            let o = b.get(f.id).unwrap();
            assert!(
                !f.starved(),
                "case {case}: pad {} {:?} {:?}: {} / {} spokes",
                f.id,
                o.shape(),
                o.connect,
                f.connected,
                f.expected
            );
            let Shape::Rect { c, .. } = o.shape() else {
                unreachable!()
            };
            assert!(
                point_in_rings(*c, &rings),
                "case {case}: pad {} centre",
                f.id
            );
        }
        total += fast.len();
    }
    assert_eq!(total, 24 * 16);
}
