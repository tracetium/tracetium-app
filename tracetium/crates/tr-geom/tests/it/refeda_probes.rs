//! RefEDA probes (run 42, `lanes/lgeo/REFEDA_CHECKS.md`): tr-geom's current
//! answer on the small boards of the open UNVERIFIED items, pinned so a
//! change shows up here first. Each test names its probe; when main has run
//! the probe in RefEDA (black box) the expectation is either confirmed
//! (comment updated) or flipped together with the code.

use tr_geom::check::{check_all, CheckOpts, FindingKind};
use tr_geom::model::from_model;
use tr_geom::shape::*;
use tr_model::*;

const RULE: Coord = 250 * UM;

/// Probe K2: drill holes vs keep-outs. A non-plated hole (land = hole, no
/// net) 1 mm inside a Keep-Out region and one whose edge stays 100 µm clear
/// of the region (< the 250 µm rule); a plated through pad of net SIG at the
/// same 100 µm. tr-geom today: a non-plated land no larger than its hole is
/// no copper, and drill holes are not checked against keep-outs – so only
/// the plated pad is reported (both layers, 100 µm), neither NPTH, not even
/// the one inside the region.
#[test]
fn probe_k2_holes_near_a_keepout_region() {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 20 * MM)));
    let sig = b.net("SIG");
    b.add_rule(
        "all",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: RULE },
    );
    let sq = Contour::rect(Rect::new(
        Point::new(10 * MM, 5 * MM),
        Point::new(20 * MM, 15 * MM),
    ));
    let region = b.add_region(
        Layer::KeepOut,
        tr_model::Shape::new(sq),
        RegionKind::Copper,
        None,
    );
    let d = 3 * MM;
    let inside = b.add_th_pad(
        None,
        "H1",
        Point::new(15 * MM, 10 * MM),
        PadShape::round(d),
        Hole::round(d, false),
        None,
    );
    let x_near = 10 * MM - 100 * UM - d / 2;
    let near = b.add_th_pad(
        None,
        "H2",
        Point::new(x_near, 7 * MM),
        PadShape::round(d),
        Hole::round(d, false),
        None,
    );
    let x_pth = 20 * MM + 100 * UM + MM;
    let pth = b.add_th_pad(
        None,
        "P1",
        Point::new(x_pth, 12 * MM),
        PadShape::round(2 * MM),
        Hole::round(MM, true),
        Some(sig),
    );
    let bd = b.board();
    let g = from_model(bd);
    let f = check_all(
        &g,
        bd,
        None,
        &CheckOpts {
            keepouts: true,
            ..CheckOpts::none()
        },
    );
    let _ = (inside, near);
    let mut got: Vec<(u8, u64, i64)> = f
        .iter()
        .filter(|x| x.kind == FindingKind::Keepout)
        .map(|x| {
            assert_eq!(x.objs[1], region.0);
            (x.layer.unwrap(), x.objs[0], x.actual.round() as i64)
        })
        .collect();
    got.sort();
    println!("K2 keep-out findings (layer, obj, actual): {got:?}");
    let mut want = Vec::new();
    for l in 0..2u8 {
        want.push((l, pth.0, 100 * UM));
    }
    want.sort();
    assert_eq!(got, want);
}

/// Board of probes P3 / P4 (`tr_io_refeda::sample::write_probe_p4`): 70 × 70
/// mm, a GND pour on Top over the zone 10..60 mm, plus `extra` (a SIG region
/// or a board cut-out, flat or 1 mm tall). Returns the poured area (mm²),
/// the number of holes in the fill and the findings of `check_all`.
fn p4_board(
    extra: impl FnOnce(&mut BoardBuilder, Option<NetId>),
) -> (f64, usize, Vec<tr_geom::check::Finding>) {
    use tr_geom::model::{ModelClearance, PourCache};
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(70 * MM, 70 * MM)));
    let gnd = b.net("GND");
    let sig = b.net("SIG");
    b.add_rule(
        "all",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: RULE },
    );
    let zone = Contour::rect(Rect::new(
        Point::new(10 * MM, 10 * MM),
        Point::new(60 * MM, 60 * MM),
    ));
    b.add_polygon(
        "GND",
        Layer::Copper(0),
        zone,
        Some(gnd),
        PourSettings {
            remove_dead_copper: false,
            ..PourSettings::default()
        },
    );
    extra(&mut b, Some(sig));
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(PourCache::RECOMMENDED_TILE);
    cache.pour_all(&mut g, &mut b, &rule);
    let fill = b
        .board()
        .polygons()
        .iter()
        .next()
        .unwrap()
        .fill
        .clone()
        .unwrap_or_default();
    let ring_area = |c: &Contour| {
        let r = tr_geom::model::ring_of(c, UM);
        let n = r.len();
        (0..n)
            .map(|i| {
                r[i].x as f64 * r[(i + 1) % n].y as f64 - r[(i + 1) % n].x as f64 * r[i].y as f64
            })
            .sum::<f64>()
            .abs()
            / 2.0
    };
    let mm2 = (MM as f64) * (MM as f64);
    let area: f64 = fill
        .iter()
        .map(|s| ring_area(&s.outer) - s.holes.iter().map(ring_area).sum::<f64>())
        .sum::<f64>()
        / mm2;
    let holes = fill.iter().map(|s| s.holes.len()).sum();
    let f = check_all(&g, b.board(), Some(&cache), &CheckOpts::default());
    (area, holes, f)
}

fn flat_contour() -> Contour {
    Contour::from_points([
        Point::new(20 * MM, 35 * MM),
        Point::new(50 * MM, 35 * MM),
        Point::new(35 * MM, 35 * MM),
    ])
}

fn bar_contour() -> Contour {
    Contour::rect(Rect::new(
        Point::new(20 * MM, 35 * MM),
        Point::new(50 * MM, 36 * MM),
    ))
}

/// Probe P4 (main R20261105T0308, RefEDA black box – DIFFERS from the old
/// `stray_edges` obstacle): a SIG region with three collinear vertices (zero
/// area) over a GND pour leaves the pour whole – no hole, no slit, area =
/// the bare zone. The 1 mm tall control region is an obstacle (one hole).
/// tr-geom (run 45): a zero-area region is no copper at all, so the DRC
/// reports nothing for it either (RefEDA's DRC of a flat region not probed).
#[test]
fn probe_p4_flat_region_is_no_pour_obstacle() {
    let (bare, bare_holes, bare_f) = p4_board(|_, _| {});
    let (flat, flat_holes, flat_f) = p4_board(|b, sig| {
        b.add_region(
            Layer::Copper(0),
            tr_model::Shape::new(flat_contour()),
            RegionKind::Copper,
            sig,
        );
    });
    let (bar, bar_holes, bar_f) = p4_board(|b, sig| {
        b.add_region(
            Layer::Copper(0),
            tr_model::Shape::new(bar_contour()),
            RegionKind::Copper,
            sig,
        );
    });
    println!("P4 area mm² / holes: bare {bare:.4}/{bare_holes}, flat {flat:.4}/{flat_holes}, 1 mm bar {bar:.4}/{bar_holes}");
    assert!((bare - 2500.0).abs() < 0.01, "{bare}");
    assert_eq!((flat_holes, bare_holes), (0, 0));
    assert!(
        (flat - bare).abs() < 1e-9,
        "flat region changed the pour: {flat} vs {bare}"
    );
    // the control's hole: 30 × 1 mm grown by the 16-gon around the clearance
    // of 0.25 mm, a corner of it square to every side (measured, Q-449; the
    // hole may be stored as its own ring or keyholed)
    let _ = bar_holes;
    let hole = bare - bar;
    let half = std::f64::consts::PI / 16.0;
    let grown = 30.0 + 62.0 * 0.25 / half.cos() + 16.0 * 0.25 * 0.25 * half.tan();
    assert!((hole - grown).abs() < 0.001, "{hole}, {grown}");
    assert!(
        bare_f.is_empty() && flat_f.is_empty() && bar_f.is_empty(),
        "{flat_f:?} {bar_f:?}"
    );
}

/// Probe P3 (main R20261105T0308, RefEDA black box – DIFFERS from the old
/// cut-out slit capsules): a board cut-out with three collinear vertices
/// (zero area) leaves the pour whole; the 1 mm tall control cut-out cuts
/// one hole. tr-geom (run 45): a zero-area cut-out is no board edge for the
/// pour, the board-edge check and the plane either. The outline-slit half
/// of P3 (a double line in the outline itself) is not probed – unchanged.
#[test]
fn probe_p3_flat_cutout_leaves_the_pour_whole() {
    let (bare, _, _) = p4_board(|_, _| {});
    let (flat, flat_holes, flat_f) = p4_board(|b, _| {
        b.add_cutout(flat_contour());
    });
    let (bar, bar_holes, _) = p4_board(|b, _| {
        b.add_cutout(bar_contour());
    });
    println!("P3 area mm² / holes: bare {bare:.4}, flat cut-out {flat:.4}/{flat_holes}, 1 mm cut-out {bar:.4}/{bar_holes}");
    assert_eq!(flat_holes, 0);
    assert!(
        (flat - bare).abs() < 1e-9,
        "flat cut-out changed the pour: {flat} vs {bare}"
    );
    let _ = bar_holes;
    assert!(bare - bar > 30.0, "{bar}");
    assert!(flat_f.is_empty(), "{flat_f:?}");
    assert!(tr_geom::boolean::ring_is_flat(&tr_geom::model::ring_of(
        &flat_contour(),
        UM
    )));
    assert!(!tr_geom::boolean::ring_is_flat(&tr_geom::model::ring_of(
        &bar_contour(),
        UM
    )));
}

/// Probe P1 through the model path (`PourCache`, tiled): main's probe board
/// (`tr_io_refeda::sample::write_probe_p1`) – 70 × 70 mm, one GND polygon on
/// Top, "Remove necks" 5 mil – square zone 10..60 mm and the accidental
/// right triangle (10,10)-(60,10)-(60,60). RefEDA: square 2500.0000 mm²
/// with the four corners exact (necks on or off); triangle 1249.9805 mm²
/// (necks 5 mil, both 45° tips cut flat) / 1250.0000 (necks off).
#[test]
fn probe_p1_neck_removal_keeps_corners_through_the_pour_cache() {
    use tr_geom::model::{ModelClearance, PourCache};
    let pour = |pts: &[(f64, f64)], neck: Coord| -> f64 {
        let mut b = Board::builder(2, MM * 16 / 10);
        b.outline_rect(Rect::new(Point::new(0, 0), Point::new(70 * MM, 70 * MM)));
        let gnd = b.net("GND");
        let m = |v: f64| (v * MM as f64).round() as Coord;
        let zone = Contour::from_points(pts.iter().map(|&(x, y)| Point::new(m(x), m(y))));
        b.add_polygon(
            "GND",
            Layer::Copper(0),
            zone,
            Some(gnd),
            PourSettings {
                remove_dead_copper: false,
                min_neck: neck,
                ..PourSettings::default()
            },
        );
        let _ = b.take_changes();
        let rule = ModelClearance::new(b.board());
        let mut g = from_model(b.board());
        let mut cache = PourCache::new(PourCache::RECOMMENDED_TILE);
        cache.pour_all(&mut g, &mut b, &rule);
        let fill = b
            .board()
            .polygons()
            .iter()
            .next()
            .unwrap()
            .fill
            .clone()
            .unwrap_or_default();
        let ring_area = |c: &Contour| {
            let r = tr_geom::model::ring_of(c, UM);
            let n = r.len();
            (0..n)
                .map(|i| {
                    r[i].x as f64 * r[(i + 1) % n].y as f64
                        - r[(i + 1) % n].x as f64 * r[i].y as f64
                })
                .sum::<f64>()
                .abs()
                / 2.0
        };
        let mm2 = (MM as f64) * (MM as f64);
        fill.iter()
            .map(|s| ring_area(&s.outer) - s.holes.iter().map(ring_area).sum::<f64>())
            .sum::<f64>()
            / mm2
    };
    let mil5 = 5 * tr_model::units::UNITS_PER_MIL;
    let square = [(10.0, 10.0), (60.0, 10.0), (60.0, 60.0), (10.0, 60.0)];
    let tri = [(10.0, 10.0), (60.0, 10.0), (60.0, 60.0)];
    let got = [
        pour(&square, mil5),
        pour(&square, 0),
        pour(&tri, mil5),
        pour(&tri, 0),
    ];
    println!(
        "P1 via PourCache (mm²): square necks 5 mil {:.4} / off {:.4}, triangle {:.4} / {:.4}",
        got[0], got[1], got[2], got[3]
    );
    for (g, want) in got.iter().zip([2500.0, 2500.0, 1249.9805, 1250.0]) {
        assert!((g - want).abs() < 2e-4, "{got:?}");
    }
}

/// Probe P3, outline-slit half (UNVERIFIED, run 50): a 70 × 70 mm 4-layer
/// board whose outline has a zero-width slit (double line) from the bottom
/// edge up to y = 30 mm at x = 35 mm, an edge rule of 0.5 mm, a GND pour
/// zone 10..60 mm on Top and a GND plane on layer 2 (pull-back 0). Both
/// answers are kept ready behind `model::OUTLINE_SLITS`: slits on → the
/// pour zone and the plane lose a ≈ 2 × 0.5 mm wide strip along the slit;
/// off → the zone is the whole 50 × 50 square and the plane the shrunk
/// outline. The default path equals the constant's choice.
fn slit_board() -> BoardBuilder {
    let mut b = Board::builder(4, MM * 16 / 10);
    b.outline(Contour::from_points(vec![
        Point::new(0, 0),
        Point::new(35 * MM, 0),
        Point::new(35 * MM, 30 * MM),
        Point::new(35 * MM, 0),
        Point::new(70 * MM, 0),
        Point::new(70 * MM, 70 * MM),
        Point::new(0, 70 * MM),
    ]));
    let gnd = b.net("GND");
    b.add_rule(
        "edge",
        1,
        Scope::All,
        Scope::All,
        RuleKind::BoardOutlineClearance { gap: 500 * UM },
    );
    let mut st = b.board().stackup().clone();
    for e in st.entries.iter_mut() {
        if let StackEntry::Copper {
            index: 2,
            kind,
            plane_net,
            ..
        } = e
        {
            *kind = CopperKind::Plane;
            *plane_net = Some("GND".into());
        }
    }
    b.stackup(st);
    let zone = Contour::rect(Rect::new(
        Point::new(10 * MM, 10 * MM),
        Point::new(60 * MM, 60 * MM),
    ));
    b.add_polygon(
        "GND",
        Layer::Copper(0),
        zone,
        Some(gnd),
        PourSettings {
            remove_dead_copper: false,
            ..PourSettings::default()
        },
    );
    let _ = b.take_changes();
    b
}

#[test]
fn outline_slit_pour_zone_both_answers() {
    use tr_geom::boolean::area;
    let b = slit_board();
    let p = b.board().polygons().iter().next().unwrap().clone();
    let mm2 = (MM as f64).powi(2);
    let on = area(&tr_geom::model::zone_of_slits(b.board(), &p, UM, true).shapes) / mm2;
    let off = area(&tr_geom::model::zone_of_slits(b.board(), &p, UM, false).shapes) / mm2;
    let dflt = area(&tr_geom::model::zone_of(b.board(), &p, UM).shapes) / mm2;
    println!("P3 outline slit, pour zone mm²: slits on {on:.4}, off {off:.4}, default {dflt:.4}");
    assert!((off - 2500.0).abs() < 1e-6, "{off}");
    // strip 20 mm (y 10..30) × 2 × (0.5 mm + slack), plus a half-disk cap
    let lost = off - on;
    assert!(lost > 20.0 && lost < 20.0 + 1.0, "{lost}");
    assert_eq!(
        dflt,
        if tr_geom::model::OUTLINE_SLITS {
            on
        } else {
            off
        }
    );
}

#[test]
fn outline_slit_plane_region_both_answers() {
    use tr_geom::boolean::area;
    let b = slit_board();
    let mm2 = (MM as f64).powi(2);
    let on = area(&tr_geom::plane::plane_region_slits(b.board(), 2, UM, true)) / mm2;
    let off = area(&tr_geom::plane::plane_region_slits(b.board(), 2, UM, false)) / mm2;
    let dflt = area(&tr_geom::plane::plane_region(b.board(), 2, UM)) / mm2;
    println!(
        "P3 outline slit, plane region mm²: slits on {on:.4}, off {off:.4}, default {dflt:.4}"
    );
    // outline shrunk by ≈ 0.5 mm (+ offset slack): ≈ 69² mm²
    assert!((off - 69.0 * 69.0).abs() < 3.0, "{off}");
    // strip ≈ 30 mm × 1 mm (the slit's bottom end meets the shrunk edge)
    let lost = off - on;
    assert!(lost > 28.0 && lost < 31.0, "{lost}");
    assert_eq!(
        dflt,
        if tr_geom::model::OUTLINE_SLITS {
            on
        } else {
            off
        }
    );
}

/// Probe P3 outline half answered (main R20261105T2309, run 59): RefEDA pours
/// the full square under the slit outline. The board-edge check follows
/// `OUTLINE_SLITS`: with the slit ignored, the poured board reports no
/// board-edge finding along the slit (a pour must not report itself), while
/// a track crossing the slit's line is only checked against the real edges;
/// with the slits on, a track over the slit is a finding.
#[test]
fn outline_slit_board_edge_check_follows_the_constant() {
    use tr_geom::model::{check_board_edge, pour_all, ModelClearance};
    let mut b = slit_board();
    let sig = b.net("SIG");
    b.add_track(
        Layer::Copper(0),
        Point::new(34 * MM, 15 * MM),
        Point::new(36 * MM, 15 * MM),
        200 * UM,
        Some(sig),
    );
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    pour_all(&mut g, &mut b, &rule);
    let g = from_model(b.board());
    let v = check_board_edge(&g, b.board());
    // the slit runs along x = 35 mm, y 0..30 mm
    let at_slit = v
        .iter()
        .filter(|v| (v.at.x - 35 * MM).abs() < 2 * MM && v.at.y > MM && v.at.y < 30 * MM)
        .count();
    if tr_geom::model::OUTLINE_SLITS {
        assert!(
            at_slit >= 1,
            "slits on: the track over the slit is a finding: {v:?}"
        );
    } else {
        assert_eq!(at_slit, 0, "slits off: nothing measured to the slit: {v:?}");
        let f = check_all(
            &g,
            b.board(),
            None::<&tr_geom::model::PourCache>,
            &CheckOpts {
                board_edge: true,
                ..CheckOpts::none()
            },
        );
        assert!(
            f.iter()
                .all(|f| f.kind != FindingKind::BoardEdge || f.at.y < MM || f.at.y > 30 * MM),
            "{f:?}"
        );
    }
    // the ring helper: the slit tip and its doubled foot go, nothing else
    let ring = vec![
        Pt::new(0, 0),
        Pt::new(35, 0),
        Pt::new(35, 30),
        Pt::new(35, 0),
        Pt::new(70, 0),
        Pt::new(70, 70),
        Pt::new(0, 70),
    ];
    assert_eq!(
        tr_geom::boolean::drop_ring_spikes(&ring),
        vec![
            Pt::new(0, 0),
            Pt::new(35, 0),
            Pt::new(70, 0),
            Pt::new(70, 70),
            Pt::new(0, 70)
        ]
    );
    let square = vec![
        Pt::new(0, 0),
        Pt::new(10, 0),
        Pt::new(10, 10),
        Pt::new(0, 10),
    ];
    assert_eq!(tr_geom::boolean::drop_ring_spikes(&square), square);
}
