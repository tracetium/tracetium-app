//! Copper ↔ keep-out primitive DRC (run 35, DESIGN.md §6w): RefEDA reports
//! copper too close to a region / track / fill on the Keep-Out layer (every
//! copper layer) or to a copper primitive with the keep-out flag (its own
//! layer) as a clearance violation. `check_all` reports them as
//! `FindingKind::Keepout` (objs = [copper, keep-out]) with the gap of the
//! clearance rule between the copper object and the keep-out (no net);
//! `OnlineCheck` keeps them current per edit.

use tr_geom::check::{check_all, CheckOpts, FindingKind, OnlineCheck};
use tr_geom::model::{check_keepouts, from_model, keepout_gap_for, ModelClearance, PourCache};
use tr_geom::shape::*;
use tr_model::*;

const RULE: Coord = 150 * UM;
const GND_RULE: Coord = MM;

struct Ids {
    region: RegionId,
    ko_trk: TrackId,
    fill: FillId,
    /// top track crossing the region (SIG)
    cross: TrackId,
    /// top track 100 µm right of the region (SIG): 100 < 150
    near: TrackId,
    /// top track 200 µm right of the region (SIG): clean
    far: TrackId,
    /// GND track 600 µm below the region: 600 < 1000
    gnd_trk: TrackId,
    /// SIG tracks 100 µm above the flagged bottom track, on top (clean) and bottom (violation)
    over_top: TrackId,
    over_bot: TrackId,
    /// pad of U1 inside U1's own keep-out region (not checked)
    own_pad: PadId,
    own_ko: RegionId,
}

fn board() -> (BoardBuilder, Ids) {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 30 * MM)));
    let gnd = b.net("GND");
    let sig = b.net("SIG");
    b.add_rule(
        "all",
        2,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: RULE },
    );
    b.add_rule(
        "gnd",
        1,
        Scope::Net("GND".into()),
        Scope::All,
        RuleKind::Clearance { gap: GND_RULE },
    );
    b.add_rule(
        "gnd",
        1,
        Scope::Net("GND".into()),
        Scope::All,
        RuleKind::ClearanceObjects {
            pairs: vec![("Poly".into(), "Fill".into(), 500 * UM)],
        },
    );
    let sq = Contour::rect(Rect::new(
        Point::new(10 * MM, 10 * MM),
        Point::new(14 * MM, 14 * MM),
    ));
    let region = b.add_region(
        Layer::KeepOut,
        tr_model::Shape::new(sq),
        RegionKind::Copper,
        None,
    );
    let ko_trk = b.add_track(
        Layer::Copper(1),
        Point::new(20 * MM, 20 * MM),
        Point::new(30 * MM, 20 * MM),
        200 * UM,
        None,
    );
    b.track_mut(ko_trk).unwrap().flags.keepout = true;
    let fill = b.add_fill(
        Layer::KeepOut,
        Point::new(30 * MM, 5 * MM),
        Point::new(34 * MM, 8 * MM),
        0.0,
        None,
    );
    let w = 200 * UM;
    let t = Layer::Copper(0);
    let cross = b.add_track(
        t,
        Point::new(8 * MM, 12 * MM),
        Point::new(16 * MM, 12 * MM),
        w,
        Some(sig),
    );
    let x = 14 * MM + w / 2;
    let near = b.add_track(
        t,
        Point::new(x + 100 * UM, 11 * MM),
        Point::new(x + 100 * UM, 12 * MM),
        w,
        Some(sig),
    );
    let far = b.add_track(
        t,
        Point::new(x + 200 * UM, 15 * MM),
        Point::new(x + 200 * UM, 16 * MM),
        w,
        Some(sig),
    );
    let y = 10 * MM - w / 2 - 600 * UM;
    let gnd_trk = b.add_track(
        t,
        Point::new(11 * MM, y),
        Point::new(13 * MM, y),
        w,
        Some(gnd),
    );
    let y = 20 * MM + 100 * UM + w / 2 + 100 * UM;
    let over_top = b.add_track(
        t,
        Point::new(22 * MM, y),
        Point::new(24 * MM, y),
        w,
        Some(sig),
    );
    let over_bot = b.add_track(
        Layer::Copper(1),
        Point::new(22 * MM, y),
        Point::new(24 * MM, y),
        w,
        Some(sig),
    );
    let u1 = b.add_component("U1", "KO", Point::new(5 * MM, 25 * MM), 0.0, Side::Top);
    let own = Contour::rect(Rect::new(
        Point::new(4 * MM, 24 * MM),
        Point::new(6 * MM, 26 * MM),
    ));
    let own_ko = b.add_region(
        Layer::KeepOut,
        tr_model::Shape::new(own),
        RegionKind::Copper,
        None,
    );
    b.region_mut(own_ko).unwrap().component = Some(u1);
    let own_pad = b.add_smd_pad(
        Some(u1),
        "1",
        Point::new(5 * MM, 25 * MM),
        t,
        PadShape::rect(MM / 2, MM / 2),
        Some(sig),
    );
    let _ = b.take_changes();
    (
        b,
        Ids {
            region,
            ko_trk,
            fill,
            cross,
            near,
            far,
            gnd_trk,
            over_top,
            over_bot,
            own_pad,
            own_ko,
        },
    )
}

fn ko_findings(g: &tr_geom::board::GeomBoard, b: &Board) -> Vec<tr_geom::check::Finding> {
    let opts = CheckOpts {
        keepouts: true,
        ..CheckOpts::none()
    };
    check_all(g, b, None, &opts)
}

#[test]
fn copper_near_keepouts_is_reported_with_the_rule_gap() {
    let (b, ids) = board();
    let bd = b.board();
    assert_eq!(
        keepout_gap_for(
            bd,
            bd.net_by_name("GND").map(|n| n.id),
            Some("Track"),
            None,
            Layer::Copper(0),
            "Fill",
            None
        ),
        GND_RULE
    );
    assert_eq!(
        keepout_gap_for(
            bd,
            bd.net_by_name("GND").map(|n| n.id),
            Some("Polygon"),
            None,
            Layer::Copper(0),
            "Fill",
            None
        ),
        500 * UM
    );
    assert_eq!(
        keepout_gap_for(
            bd,
            bd.net_by_name("SIG").map(|n| n.id),
            Some("Track"),
            None,
            Layer::Copper(0),
            "Region",
            None
        ),
        RULE
    );
    let g = from_model(bd);
    let f = ko_findings(&g, bd);
    let got: Vec<(u8, u64, u64, i64, i64)> = f
        .iter()
        .map(|x| {
            (
                x.layer.unwrap(),
                x.objs[0],
                x.objs[1],
                x.actual.round() as i64,
                x.required,
            )
        })
        .collect();
    let want = vec![
        (0, ids.cross.0, ids.region.0, 0, RULE),
        (0, ids.near.0, ids.region.0, 100 * UM, RULE),
        (0, ids.gnd_trk.0, ids.region.0, 600 * UM, GND_RULE),
        (1, ids.over_bot.0, ids.ko_trk.0, 100 * UM, RULE),
        // RefEDA probe K1 (run 45): a component-owned keep-out is checked against its own pad
        (0, ids.own_pad.0, ids.own_ko.0, 0, RULE),
    ];
    let mut want = want;
    want.sort_by_key(|w| (w.0, w.1, w.2));
    assert_eq!(got, want);
    assert!(f.iter().all(|x| x.kind == FindingKind::Keepout));
    for clean in [ids.far.0, ids.over_top.0] {
        assert!(f.iter().all(|x| x.objs[0] != clean), "{clean} reported");
    }
    assert!(f.iter().all(|x| x.objs[1] != ids.fill.0));
    // the SIG net on the GND finding? no: nets = the copper object's net only
    let gf = f.iter().find(|x| x.objs[0] == ids.gnd_trk.0).unwrap();
    assert_eq!(gf.nets, vec![bd.net_by_name("GND").map(|n| n.id).unwrap()]);
    // witness point on the crossing track lies inside the region
    let cf = f.iter().find(|x| x.objs[0] == ids.cross.0).unwrap();
    assert!(
        cf.at.x >= 10 * MM - UM
            && cf.at.x <= 14 * MM + UM
            && (cf.at.y - 12 * MM).abs() <= 100 * UM + UM,
        "{:?}",
        cf.at
    );
    // the default check set includes the keep-out check
    assert!(CheckOpts::default().keepouts);
    assert_eq!(check_keepouts(&g, bd).len(), 5);
}

#[test]
fn pours_cut_by_keepouts_are_keepout_clean() {
    let (mut b, _) = board();
    let gnd = b.board().net_by_name("GND").map(|n| n.id);
    for l in 0..2u8 {
        let zone = Contour::rect(Rect::new(Point::new(MM, MM), Point::new(39 * MM, 29 * MM)));
        b.add_polygon("GND", Layer::Copper(l), zone, gnd, PourSettings::default());
    }
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(PourCache::RECOMMENDED_TILE);
    cache.pour_all(&mut g, &mut b, &rule);
    let f = ko_findings(&g, b.board());
    let pours: Vec<u64> = b.board().polygons().iter().map(|p| p.id.0).collect();
    assert!(
        f.iter().all(|x| !pours.contains(&x.objs[0])),
        "pour copper reported against a keep-out: {f:?}"
    );
    assert_eq!(f.len(), 5, "{f:?}"); // incl. U1 pad ↔ U1 keep-out (probe K1)
}

/// Live report = `check_all` through moves of copper and keep-outs, a flag
/// toggle, a removal and a keep-out region added.
#[test]
fn online_keepout_findings_follow_edits() {
    let (mut b, ids) = board();
    let gnd = b.board().net_by_name("GND").map(|n| n.id);
    let zone = Contour::rect(Rect::new(Point::new(MM, MM), Point::new(39 * MM, 29 * MM)));
    b.add_polygon("GND", Layer::Copper(0), zone, gnd, PourSettings::default());
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(PourCache::RECOMMENDED_TILE);
    cache.pour_all(&mut g, &mut b, &rule);
    let opts = CheckOpts::default();
    let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
    let n_ko =
        |v: &[tr_geom::check::Finding]| v.iter().filter(|f| f.kind == FindingKind::Keepout).count();
    // +1 everywhere: U1's pad under U1's own keep-out (RefEDA probe K1)
    assert_eq!(n_ko(&oc.findings()), 5);
    type Edit = Box<dyn Fn(&mut BoardBuilder)>;
    let (far, region, ko_trk, near, fill) = (ids.far, ids.region, ids.ko_trk, ids.near, ids.fill);
    let steps: Vec<(&str, Edit, usize)> = vec![
        (
            "far track onto the region",
            Box::new(move |b| assert!(b.translate(far, Point::new(-2 * MM, -4 * MM)))),
            6,
        ),
        (
            "region 6 mm right",
            Box::new(move |b| assert!(b.translate(region, Point::new(6 * MM, 0)))),
            3,
        ),
        (
            "keep-out flag off",
            Box::new(move |b| b.track_mut(ko_trk).unwrap().flags.keepout = false),
            2,
        ),
        (
            "keep-out flag on",
            Box::new(move |b| b.track_mut(ko_trk).unwrap().flags.keepout = true),
            3,
        ),
        (
            "near track into the fill",
            Box::new(move |b| assert!(b.translate(near, Point::new(17 * MM, -3 * MM)))),
            4,
        ),
        (
            "fill removed",
            Box::new(move |b| assert!(b.remove(fill).is_some())),
            3,
        ),
        (
            "new keep-out region over the far track",
            Box::new(|b| {
                let sq = Contour::rect(Rect::new(
                    Point::new(11 * MM, 8 * MM),
                    Point::new(15 * MM, 15 * MM),
                ));
                b.add_region(
                    Layer::KeepOut,
                    tr_model::Shape::new(sq),
                    RegionKind::Copper,
                    None,
                );
            }),
            6,
        ),
    ];
    for (what, edit, want) in steps {
        edit(&mut b);
        let applied = cache.apply(&mut g, &mut b, &rule);
        oc.update(&g, b.board(), &rule, Some(&cache), &applied);
        let live = oc.findings();
        let full = check_all(&g, b.board(), Some(&cache), &opts);
        assert_eq!(live, full, "{what}: live vs check_all");
        let ko: Vec<_> = live
            .iter()
            .filter(|f| f.kind == FindingKind::Keepout)
            .map(|f| (f.layer, f.objs.clone(), f.actual.round()))
            .collect();
        assert_eq!(ko.len(), want, "{what}: {ko:?}");
    }
}

/// Model `Keepout` objects (the editor's own keep-outs, restriction flags):
/// copper of a restricted kind overlapping one is reported with gap 0
/// (touching the edge is allowed, like the pour cut); unrestricted kinds and
/// other layers are not.
#[test]
fn model_keepouts_report_overlapping_restricted_copper() {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 30 * MM)));
    let sig = b.net("SIG");
    let gnd = b.net("GND");
    b.add_rule(
        "all",
        2,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: RULE },
    );
    let area = |x0, y0, x1, y1| {
        KeepoutGeom::Area(tr_model::Shape::new(Contour::rect(Rect::new(
            Point::new(x0, y0),
            Point::new(x1, y1),
        ))))
    };
    let ko = b.add_keepout(
        LayerSet::One(Layer::Copper(0)),
        area(20 * MM, 2 * MM, 24 * MM, 6 * MM),
        KeepoutRestrict {
            pads: false,
            ..KeepoutRestrict::default()
        },
    );
    let w = 200 * UM;
    let t = Layer::Copper(0);
    let cross = b.add_track(
        t,
        Point::new(18 * MM, 4 * MM),
        Point::new(22 * MM, 4 * MM),
        w,
        Some(sig),
    );
    // ends exactly on the edge (cap touching): allowed
    let touch = b.add_track(
        t,
        Point::new(18 * MM, 3 * MM),
        Point::new(20 * MM - w / 2, 3 * MM),
        w,
        Some(sig),
    );
    // 10 µm away: allowed (no rule gap for model keep-outs)
    let near = b.add_track(
        t,
        Point::new(18 * MM, 5 * MM),
        Point::new(20 * MM - w / 2 - 10 * UM, 5 * MM),
        w,
        Some(sig),
    );
    let bottom = b.add_track(
        Layer::Copper(1),
        Point::new(18 * MM, 4 * MM),
        Point::new(22 * MM, 4 * MM),
        w,
        Some(sig),
    );
    let via = b.add_via(Point::new(23 * MM, 5 * MM), 600 * UM, 300 * UM, Some(gnd));
    let pad = b.add_smd_pad(
        None,
        "1",
        Point::new(23 * MM, 3 * MM),
        t,
        PadShape::rect(MM / 2, MM / 2),
        Some(sig),
    );
    let zone = Contour::rect(Rect::new(Point::new(MM, MM), Point::new(39 * MM, 29 * MM)));
    b.add_polygon("GND", t, zone, Some(gnd), PourSettings::default());
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(PourCache::RECOMMENDED_TILE);
    cache.pour_all(&mut g, &mut b, &rule);
    let got = |g: &tr_geom::board::GeomBoard, b: &Board| -> Vec<(u8, u64, u64)> {
        ko_findings(g, b)
            .iter()
            .map(|x| (x.layer.unwrap(), x.objs[0], x.objs[1]))
            .collect()
    };
    let mut want = vec![(0, cross.0, ko.0), (0, via.0, ko.0)];
    want.sort();
    assert_eq!(got(&g, b.board()), want);
    for clean in [touch.0, near.0, bottom.0, pad.0] {
        assert!(got(&g, b.board()).iter().all(|x| x.1 != clean));
    }
    // live: restrict pads too (replace the keep-out), move the via out, remove it
    let opts = CheckOpts::default();
    let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
    assert!(b.remove(ko).is_some());
    let ko2 = b.add_keepout(
        LayerSet::One(t),
        area(20 * MM, 2 * MM, 24 * MM, 6 * MM),
        KeepoutRestrict::default(),
    );
    let mut step = |b: &mut BoardBuilder, what: &str, want: Vec<(u8, u64, u64)>| {
        let applied = cache.apply(&mut g, b, &rule);
        oc.update(&g, b.board(), &rule, Some(&cache), &applied);
        let live = oc.findings();
        assert_eq!(
            live,
            check_all(&g, b.board(), Some(&cache), &opts),
            "{what}: live vs check_all"
        );
        let mut ko: Vec<_> = live
            .iter()
            .filter(|f| f.kind == FindingKind::Keepout)
            .map(|f| (f.layer.unwrap(), f.objs[0], f.objs[1]))
            .collect();
        ko.sort();
        let mut want = want;
        want.sort();
        assert_eq!(ko, want, "{what}");
    };
    step(
        &mut b,
        "pads restricted",
        vec![(0, cross.0, ko2.0), (0, via.0, ko2.0), (0, pad.0, ko2.0)],
    );
    assert!(b.translate(via, Point::new(5 * MM, 0)));
    step(
        &mut b,
        "via moved out",
        vec![(0, cross.0, ko2.0), (0, pad.0, ko2.0)],
    );
    assert!(b.remove(ko2).is_some());
    step(&mut b, "keep-out removed", vec![]);
}

mod rule_areas {
    use tr_geom::model::{check_keepouts, from_model, pour_all, ModelClearance};
    use tr_geom::shape::{MM, NM, UM};
    use tr_model::{
        Board, BoardBuilder, Contour, KeepoutGeom, KeepoutId, KeepoutRestrict, Layer, LayerSet,
        PadShape, PadShapeKind, Point, PourSettings, Rect, Shape,
    };

    fn square(mm: i64) -> Contour {
        Contour::rect(Rect::new(Point::new(0, 0), Point::new(mm * MM, mm * MM)))
    }
    fn area(b: &mut BoardBuilder, c: Contour) -> KeepoutId {
        b.add_keepout(
            LayerSet::One(Layer::Copper(0)),
            KeepoutGeom::Area(Shape::new(c)),
            KeepoutRestrict {
                vias: false,
                ..KeepoutRestrict::default()
            },
        )
    }
    fn found(b: &BoardBuilder) -> usize {
        check_keepouts(&from_model(b.board()), b.board()).len()
    }

    /// The fill around a round area is a polygon whose chords cut into the circle by up to the arc tolerance.
    #[test]
    fn our_own_pour_around_a_round_area_is_clean_and_a_real_overlap_is_not() {
        let at = Point::new(30 * MM, 30 * MM);
        for radius in [MM / 2, 2 * MM, 4 * MM, 20 * MM] {
            for arc_tolerance in [0, 5 * UM, tr_model::units::mil(0.5), 25 * UM, 100 * UM] {
                let mut b = Board::builder(2, 1_600 * UM);
                b.outline(square(60));
                let gnd = b.net("GND");
                // the pour keeps the pieces that reach its net
                let corner = Point::new(55 * MM, 5 * MM);
                b.add_via(corner, 600 * UM, 300 * UM, Some(gnd));
                let s = PourSettings {
                    arc_tolerance,
                    ..PourSettings::default()
                };
                b.add_polygon("P", Layer::Copper(0), square(60), Some(gnd), s);
                let ko = area(&mut b, Contour::circle(at, radius));
                let rule = ModelClearance::new(b.board());
                let mut g = from_model(b.board());
                pour_all(&mut g, &mut b, &rule);
                let what = format!("radius {radius}, arc tolerance {arc_tolerance}");
                assert_eq!(found(&b), 0, "{what}");
                // the same fill with an area that reaches 150 µm into it
                b.remove(ko);
                let wider = area(&mut b, Contour::circle(at, radius + 150 * UM));
                assert_eq!(found(&b), 1, "{what}");
                b.remove(wider);
                // and one far smaller than the fill, deep inside it
                let r = Rect::new(Point::new(2 * MM, 2 * MM), Point::new(3 * MM, 3 * MM));
                area(&mut b, Contour::rect(r));
                assert_eq!(found(&b), 1, "{what}");
            }
        }
    }

    /// A fill is one object of several pieces; one that lies whole inside the area crosses none of its edges.
    #[test]
    fn a_piece_of_a_pour_inside_an_area_is_found_whatever_the_other_pieces_do() {
        let rect = |x: i64, y: i64, w: i64| {
            let (a, z) = (Point::new(x, y), Point::new(x + w, y + w));
            Contour::rect(Rect::new(a, z))
        };
        let pieces = [(2 * MM, 2 * MM), (20 * MM, 20 * MM)];
        for (ko, n) in [
            (rect(19 * MM, 19 * MM, 5 * MM), 1),
            (rect(MM, MM, 5 * MM), 1),
            // inside a piece, across an edge, between the pieces, and along an edge
            (rect(20 * MM + 100 * UM, 20 * MM + 100 * UM, 200 * UM), 1),
            (rect(21 * MM - 100 * UM, 20 * MM, 5 * MM), 1),
            (rect(8 * MM, 8 * MM, 5 * MM), 0),
            (rect(21 * MM - 10 * UM, 20 * MM, 5 * MM), 0),
        ] {
            let mut b = Board::builder(2, 1_600 * UM);
            b.outline(square(60));
            let s = PourSettings::default();
            let p = b.add_polygon("P", Layer::Copper(0), square(60), None, s);
            let fill = pieces.map(|(x, y)| Shape::new(rect(x, y, MM)));
            b.polygon_mut(p).unwrap().fill = Some(fill.into());
            area(&mut b, ko.clone());
            assert_eq!(found(&b), n, "{ko:?}");
        }
    }

    /// An area with a hole far away (a damaged file) is checked like any other, beyond the range of the polygon overlay
    /// too.
    #[test]
    fn an_area_with_a_hole_far_away_is_still_checked() {
        let rect = |x: i64, w: i64| {
            let (a, z) = (Point::new(x, x), Point::new(x + w, x + w));
            Contour::rect(Rect::new(a, z))
        };
        for far in [30 * MM, 1_500 * MM, 3_000 * MM, 500_000 * MM] {
            for (at, n) in [(5 * MM, 1), (20 * MM, 0)] {
                let mut b = Board::builder(2, 1_600 * UM);
                b.outline(square(60));
                let s = PourSettings::default();
                let p = b.add_polygon("P", Layer::Copper(0), square(60), None, s);
                b.polygon_mut(p).unwrap().fill = Some(vec![Shape::new(rect(at, MM))]);
                let holed = Shape {
                    outer: rect(4 * MM, 5 * MM),
                    holes: vec![rect(far, MM)],
                };
                b.add_keepout(
                    LayerSet::One(Layer::Copper(0)),
                    KeepoutGeom::Area(holed),
                    KeepoutRestrict::default(),
                );
                assert_eq!(found(&b), n, "hole at {far}, copper at {at}");
            }
        }
    }

    /// A track under 1 µm wide and a pad whose corner radius is within the allowed overlap are copper like any other:
    /// whole inside an area they are found, and at its edge they follow the same 500 nm as wide copper.
    #[test]
    fn thin_copper_and_a_pad_with_a_tiny_corner_radius_inside_an_area_are_found() {
        let top = Layer::Copper(0);
        let rounded = |x: i64, y: i64| PadShape::Simple {
            kind: PadShapeKind::RoundedRect { radius_pct: 1 },
            size_x: x,
            size_y: y,
            offset: Point::new(0, 0),
        };
        let with = |copper: &dyn Fn(&mut BoardBuilder)| {
            let mut b = Board::builder(2, 1_600 * UM);
            b.outline(Contour::rect(Rect::new(
                Point::new(-10 * MM, -10 * MM),
                Point::new(30 * MM, 30 * MM),
            )));
            area(&mut b, square(16));
            copper(&mut b);
            found(&b)
        };
        let pad = |at: Point, x: i64, y: i64| {
            with(&|b| {
                b.add_smd_pad(None, "1", at, top, rounded(x, y), None);
            })
        };
        let track = |a: Point, z: Point| {
            with(&|b| {
                b.add_track(top, a, z, 800 * NM, None);
            })
        };
        // corner radius 400 nm and 500 nm, and a track 800 nm wide, all far from every edge of the area
        for (x, y) in [(2 * MM, 80 * UM), (100 * UM, 100 * UM)] {
            assert_eq!(pad(Point::new(8 * MM, 8 * MM), x, y), 1, "pad {x} x {y}");
            // the same pad next to the area
            assert_eq!(pad(Point::new(-5 * MM, 8 * MM), x, y), 0, "pad {x} x {y}");
        }
        let (a, z) = (Point::new(4 * MM, 8 * MM), Point::new(12 * MM, 8 * MM));
        assert_eq!(track(a, z), 1);
        // at the left and the lower edge (x = 0, y = 0): 490 nm inside passes, 510 nm is reported
        for (depth, n) in [(0, 0), (490 * NM, 0), (510 * NM, 1), (10 * UM, 1)] {
            let side = 100 * UM;
            let got = pad(Point::new(depth - side / 2, 8 * MM), side, side);
            assert_eq!(got, n, "pad {depth} inside");
            // the round end of a track, then its long side
            let end = depth - 400 * NM;
            let got = track(Point::new(-MM, 8 * MM), Point::new(end, 8 * MM));
            assert_eq!(got, n, "track end {depth} inside");
            let got = track(Point::new(-MM, end), Point::new(20 * MM, end));
            assert_eq!(got, n, "track side {depth} inside");
        }
    }

    /// Random areas in random fills of several pieces, compared with the boolean intersection of the polygons.
    #[test]
    fn random_areas_agree_with_the_polygon_intersection() {
        use tr_geom::boolean::{area as size, intersection, offset, to_polys, Join};
        let mut seed = 7_u64;
        let mut below = |n: i64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((seed >> 33) as i64) % n
        };
        let settings = PourSettings::default();
        // what the check allows: the arc tolerance of the pour and the one of the area
        let tol = settings.arc_tolerance + 2 * UM;
        let (mut hits, mut clean) = (0, 0);
        for round in 0..600 {
            let mut star = |at: Point, most: i64| {
                let n = 3 + below(9);
                let ray = |i: i64, r: i64| {
                    let (s, c) = (i as f64 / n as f64 * std::f64::consts::TAU).sin_cos();
                    let (x, y) = ((r as f64 * c) as i64, (r as f64 * s) as i64);
                    Point::new(at.x + x, at.y + y)
                };
                let pts: Vec<Point> = (0..n).map(|i| ray(i, most / 4 + below(most))).collect();
                Contour::from_points(pts)
            };
            // pieces in cells of their own, one of them with a hole
            let cell = |x: i64| Point::new((10 + 14 * x) * MM, 15 * MM);
            let mut fill: Vec<Shape> = (0..3).map(|x| Shape::new(star(cell(x), 5 * MM))).collect();
            fill[1].holes = vec![star(cell(1), 800 * UM)];
            let most = [300 * UM, 2 * MM, 12 * MM][round % 3];
            let place = round as i64;
            let at = Point::new(
                place * 7_919 % 45_000 * UM,
                (5_000 + place * 3_557 % 21_000) * UM,
            );
            let ko = star(at, most);
            let mut b = Board::builder(2, 1_600 * UM);
            b.outline(square(60));
            let p = b.add_polygon("P", Layer::Copper(0), square(60), None, settings);
            b.polygon_mut(p).unwrap().fill = Some(fill);
            area(&mut b, ko.clone());
            let g = from_model(b.board());
            let copper = &g.iter().next().unwrap().parts[0].shape;
            let ko = tr_geom::model::poly_of(&Shape::new(ko), 2 * UM);
            let ko = to_polys(&tr_geom::shape::Shape::Polygon(ko), 2 * UM, false);
            let inner = offset(&ko, -tol, Join::Miter(0.5));
            let common = size(&intersection(&to_polys(copper, 2 * UM, false), &inner));
            assert_eq!(
                found(&b),
                usize::from(common > 0.0),
                "round {round}: {common}"
            );
            *(if common > 0.0 { &mut hits } else { &mut clean }) += 1;
        }
        assert!(hits > 100 && clean > 100, "{hits} {clean}");
    }
}
