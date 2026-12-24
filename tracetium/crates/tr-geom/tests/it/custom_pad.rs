//! Custom pad shapes (tr-model 0.16 `Region::pad`, run 43): RefEDA stores a
//! custom-shape pad as a tiny anchor pad plus a copper region that is the
//! pad's shape. tr-geom gives that region the pad's role (DESIGN.md §6y):
//! pours connect it with the pad's connect style (thermal spokes around the
//! region, not a pour-over), kind-scoped rules see it as `IsPad` /
//! `IsSMDPad`, and an edit of the pad alone re-syncs its region.
//! RefEDA behaviour UNVERIFIED – probe P5 in `lanes/lgeo/REFEDA_CHECKS.md`.

use tr_geom::check::{check_all, CheckOpts, FindingKind};
use tr_geom::dist::contains_point;
use tr_geom::model::{from_model, pour_polygon, ModelClearance, PourCache};
use tr_geom::shape::*;
use tr_model::*;

const CX: Coord = 15 * MM;
const CY: Coord = 10 * MM;
const HX: Coord = 1500 * UM; // region half size x
const HY: Coord = MM; // region half size y
const GAP: Coord = 400 * UM;

struct Fixture {
    b: BoardBuilder,
    poly: PolygonId,
    anchor: PadId,
    region: RegionId,
}

/// 2-layer board, GND pour on top over everything, SMD pads connect by a
/// 4-spoke relief at 90° (air gap 400 µm); one custom pad = 1 mil anchor at
/// the centre of a 3 × 2 mm GND region linked to it.
fn board(linked: bool) -> Fixture {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 20 * MM)));
    let gnd = b.net("GND");
    let sig = b.net("SIG");
    b.add_rule(
        "all",
        9,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 250 * UM },
    );
    b.add_rule(
        "smd",
        1,
        Scope::Query("IsSMDPad".into()),
        Scope::All,
        RuleKind::Clearance { gap: 500 * UM },
    );
    let relief = ConnectStyle::Relief {
        conductor_width: 300 * UM,
        entries: 4,
        air_gap: GAP,
    };
    b.add_rule(
        "pc",
        1,
        Scope::All,
        Scope::All,
        RuleKind::PolygonConnect {
            style: ConnectStyle::Direct,
        },
    );
    b.add_rule(
        "pcf",
        1,
        Scope::All,
        Scope::All,
        RuleKind::PolygonConnectFull {
            th_pad: relief,
            smd_pad: relief,
            via: ConnectStyle::Direct,
            th_pad_angle: 90.0,
            smd_pad_angle: 90.0,
            via_angle: 90.0,
            th_pad_auto: None,
            smd_pad_auto: None,
            via_auto: None,
        },
    );
    let anchor = b.add_smd_pad(
        None,
        "1",
        Point::new(CX, CY),
        Layer::Copper(0),
        PadShape::round(tr_model::units::mil(1.0)),
        Some(gnd),
    );
    let sq = Contour::rect(Rect::new(
        Point::new(CX - HX, CY - HY),
        Point::new(CX + HX, CY + HY),
    ));
    let region = b.add_region(
        Layer::Copper(0),
        tr_model::Shape::new(sq),
        RegionKind::Copper,
        Some(gnd),
    );
    if linked {
        b.region_mut(region).unwrap().pad = Some(anchor);
    }
    // other-net track 400 µm above the region's top edge (between 250 and 500 µm)
    let y = CY + HY + 400 * UM + 100 * UM;
    b.add_track(
        Layer::Copper(1),
        Point::new(0, 0),
        Point::new(MM, 0),
        200 * UM,
        Some(sig),
    ); // bottom, far away
    b.add_track(
        Layer::Copper(0),
        Point::new(CX - MM, y),
        Point::new(CX + MM, y),
        200 * UM,
        Some(sig),
    );
    let poly = b.add_polygon(
        "GND",
        Layer::Copper(0),
        Contour::rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 20 * MM))),
        Some(gnd),
        PourSettings::default(),
    );
    Fixture {
        b,
        poly,
        anchor,
        region,
    }
}

fn inside(fill: &[tr_model::Shape], p: Point) -> bool {
    fill.iter().any(|s| {
        contains_point(
            &tr_geom::shape::Shape::Polygon(tr_geom::model::poly_of(s, UM)),
            p,
        )
    })
}

fn fill_of(f: &Fixture) -> Vec<tr_model::Shape> {
    let g = from_model(f.b.board());
    let rule = ModelClearance::new(f.b.board());
    pour_polygon(&g, f.b.board(), f.poly, &rule).unwrap()
}

/// Just outside the region's right edge, off the 0° spoke (y + 700 µm), and
/// on the 0° spoke.
fn probes() -> (Point, Point) {
    (
        Point::new(CX + HX + GAP / 2, CY + 700 * UM),
        Point::new(CX + HX + GAP / 2, CY),
    )
}

#[test]
fn linked_region_gets_the_pads_relief() {
    let (gap_pt, spoke_pt) = probes();
    // unlinked: a plain same-net region – poured over (pour over same net on)
    let plain = fill_of(&board(false));
    assert!(inside(&plain, gap_pt), "unlinked region is poured over");
    // linked: the region is the pad – relief gap all round, spoke at 0°
    let fill = fill_of(&board(true));
    assert!(
        !inside(&fill, gap_pt),
        "relief gap around the custom pad shape"
    );
    assert!(
        !inside(&fill, Point::new(CX + 700 * UM, CY + HY + GAP / 2)),
        "gap above, off the 90° spoke"
    );
    assert!(inside(&fill, spoke_pt), "0° spoke from the shape's centre");
    assert!(
        inside(&fill, Point::new(CX, CY - HY - GAP / 2)),
        "270° spoke"
    );
    assert!(
        inside(&fill, Point::new(CX + HX + GAP + 200 * UM, CY + 700 * UM)),
        "pour beyond the gap"
    );
}

#[test]
fn linked_region_matches_smd_pad_rules() {
    let opts = CheckOpts {
        clearance: true,
        ..CheckOpts::none()
    };
    let find = |linked: bool| {
        let f = board(linked);
        let bd = f.b.board();
        let g = from_model(bd);
        let hits: Vec<_> = check_all(&g, bd, None, &opts)
            .into_iter()
            .filter(|x| x.kind == FindingKind::Clearance && x.objs.contains(&f.region.0))
            .map(|x| (x.required, x.actual.round() as Coord))
            .collect();
        hits
    };
    // only the poured copper may also meet the track; the region pair is what counts
    assert!(
        find(false).is_empty(),
        "as a plain region the 250 µm rule holds"
    );
    let got = find(true);
    assert_eq!(
        got,
        vec![(500 * UM, 400 * UM)],
        "as an SMD pad the 500 µm IsSMDPad rule applies"
    );
}

#[test]
fn pad_edit_alone_resyncs_its_region() {
    let mut f = board(true);
    let mut g = from_model(f.b.board());
    let rule = ModelClearance::new(f.b.board());
    let mut cache = PourCache::new(2 * MM);
    cache.pour_all(&mut g, &mut f.b, &rule);
    let (gap_pt, _) = probes();
    assert!(!inside(
        f.b.board()
            .polygon(f.poly)
            .unwrap()
            .fill
            .as_deref()
            .unwrap(),
        gap_pt
    ));
    // only the anchor pad is edited (journal: Modified(pad)) – direct connect
    f.b.pad_mut(f.anchor).unwrap().connect = Some(ConnectStyle::Direct);
    cache.apply(&mut g, &mut f.b, &rule);
    let fill = f.b.board().polygon(f.poly).unwrap().fill.clone().unwrap();
    assert!(
        inside(&fill, gap_pt),
        "region now direct-connected like its pad"
    );
    // and the result equals a fresh pour
    let fresh = fill_of(&f);
    for i in -20..=20 {
        for j in -16..=16 {
            let q = Point::new(CX + i * 125 * UM, CY + j * 125 * UM);
            assert_eq!(
                inside(&fill, q),
                inside(&fresh, q),
                "incremental vs fresh pour at {q:?}"
            );
        }
    }
}

/// The starved-thermal check counts the spokes of the custom shape (from its
/// centre): the 90° spoke runs into the SIG track's pour clearance (track
/// edge 400 µm above the region, pour keeps 250 µm from it) – 3 of 4; the
/// anchor inside the region is not reported.
#[test]
fn starved_thermal_counts_the_custom_shapes_spokes() {
    let mut f = board(true);
    let mut g = from_model(f.b.board());
    let rule = ModelClearance::new(f.b.board());
    let mut cache = PourCache::new(2 * MM);
    cache.pour_all(&mut g, &mut f.b, &rule);
    let opts = CheckOpts {
        thermals: true,
        ..CheckOpts::none()
    };
    let starved: Vec<_> = check_all(&g, f.b.board(), Some(&cache), &opts)
        .into_iter()
        .filter(|x| x.kind == FindingKind::StarvedThermal)
        .map(|x| (x.objs[0], x.actual as u32, x.required))
        .collect();
    assert_eq!(starved, vec![(f.region.0, 3, 4)], "anchor {:?}", f.anchor);
}

/// An anchor closer to its region's edge than the air gap (here 100 µm inside
/// the right edge, 300 µm off the 0° spoke axis): its own relief ring must not cut the
/// region's 0° spoke channel – the anchor is covered by its shape on every
/// layer it has, so the pour treats it as direct (no ring, no spokes of its
/// own; DESIGN.md §6y, run 44). The anchor still counts for nothing else:
/// the starved-thermal check reports neither shape nor anchor here.
#[test]
fn anchor_near_the_shape_edge_does_not_cut_a_spoke() {
    let mut f = board(true);
    let near = Point::new(CX + HX - 100 * UM, CY + 300 * UM);
    f.b.pad_mut(f.anchor).unwrap().position = near;
    let (gap_pt, spoke_pt) = probes();
    let fill = fill_of(&f);
    assert!(inside(&fill, spoke_pt), "0° spoke of the shape is whole");
    assert!(
        inside(&fill, Point::new(CX + HX + 50 * UM, CY)),
        "spoke reaches the shape edge"
    );
    // (250, −200) µm from the anchor: within its would-be ring, inside the shape's 0° spoke
    assert!(
        inside(&fill, Point::new(CX + HX + 150 * UM, CY + 100 * UM)),
        "no anchor ring cut into the spoke"
    );
    assert!(
        !inside(&fill, gap_pt),
        "relief gap is still there off the spoke"
    );
    // unlinked (plain region + ordinary SMD pad): the pad keeps its own relief
    // ring, which cuts into the space next to the region edge
    let mut u = board(false);
    u.b.pad_mut(u.anchor).unwrap().position = near;
    // (250, 250) µm from the pad: in its ring, between its 0° and 90° spokes
    let ring_pt = Point::new(CX + HX + 150 * UM, CY + 550 * UM);
    assert!(!inside(&fill_of(&u), ring_pt), "plain pad's own ring");
    assert!(
        !inside(&fill, ring_pt),
        "linked: inside the shape's own gap"
    );
    // incremental pour agrees, and only the shape is checked for thermals
    let mut g = from_model(f.b.board());
    let rule = ModelClearance::new(f.b.board());
    let mut cache = PourCache::new(2 * MM);
    cache.pour_all(&mut g, &mut f.b, &rule);
    let stored = f.b.board().polygon(f.poly).unwrap().fill.clone().unwrap();
    assert!(inside(&stored, spoke_pt));
    let opts = CheckOpts {
        thermals: true,
        ..CheckOpts::none()
    };
    let starved: Vec<_> = check_all(&g, f.b.board(), Some(&cache), &opts)
        .into_iter()
        .filter(|x| x.kind == FindingKind::StarvedThermal)
        .map(|x| (x.objs[0], x.actual as u32))
        .collect();
    assert_eq!(
        starved,
        vec![(f.region.0, 3)],
        "only the shape (90° spoke blocked), not the anchor {:?}",
        f.anchor
    );
}

/// Unlinking or removing the shape gives the anchor its own relief back:
/// the journal names only the region, `orphaned_anchors` re-syncs the pad
/// (incremental re-pour = fresh pour).
#[test]
fn anchor_gets_its_relief_back_when_the_shape_goes() {
    for remove in [false, true] {
        let mut f = board(true);
        f.b.pad_mut(f.anchor).unwrap().position = Point::new(CX + HX - 100 * UM, CY + 300 * UM);
        let mut g = from_model(f.b.board());
        let rule = ModelClearance::new(f.b.board());
        let mut cache = PourCache::new(2 * MM);
        cache.pour_all(&mut g, &mut f.b, &rule);
        let _ = f.b.take_changes(); // the journal names only the edit below
        let anchor_conn = |g: &tr_geom::board::GeomBoard| g.get(f.anchor.0).unwrap().connect;
        assert_eq!(
            anchor_conn(&g),
            Some(tr_geom::pour::PadConnect::Direct),
            "covered anchor"
        );
        if remove {
            f.b.remove(f.region);
        } else {
            f.b.region_mut(f.region).unwrap().pad = None;
        }
        cache.apply(&mut g, &mut f.b, &rule);
        assert_eq!(
            anchor_conn(&g),
            None,
            "anchor's own connect style again (remove = {remove})"
        );
        let fill = f.b.board().polygon(f.poly).unwrap().fill.clone().unwrap();
        let fresh = fill_of(&f);
        let ring_pt = Point::new(CX + HX + 150 * UM, CY + 550 * UM);
        assert!(!inside(&fresh, ring_pt), "anchor ring (remove = {remove})");
        for i in -24..=24 {
            for j in -16..=16 {
                let q = Point::new(CX + i * 125 * UM, CY + j * 125 * UM);
                assert_eq!(
                    inside(&fill, q),
                    inside(&fresh, q),
                    "incremental vs fresh at {q:?} (remove = {remove})"
                );
            }
        }
        assert_eq!(
            from_model(f.b.board()).get(f.anchor.0).unwrap().connect,
            None,
            "fresh geometry agrees"
        );
    }
}

/// The same through the plain journal sync (`sync_changes`, no pour cache).
#[test]
fn sync_changes_releases_an_orphaned_anchor() {
    let mut f = board(true);
    let mut g = from_model(f.b.board());
    let _ = f.b.take_changes();
    assert_eq!(
        g.get(f.anchor.0).unwrap().connect,
        Some(tr_geom::pour::PadConnect::Direct)
    );
    f.b.region_mut(f.region).unwrap().pad = None;
    let ch = f.b.take_changes();
    tr_geom::model::sync_changes(&mut g, f.b.board(), &ch);
    assert_eq!(g.get(f.anchor.0).unwrap().connect, None);
    // and linking it again (journal: the region only) makes it an anchor again
    f.b.region_mut(f.region).unwrap().pad = Some(f.anchor);
    let ch = f.b.take_changes();
    tr_geom::model::sync_changes(&mut g, f.b.board(), &ch);
    assert_eq!(
        g.get(f.anchor.0).unwrap().connect,
        Some(tr_geom::pour::PadConnect::Direct)
    );
}

/// Probe P5's spoke-origin question kept answerable by one constant
/// (`model::SPOKE_ORIGIN`, run 50): the anchor moved off the shape's centre
/// (−600, −500) µm. `SpokeOrigin::ShapeCentre` (default): the 0° spoke on
/// the region's centre line; `SpokeOrigin::Anchor`: on the anchor's line
/// 500 µm lower. The tiled starved-thermal check follows the same origin
/// (the 90° spoke runs into the SIG track's clearance in both: 3 of 4), and
/// an untiled pour equals the tiled one at the probe points.
#[test]
fn spoke_origin_centre_or_anchor() {
    use tr_geom::pour::SpokeOrigin;
    use tr_geom::tiled::TiledPour;
    let mut f = board(true);
    let a = Point::new(CX - 600 * UM, CY - 500 * UM);
    f.b.pad_mut(f.anchor).unwrap().position = a;
    let b = f.b.board();
    let g = from_model(b);
    let rule = ModelClearance::new(b);
    let p = b.polygon(f.poly).unwrap();
    let x = CX + HX + GAP / 2;
    let (on_centre, on_anchor) = (Point::new(x, CY), Point::new(x, a.y));
    // the left (180°) spoke too
    let (l_centre, l_anchor) = (
        Point::new(CX - HX - GAP / 2, CY),
        Point::new(CX - HX - GAP / 2, a.y),
    );
    assert_eq!(
        tr_geom::model::SPOKE_ORIGIN,
        SpokeOrigin::ShapeCentre,
        "flip the expectations below with the constant"
    );
    for origin in [SpokeOrigin::ShapeCentre, SpokeOrigin::Anchor] {
        let mut opts = tr_geom::model::pour_opts(b, p);
        opts.spoke_origin = origin;
        let zone = tr_geom::model::zone_of(b, p, opts.tol);
        let plain = tr_geom::model::to_model_shapes(
            &tr_geom::pour::pour(&g, 0, p.net, &zone, &rule, &opts).copper,
        );
        let tp = TiledPour::new(&g, 0, p.net, &zone, &rule, &opts, 2 * MM);
        let tiled = tr_geom::model::to_model_shapes(&tp.merged());
        let want = origin == SpokeOrigin::Anchor;
        for fill in [&plain, &tiled] {
            assert_eq!(
                inside(fill, on_anchor),
                want,
                "{origin:?}: 0° spoke on the anchor line"
            );
            assert_eq!(
                inside(fill, on_centre),
                !want,
                "{origin:?}: 0° spoke on the centre line"
            );
            assert_eq!(
                inside(fill, l_anchor),
                want,
                "{origin:?}: 180° spoke on the anchor line"
            );
            assert_eq!(
                inside(fill, l_centre),
                !want,
                "{origin:?}: 180° spoke on the centre line"
            );
        }
        let rep: Vec<_> = tp
            .thermal_report(&g)
            .into_iter()
            .map(|t| (t.id, t.connected, t.expected))
            .collect();
        assert_eq!(rep, vec![(f.region.0, 3, 4)], "{origin:?}");
    }
    // the default model path = the constant's choice
    assert!(inside(&fill_of(&f), on_centre) && !inside(&fill_of(&f), on_anchor));
}
