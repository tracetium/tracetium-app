//! Keep-out primitives as pour keep-outs (main's R3 RefEDA DRC finding 1,
//! DESIGN.md §6v): tracks / arcs / fills / regions on the Keep-Out layer
//! restrict every copper layer, copper primitives with the keep-out flag
//! their own layer; the pour keeps the clearance rule (incl. a per-kind
//! table entry) from them; edits of them re-zone cached pours.

use tr_geom::dist::contains_point;
use tr_geom::model::{
    from_model, is_keepout_prim, keepout_gap, pour_all, ModelClearance, PourCache,
};
use tr_geom::shape::*;
use tr_model::*;

const RULE: Coord = 150 * UM;
const GND_RULE: Coord = MM;

fn board() -> (BoardBuilder, RegionId, TrackId, FillId) {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 30 * MM)));
    let gnd = b.net("GND");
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
    // fills keep only 0.5 mm in the GND rule's per-kind table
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
    // keep-out flagged track on the bottom copper layer
    let trk = b.add_track(
        Layer::Copper(1),
        Point::new(20 * MM, 20 * MM),
        Point::new(30 * MM, 20 * MM),
        200 * UM,
        None,
    );
    b.track_mut(trk).unwrap().flags.keepout = true;
    // keep-out fill on the Keep-Out layer
    let fill = b.add_fill(
        Layer::KeepOut,
        Point::new(30 * MM, 5 * MM),
        Point::new(34 * MM, 8 * MM),
        0.0,
        None,
    );
    b.add_via(Point::new(5 * MM, 25 * MM), 600 * UM, 300 * UM, Some(gnd));
    for l in 0..2u8 {
        let zone = Contour::rect(Rect::new(Point::new(MM, MM), Point::new(39 * MM, 29 * MM)));
        b.add_polygon(
            "GND",
            Layer::Copper(l),
            zone,
            Some(gnd),
            PourSettings::default(),
        );
    }
    let _ = b.take_changes();
    (b, region, trk, fill)
}

fn fill_has(b: &Board, layer: u8, p: Pt) -> bool {
    b.polygons()
        .iter()
        .filter(|x| x.layer == Layer::Copper(layer))
        .any(|x| {
            x.fill.iter().flatten().any(|s| {
                contains_point(
                    &tr_geom::shape::Shape::Polygon(tr_geom::model::poly_of(s, 1)),
                    p,
                )
            })
        })
}

/// (layer, point, poured?) probes around the three keep-outs at `dx` shift of the region.
fn probes(dx: Coord) -> Vec<(u8, Pt, bool)> {
    let mut v = Vec::new();
    for l in 0..2u8 {
        // region: 1 mm rule, both layers
        v.push((l, Pt::new(12 * MM + dx, 12 * MM), false));
        v.push((
            l,
            Pt::new(14 * MM + dx + GND_RULE - 20 * UM, 12 * MM),
            false,
        ));
        v.push((
            l,
            Pt::new(14 * MM + dx + GND_RULE + 100 * UM, 12 * MM),
            true,
        ));
        // fill: 0.5 mm table entry, both layers
        v.push((l, Pt::new(32 * MM, 8 * MM + 500 * UM - 20 * UM), false));
        v.push((l, Pt::new(32 * MM, 8 * MM + 500 * UM + 100 * UM), true));
    }
    // flagged track: bottom only
    v.push((
        1,
        Pt::new(25 * MM, 20 * MM + 100 * UM + GND_RULE - 20 * UM),
        false,
    ));
    v.push((
        1,
        Pt::new(25 * MM, 20 * MM + 100 * UM + GND_RULE + 100 * UM),
        true,
    ));
    v.push((0, Pt::new(25 * MM, 20 * MM), true));
    v
}

fn check(b: &Board, dx: Coord, what: &str) {
    for (l, p, want) in probes(dx) {
        assert_eq!(fill_has(b, l, p), want, "{what}: layer {l} at {p:?}");
    }
}

#[test]
fn keepout_primitives_cut_pours_with_their_rule_gap() {
    let (mut b, _, _, _) = board();
    let p = b.board().polygons().iter().next().unwrap().clone();
    assert_eq!(keepout_gap(b.board(), &p, "Region", None), GND_RULE);
    assert_eq!(keepout_gap(b.board(), &p, "Fill", None), 500 * UM);
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    pour_all(&mut g, &mut b, &rule);
    check(b.board(), 0, "pour_all");
    // the keep-outs are no copper: the DRC sees only the pours and the via
    assert_eq!(g.iter().count(), 3);
}

#[test]
fn keepout_edits_rezone_cached_pours() {
    let (mut b, region, trk, fill) = board();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(PourCache::RECOMMENDED_TILE);
    cache.pour_all(&mut g, &mut b, &rule);
    check(b.board(), 0, "cached pour_all");
    // move the region 6 mm right
    b.translate(region, Point::new(6 * MM, 0));
    cache.apply(&mut g, &mut b, &rule);
    check(b.board(), 6 * MM, "region moved");
    assert!(
        fill_has(b.board(), 0, Pt::new(12 * MM, 12 * MM)),
        "old region area poured again"
    );
    // clear the keep-out flag of the track: bottom pour runs over it now (no net: other net → clearance)
    b.track_mut(trk).unwrap().flags.keepout = false;
    cache.apply(&mut g, &mut b, &rule);
    assert!(fill_has(
        b.board(),
        1,
        Pt::new(25 * MM, 20 * MM + 100 * UM + GND_RULE + 100 * UM)
    ));
    // and remove the keep-out fill
    b.remove(fill);
    cache.apply(&mut g, &mut b, &rule);
    for l in 0..2u8 {
        assert!(
            fill_has(b.board(), l, Pt::new(32 * MM, 7 * MM)),
            "removed keep-out fill area poured on {l}"
        );
    }
    // the incremental result equals a fresh pour of the edited board
    let mut fb = BoardBuilder::from_board(b.board().clone());
    let _ = fb.take_changes();
    let fr = ModelClearance::new(fb.board());
    let mut fg = from_model(fb.board());
    let mut fc = PourCache::new(PourCache::RECOMMENDED_TILE);
    fc.pour_all(&mut fg, &mut fb, &fr);
    let area = |b: &Board| -> Vec<f64> {
        b.polygons()
            .iter()
            .map(|p| {
                p.fill
                    .iter()
                    .flatten()
                    .map(|s| {
                        tr_geom::boolean::area(&tr_geom::boolean::to_polys(
                            &tr_geom::shape::Shape::Polygon(tr_geom::model::poly_of(s, 1)),
                            1,
                            false,
                        ))
                    })
                    .sum::<f64>()
            })
            .collect()
    };
    let (x, y) = (area(b.board()), area(fb.board()));
    for (a, c) in x.iter().zip(&y) {
        assert!(
            (a - c).abs() <= 1e-6 * c,
            "incremental {x:?} vs fresh {y:?}"
        );
    }
}

/// Q-520 (measured): a named region is on no output, but a pour keeps the clearance of a solid region without a net
/// from it: on its layer, with the keep-out flag and on the Keep-Out layer.
#[test]
fn a_pour_keeps_its_clearance_from_a_named_region() {
    let gap = |kind: RegionKind, layer: Layer, keepout: bool| {
        let mut b = Board::builder(2, MM * 16 / 10);
        b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 30 * MM)));
        let gnd = b.net("GND");
        let rule = RuleKind::Clearance { gap: RULE };
        b.add_rule("all", 1, Scope::All, Scope::All, rule);
        let square = |a: i64, z: i64| {
            Contour::rect(Rect::new(
                Point::new(a * MM, a * MM),
                Point::new(z * MM, z * MM),
            ))
        };
        let top = Layer::Copper(0);
        let r = b.add_region(layer, tr_model::Shape::new(square(10, 14)), kind, None);
        b.region_mut(r).unwrap().flags.keepout = keepout;
        // (a pour without a pad or via of its net would be dead copper)
        b.add_via(Point::new(5 * MM, 25 * MM), 600 * UM, 300 * UM, Some(gnd));
        b.add_polygon("P", top, square(2, 28), Some(gnd), PourSettings::default());
        let board = b.clone().build();
        let on_every_layer = layer == Layer::KeepOut;
        assert_eq!(is_keepout_prim(&board, r.into()), keepout || on_every_layer);
        let mut g = from_model(&board);
        pour_all(&mut g, &mut b, &ModelClearance::new(&board));
        let poured = b.build();
        // copper right of the square, on the line through its middle
        let copper = |x: Coord| fill_has(&poured, 0, Pt::new(x, 12 * MM));
        assert!(!copper(12 * MM), "{kind:?}: copper on the region");
        (0..MM)
            .step_by(UM as usize)
            .find(|d| copper(14 * MM + d))
            .unwrap()
    };
    let top = Layer::Copper(0);
    for (layer, keepout) in [(top, false), (top, true), (Layer::KeepOut, false)] {
        let named = gap(RegionKind::Named, layer, keepout);
        let copper = gap(RegionKind::Copper, layer, keepout);
        // the hole around a region that is no keep-out has the measured outline: the corner of an octagon around the
        // rule circle points at the pour (tests/it/clearance_outline.rs)
        let measured = (RULE as f64 / (std::f64::consts::PI / 8.0).cos()) as Coord;
        let free = !keepout && layer != Layer::KeepOut;
        let least = if free { measured } else { RULE };
        assert!(
            (least..least + 5 * UM).contains(&named),
            "{layer:?} {named}"
        );
        assert!((named - copper).abs() <= 2 * UM, "{named} {copper}");
    }
}
