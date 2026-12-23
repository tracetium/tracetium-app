//! `stored::check_stored` – DRC of a board as stored (poured copper = stored
//! fills, per-pour arc tolerance).

use std::collections::{BTreeMap, BTreeSet};
use tr_geom::drc::check_board;
use tr_geom::model::{
    check_board_edge, from_model, FillForm, ModelClearance, PourCache, OUTLINE_ID,
};
use tr_geom::shape::{MM, UM};
use tr_geom::stored::{check_stored, StoredOpts};
use tr_model::*;

/// The board-level way of checking poured copper: every stored fill piece
/// becomes a copper region of the pour's net, the polygon is removed, then a
/// 1 µm / max-arc-tolerance filter. Pairs are mapped back to polygon ids.
type Pairs = BTreeSet<(u8, u64, u64)>;

fn via_regions(b: &Board) -> (Pairs, Pairs) {
    let mut e = BoardBuilder::from_board(b.clone());
    let mut owner: BTreeMap<u64, u64> = BTreeMap::new();
    let mut tol_of: BTreeMap<u64, Coord> = BTreeMap::new();
    for p in b.polygons().iter().filter(|p| p.fill.is_some()) {
        for sh in p.fill.clone().unwrap() {
            let r = e.add_region(p.layer, sh, RegionKind::Copper, p.net);
            owner.insert(ObjectId::from(r).0, p.id.0);
        }
        tol_of.insert(p.id.0, p.settings.arc_tolerance.max(UM));
        e.remove(p.id);
    }
    let poured = e.build();
    let g = from_model(&poured);
    let rule = ModelClearance::new(&poured);
    let map = |id: u64| *owner.get(&id).unwrap_or(&id);
    let tol = |id: u64| *tol_of.get(&map(id)).unwrap_or(&UM) as f64;
    let keep = |a: u64, b: u64, actual: f64, req: Coord| {
        actual <= 0.0 || actual + tol(a).max(tol(b)) < req as f64
    };
    let clr = check_board(&g, &rule)
        .into_iter()
        .filter(|v| keep(v.a, v.b, v.actual, v.required))
        .map(|v| {
            let (a, b) = (map(v.a), map(v.b));
            (v.layer, a.min(b), a.max(b))
        })
        .collect();
    let edge = check_board_edge(&g, &poured)
        .into_iter()
        .filter(|v| keep(v.a, v.b, v.actual, v.required))
        .map(|v| (v.layer, map(v.a), v.b))
        .collect();
    (clr, edge)
}

fn poured_board(seed: u64, arc_tol: Coord) -> BoardBuilder {
    use tr_geom::synth::{generate, GenSpec};
    let s = generate(&GenSpec {
        n_layers: 2,
        size: 30 * MM,
        pads: 200,
        tracks: 800,
        vias: 60,
        nets: 40,
        seed,
    });
    let mut b = BoardBuilder::from_board(s.board);
    let n2 = b.board().net_by_name("N2").unwrap().id;
    let settings = PourSettings {
        arc_tolerance: arc_tol,
        ..PourSettings::default()
    };
    b.add_polygon(
        "GND",
        Layer::Copper(0),
        Contour::rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 30 * MM))),
        Some(s.gnd),
        settings,
    );
    b.add_polygon(
        "N2",
        Layer::Copper(1),
        Contour::rect(Rect::new(
            Point::new(-2 * MM, 5 * MM),
            Point::new(20 * MM, 20 * MM),
        )),
        Some(n2),
        PourSettings {
            priority: 1,
            ..settings
        },
    );
    let mut g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    PourCache::with_form(5 * MM, FillForm::Merged).pour_all(&mut g, &mut b, &rule);
    b.take_changes();
    b
}

#[test]
fn stored_check_equals_fills_as_regions() {
    for seed in [3u64, 8] {
        let mut b = poured_board(seed, 5 * UM);
        // some edits after the pour: the stored fills are stale -> real violations against poured copper
        let tracks: Vec<_> = b.board().tracks().iter().map(|t| t.id).collect();
        for (k, id) in tracks.iter().enumerate().step_by(7) {
            let t = b.track_mut(*id).unwrap();
            let d = Point::new(
                ((k % 7) as Coord - 3) * 300 * UM,
                ((k % 5) as Coord - 2) * 300 * UM,
            );
            t.start = t.start + d;
            t.end = t.end + d;
        }
        let board = b.build();
        let r = check_stored(&board, &StoredOpts::default());
        let (clr, edge) = via_regions(&board);
        let got: BTreeSet<_> = r.clearance.iter().map(|v| (v.layer, v.a, v.b)).collect();
        assert_eq!(got.len(), r.clearance.len(), "one violation per pair");
        assert_eq!(got, clr, "seed {seed}");
        let got_e: BTreeSet<_> = r.edge.iter().map(|v| (v.layer, v.a, v.b)).collect();
        assert_eq!(got_e, edge, "seed {seed}");
        assert!(r
            .clearance
            .iter()
            .any(|v| board.kind_of(ObjectId(v.a)) == Some(ObjKind::Polygon)
                || board.kind_of(ObjectId(v.b)) == Some(ObjKind::Polygon)));
        // the N2 pour outline sticks out of the board, but the pour keeps off
        // the edge (run 13: board contours are kept clear by a few nm even
        // without an edge rule, the check reports copper touching them)
        assert!(
            !r.edge.iter().any(
                |v| board.kind_of(ObjectId(v.a)) == Some(ObjKind::Polygon) && v.b == OUTLINE_ID
            ),
            "pour copper on the board edge: {:?}",
            r.edge
        );
        // serial == parallel
        let s = check_stored(
            &board,
            &StoredOpts {
                parallel: false,
                ..StoredOpts::default()
            },
        );
        assert_eq!(s, r);
    }
}

#[test]
fn pour_arc_tolerance_is_per_polygon() {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 30 * MM)));
    b.add_rule(
        "all",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 200 * UM },
    );
    let gnd = b.net("GND");
    let sig = b.net("SIG");
    let pwr = b.net("PWR");
    let rect = |x0, x1| {
        tr_model::Shape::new(Contour::rect(Rect::new(
            Point::new(x0, 2 * MM),
            Point::new(x1, 12 * MM),
        )))
    };
    // polygon with a 5 µm arc tolerance, stored fill ending at x = 10 mm
    let coarse = PourSettings {
        arc_tolerance: 5 * UM,
        ..PourSettings::default()
    };
    let p1 = b.add_polygon(
        "GND",
        Layer::Copper(0),
        rect(MM, 10 * MM).outer,
        Some(gnd),
        coarse,
    );
    b.polygon_mut(p1).unwrap().fill = Some(vec![rect(MM, 10 * MM)]);
    // polygon with a 0.5 µm tolerance (clamped to 1 µm), fill ending at x = 30 mm
    let fine = PourSettings {
        arc_tolerance: UM / 2,
        ..PourSettings::default()
    };
    let p2 = b.add_polygon(
        "PWR",
        Layer::Copper(0),
        rect(20 * MM, 30 * MM).outer,
        Some(pwr),
        fine,
    );
    b.polygon_mut(p2).unwrap().fill = Some(vec![rect(20 * MM, 30 * MM)]);
    // tracks 3 µm short of the rule to each fill (width 0.2 mm, edge at 200 - 3 µm)
    let hw = 100 * UM;
    let x1 = 10 * MM + 197 * UM + hw;
    let t1 = b.add_track(
        Layer::Copper(0),
        Point::new(x1, 4 * MM),
        Point::new(x1, 10 * MM),
        2 * hw,
        Some(sig),
    );
    let x2 = 30 * MM + 197 * UM + hw;
    let t2 = b.add_track(
        Layer::Copper(0),
        Point::new(x2, 4 * MM),
        Point::new(x2, 10 * MM),
        2 * hw,
        Some(sig),
    );
    // two tracks of different nets 3 µm short of each other
    let y = 20 * MM;
    b.add_track(
        Layer::Copper(0),
        Point::new(5 * MM, y),
        Point::new(15 * MM, y),
        2 * hw,
        Some(sig),
    );
    b.add_track(
        Layer::Copper(0),
        Point::new(5 * MM, y + 397 * UM),
        Point::new(15 * MM, y + 397 * UM),
        2 * hw,
        Some(pwr),
    );
    let board = b.build();
    let r = check_stored(&board, &StoredOpts::default());
    let pairs: Vec<_> = r.clearance.iter().map(|v| (v.a, v.b)).collect();
    assert!(
        !pairs.contains(&(p1.0, t1.0)),
        "coarse pour: 3 µm short is within its arc tolerance"
    );
    assert!(
        pairs.contains(&(p2.0, t2.0)),
        "fine pour: 3 µm short is a violation"
    );
    assert_eq!(r.clearance.len(), 2, "{:?}", r.clearance);
    let v = r.clearance.iter().find(|v| v.a == p2.0).unwrap();
    assert!((v.actual - 197.0 * UM as f64).abs() < 2.0, "{}", v.actual);
    // without the pour tolerance every pair 3 µm short is reported
    let all = check_stored(
        &board,
        &StoredOpts {
            pour_arc_tol: false,
            ..StoredOpts::default()
        },
    );
    assert_eq!(all.clearance.len(), 3);
    assert!(r.edge.is_empty() && all.edge.is_empty());
}

/// Run 36: the stored DRC reports copper ↔ keep-out like RefEDA's DRC (main's
/// R3 finding 1), with the per-polygon arc tolerance of the copper side.
#[test]
fn stored_check_reports_keepouts_with_pour_tolerance() {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 30 * MM)));
    b.add_rule(
        "all",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 200 * UM },
    );
    let gnd = b.net("GND");
    let sig = b.net("SIG");
    let ko = Contour::rect(Rect::new(
        Point::new(15 * MM, 2 * MM),
        Point::new(18 * MM, 12 * MM),
    ));
    let region = b.add_region(
        Layer::KeepOut,
        tr_model::Shape::new(ko),
        RegionKind::Copper,
        None,
    );
    let rect = |x0, x1| {
        tr_model::Shape::new(Contour::rect(Rect::new(
            Point::new(x0, 2 * MM),
            Point::new(x1, 12 * MM),
        )))
    };
    let x = 15 * MM - 197 * UM; // 3 µm short of the 200 µm keep-out gap
    let coarse = PourSettings {
        arc_tolerance: 5 * UM,
        ..PourSettings::default()
    };
    let p1 = b.add_polygon(
        "GND",
        Layer::Copper(0),
        rect(MM, x).outer,
        Some(gnd),
        coarse,
    );
    b.polygon_mut(p1).unwrap().fill = Some(vec![rect(MM, x)]);
    let fine = PourSettings {
        arc_tolerance: UM / 2,
        ..PourSettings::default()
    };
    let p2 = b.add_polygon("GND", Layer::Copper(1), rect(MM, x).outer, Some(gnd), fine);
    b.polygon_mut(p2).unwrap().fill = Some(vec![rect(MM, x)]);
    // a SIG track across the keep-out (top) and one 3 µm short of it (bottom)
    let hw = 100 * UM;
    let t1 = b.add_track(
        Layer::Copper(0),
        Point::new(16 * MM, 20 * MM),
        Point::new(16 * MM, 7 * MM),
        2 * hw,
        Some(sig),
    );
    let xt = 18 * MM + 197 * UM + hw;
    let t2 = b.add_track(
        Layer::Copper(1),
        Point::new(xt, 4 * MM),
        Point::new(xt, 10 * MM),
        2 * hw,
        Some(sig),
    );
    let board = b.build();
    let r = check_stored(&board, &StoredOpts::default());
    let got: BTreeSet<(u64, u64)> = r.keepout.iter().map(|v| (v.a, v.b)).collect();
    let rid = ObjectId::from(region).0;
    let want: BTreeSet<(u64, u64)> = [(p2.0, rid), (t1.0, rid), (t2.0, rid)]
        .into_iter()
        .collect();
    assert_eq!(got, want, "{:?}", r.keepout);
    assert!(
        !got.contains(&(p1.0, rid)),
        "coarse pour: within its arc tolerance"
    );
    let v = r.keepout.iter().find(|v| v.a == t1.0).unwrap();
    assert_eq!(v.actual, 0.0);
    let v = r.keepout.iter().find(|v| v.a == p2.0).unwrap();
    assert!((v.actual - 197.0 * UM as f64).abs() < 2.0, "{}", v.actual);
    assert_eq!(v.required, 200 * UM);
    assert_eq!(r.len(), r.clearance.len() + r.edge.len() + 3);
    // without the pour tolerance the coarse pour is reported too; switched off: nothing
    let all = check_stored(
        &board,
        &StoredOpts {
            pour_arc_tol: false,
            ..StoredOpts::default()
        },
    );
    assert_eq!(all.keepout.len(), 4);
    let off = check_stored(
        &board,
        &StoredOpts {
            keepouts: false,
            ..StoredOpts::default()
        },
    );
    assert!(off.keepout.is_empty());
    assert_eq!(
        (off.clearance.clone(), off.edge.clone()),
        (r.clearance.clone(), r.edge.clone())
    );
    // serial == parallel
    assert_eq!(
        check_stored(
            &board,
            &StoredOpts {
                parallel: false,
                ..StoredOpts::default()
            }
        ),
        r
    );
}

/// An tr-geom pour stored and re-checked as stored: keep-out clean.
#[test]
fn fresh_pour_is_keepout_clean_when_stored() {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 30 * MM)));
    b.add_rule(
        "all",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 200 * UM },
    );
    let gnd = b.net("GND");
    for (x0, y0, x1, y1) in [(10, 10, 14, 14), (25, 5, 27, 20)] {
        let c = Contour::rect(Rect::new(
            Point::new(x0 * MM, y0 * MM),
            Point::new(x1 * MM, y1 * MM),
        ));
        b.add_region(
            Layer::KeepOut,
            tr_model::Shape::new(c),
            RegionKind::Copper,
            None,
        );
    }
    b.add_via(Point::new(5 * MM, 5 * MM), 600 * UM, 300 * UM, Some(gnd));
    let all = Contour::rect(Rect::new(Point::new(MM, MM), Point::new(39 * MM, 29 * MM)));
    for l in [0u8, 1] {
        let arc = PourSettings {
            arc_tolerance: UM / 2,
            ..PourSettings::default()
        };
        b.add_polygon("GND", Layer::Copper(l), all.clone(), Some(gnd), arc);
    }
    let mut g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    PourCache::with_form(5 * MM, FillForm::Merged).pour_all(&mut g, &mut b, &rule);
    let board = b.build();
    assert!(board
        .polygons()
        .iter()
        .all(|p| p.fill.as_ref().is_some_and(|f| !f.is_empty())));
    let r = check_stored(
        &board,
        &StoredOpts {
            pour_arc_tol: false,
            ..StoredOpts::default()
        },
    );
    assert!(r.keepout.is_empty(), "{:?}", r.keepout);
    assert!(r.clearance.is_empty() && r.edge.is_empty(), "{r:?}");
}

/// Run 36: hole-to-hole and annular ring are part of the stored DRC (the same
/// lists as `tr_geom::holes`), switchable with `StoredOpts::holes`.
#[test]
fn stored_check_includes_hole_rules() {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 30 * MM)));
    b.add_rule(
        "all",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 100 * UM },
    );
    b.add_rule(
        "h2h",
        1,
        Scope::All,
        Scope::All,
        RuleKind::HoleToHoleClearance { gap: 500 * UM },
    );
    b.add_rule(
        "ring",
        1,
        Scope::All,
        Scope::All,
        RuleKind::MinAnnularRing { ring: 120 * UM },
    );
    let gnd = b.net("GND");
    // same net, drills 400 µm apart edge to edge (< 500), lands overlap (same net: no clearance finding)
    let v1 = b.add_via(Point::new(10 * MM, 10 * MM), 700 * UM, 300 * UM, Some(gnd));
    let v2 = b.add_via(
        Point::new(10 * MM + 700 * UM, 10 * MM),
        700 * UM,
        300 * UM,
        Some(gnd),
    );
    // ring 100 µm < 120
    let v3 = b.add_via(Point::new(20 * MM, 10 * MM), 500 * UM, 300 * UM, Some(gnd));
    let board = b.build();
    let r = check_stored(&board, &StoredOpts::default());
    assert_eq!(r.holes, tr_geom::holes::check_hole_to_hole(&board));
    assert_eq!(r.annular, tr_geom::holes::check_annular_ring(&board));
    let pairs: Vec<_> = r.holes.iter().map(|v| (v.a, v.b)).collect();
    assert_eq!(pairs, vec![(v1.0.min(v2.0), v1.0.max(v2.0))]);
    assert!(
        r.annular.iter().all(|v| v.a == v3.0) && r.annular.len() == 2,
        "{:?}",
        r.annular
    );
    assert!(r.clearance.is_empty() && r.keepout.is_empty());
    assert_eq!(r.len(), 3 + r.edge.len());
    let off = check_stored(
        &board,
        &StoredOpts {
            holes: false,
            ..StoredOpts::default()
        },
    );
    assert!(off.holes.is_empty() && off.annular.is_empty());
}

/// Run 36: width findings in the stored DRC (= `check::width_findings`).
#[test]
fn stored_check_includes_widths() {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 30 * MM)));
    b.add_rule(
        "w",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Width {
            width: Range3 {
                min: 200 * UM,
                preferred: 250 * UM,
                max: 500 * UM,
            },
        },
    );
    let sig = b.net("SIG");
    let thin = b.add_track(
        Layer::Copper(1),
        Point::new(5 * MM, 5 * MM),
        Point::new(10 * MM, 5 * MM),
        150 * UM,
        Some(sig),
    );
    let fat = b.add_track(
        Layer::Copper(0),
        Point::new(5 * MM, 15 * MM),
        Point::new(10 * MM, 15 * MM),
        600 * UM,
        Some(sig),
    );
    b.add_track(
        Layer::Copper(0),
        Point::new(5 * MM, 25 * MM),
        Point::new(10 * MM, 25 * MM),
        300 * UM,
        Some(sig),
    );
    let board = b.build();
    let r = check_stored(&board, &StoredOpts::default());
    let got: Vec<_> = r
        .width
        .iter()
        .map(|v| (v.layer, v.a, v.required, v.actual as Coord))
        .collect();
    assert_eq!(
        got,
        vec![
            (0, fat.0, 500 * UM, 600 * UM),
            (1, thin.0, 200 * UM, 150 * UM)
        ]
    );
    assert_eq!(r.width.len(), tr_geom::check::width_findings(&board).len());
    assert!(check_stored(
        &board,
        &StoredOpts {
            widths: false,
            ..StoredOpts::default()
        }
    )
    .width
    .is_empty());
}

/// Run 37 – for main: tr-ui's Design Rule Check (lib.rs, `check_board` + a
/// filter `actual + tol < clearance_between(a, b).min(required)`) hides every
/// finding of a per object-kind clearance table: `Board::clearance_between`
/// resolves the plain rule only (no `ClearanceObjects`), so the min() takes the
/// smaller plain gap back. `check_stored` keeps them (RefEDA reports them).
#[test]
fn tr_ui_filter_drops_kind_table_findings_check_stored_keeps_them() {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 30 * MM)));
    let a = b.net("A");
    let c = b.net("C");
    b.add_rule(
        "all",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 150 * UM },
    );
    let pairs = vec![("Via".to_string(), "Track".to_string(), 300 * UM)];
    b.add_rule(
        "all",
        1,
        Scope::All,
        Scope::All,
        RuleKind::ClearanceObjects { pairs },
    );
    // A via, C track 250 µm from its land: > 150 µm plain rule, < 300 µm table
    let v = b.add_via(Point::new(10 * MM, 10 * MM), 600 * UM, 300 * UM, Some(a));
    let y = 10 * MM + 300 * UM + 250 * UM + 100 * UM;
    let t = b.add_track(
        Layer::Copper(0),
        Point::new(5 * MM, y),
        Point::new(15 * MM, y),
        200 * UM,
        Some(c),
    );
    let board = b.build();
    let (vi, ti) = (ObjectId::from(v).0, ObjectId::from(t).0);
    // tr-ui's filter, verbatim in effect (no pours here: tol = 1 µm)
    let g = from_model(&board);
    let rule = ModelClearance::new(&board);
    let raw = check_board(&g, &rule);
    assert!(
        raw.iter().any(|x| x.required == 300 * UM),
        "the engine applies the table: {raw:?}"
    );
    let tr_ui: Vec<_> = raw
        .iter()
        .filter(|x| {
            let need =
                board.clearance_between(ObjectId(x.a), ObjectId(x.b), Layer::Copper(x.layer));
            x.actual + (UM as f64) < need.min(x.required) as f64
        })
        .collect();
    assert!(
        tr_ui.is_empty(),
        "tr-ui's min() with the plain rule hides the table finding"
    );
    let r = check_stored(&board, &StoredOpts::default());
    let got: Vec<_> = r
        .clearance
        .iter()
        .map(|x| (x.layer, x.a.min(x.b), x.a.max(x.b), x.required))
        .collect();
    assert_eq!(got, vec![(0, vi.min(ti), vi.max(ti), 300 * UM)]);
    let d = r.clearance[0].actual;
    assert!((d - 250.0 * UM as f64).abs() < 2.0, "{d}");
}
