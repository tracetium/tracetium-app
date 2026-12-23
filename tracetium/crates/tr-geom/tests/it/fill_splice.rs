//! Tile-spliced fill store (DESIGN.md §6s, run 31): in `FillForm::Tiles`
//! `PourCache` writes only the re-poured tiles into the model fill and into
//! the pour's geometry object (whose edge index is chunked per tile). After
//! every edit the result must equal a whole store:
//! * the model fill equals a fresh `pour_all` of the edited board (same
//!   shapes, same order);
//! * the live geometry object has exactly the rings `from_model` reads from
//!   that fill, and the same distances / containment for probe points;
//! * the live report equals `check_all` (covered by the online tests, which
//!   run the same path).
//!
//! `SPLICE_SEED` / `SPLICE_STEPS` run longer sweeps.

use tr_geom::board::GeomBoard;
use tr_geom::model::{from_model, ModelClearance, PourCache};
use tr_geom::routed::{generate_routed, RoutedSpec};
use tr_geom::shape::*;
use tr_geom::synth::Rng;
use tr_model::*;

const MIL: Coord = tr_model::units::UNITS_PER_MIL;

/// Live object of `pid` vs the one `from_model` builds from the model fill.
fn same_geometry(g: &GeomBoard, b: &Board, pid: PolygonId, r: &mut Rng) -> Result<(), String> {
    let fresh = from_model(b);
    match (g.get(pid.0), fresh.get(pid.0)) {
        (None, None) => Ok(()),
        (Some(x), Some(y)) => {
            if x.parts.len() != 1 || y.parts.len() != 1 {
                return Err("pour object with several parts".into());
            }
            let (px, py) = (&x.parts[0], &y.parts[0]);
            if px.shape != py.shape {
                return Err("shape differs".into());
            }
            if px.layers != py.layers || x.net != y.net || x.kind != y.kind {
                return Err("object fields differ".into());
            }
            if g.index.bbox_of(pid.0) != fresh.index.bbox_of(pid.0)
                || px.core.core_bbox() != py.core.core_bbox()
            {
                return Err("bbox differs".into());
            }
            let bb = py.core.core_bbox();
            for _ in 0..200 {
                let p = Pt::new(
                    r.range(bb.min.x - MM, bb.max.x + MM),
                    r.range(bb.min.y - MM, bb.max.y + MM),
                );
                if px.core.area_contains(p) != py.core.area_contains(p) {
                    return Err(format!("containment differs at {p:?}"));
                }
                let (a, c) = (px.core.point_dist2_ub(p), py.core.point_dist2_ub(p));
                if a != c {
                    return Err(format!("nearest edge differs at {p:?}: {a} vs {c}"));
                }
            }
            Ok(())
        }
        (x, y) => Err(format!(
            "live object {} vs fresh {}",
            x.is_some(),
            y.is_some()
        )),
    }
}

#[test]
fn spliced_fills_equal_a_whole_store() {
    let seed: u64 = std::env::var("SPLICE_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let steps: usize = std::env::var("SPLICE_STEPS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(40);
    let mut r = Rng::new(0x5_911CE + seed);
    let spec = RoutedSpec {
        size: 40 * MM,
        pads: 200,
        seed: 31 + seed,
        ..RoutedSpec::budget()
    };
    let (s, _) = generate_routed(&spec);
    let mut b = BoardBuilder::from_board(s.board);
    let n = b.board().copper_count();
    let gnd = s.gnd;
    // a GND pour on every layer (the routed board may bring its own)
    let zone = Contour::rect(Rect::new(Point::new(MM, MM), Point::new(39 * MM, 39 * MM)));
    for l in 0..n {
        b.add_polygon(
            "GND",
            Layer::Copper(l),
            zone.clone(),
            Some(gnd),
            PourSettings::default(),
        );
    }
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let tile = [MM, 5 * MM][r.range(0, 1) as usize];
    let mut cache = PourCache::new(tile);
    cache.pour_all(&mut g, &mut b, &rule);
    let _ = b.take_changes();
    let polys: Vec<PolygonId> = b.board().polygons().iter().map(|p| p.id).collect();
    let mut spliced = 0usize;
    let mut whole = 0usize;
    let mut touched: Vec<PolygonId> = Vec::new();
    for step in 0..steps {
        let tracks: Vec<(TrackId, Point, Point)> = b
            .board()
            .tracks()
            .iter()
            .map(|t| (t.id, t.start, t.end))
            .collect();
        let kind = r.range(0, 9);
        let mut touched_now = None;
        match kind {
            // move a track (most edits)
            0..=5 => {
                let (id, a, c) = tracks[r.range(0, tracks.len() as i64 - 1) as usize];
                let (dx, dy) = (r.range(-2 * MM, 2 * MM), r.range(-2 * MM, 2 * MM));
                let t = b.track_mut(id).unwrap();
                t.start = Point::new(a.x + dx, a.y + dy);
                t.end = Point::new(c.x + dx, c.y + dy);
            }
            // a wide other-net track across the board (cuts pours into islands)
            6 => {
                let y = r.range(5 * MM, 35 * MM);
                let l = Layer::Copper(r.range(0, n as i64 - 1) as u8);
                b.add_track(
                    l,
                    Point::new(0, y),
                    Point::new(40 * MM, y + r.range(-MM, MM)),
                    40 * MIL,
                    None,
                );
            }
            // delete a track
            7 => {
                let (id, _, _) = tracks[r.range(0, tracks.len() as i64 - 1) as usize];
                b.remove(id);
            }
            // the user touches a fill (the stored split is gone: next store is whole)
            8 => {
                let pid = polys[r.range(0, polys.len() as i64 - 1) as usize];
                let p = b.polygon_mut(pid).unwrap();
                if let Some(f) = p.fill.as_mut() {
                    f.reverse();
                }
                touched_now = Some(pid);
            }
            // outline edit of one pour (re-zone: whole store)
            _ => {
                let pid = polys[r.range(0, polys.len() as i64 - 1) as usize];
                let d = r.range(0, 3 * MM);
                b.polygon_mut(pid).unwrap().outline = Contour::rect(Rect::new(
                    Point::new(MM + d, MM),
                    Point::new(39 * MM, 39 * MM - d),
                ));
            }
        }
        let applied = cache.apply(&mut g, &mut b, &rule);
        // a fill the user touched stays the user's until the pour is stored again
        touched.retain(|p| !applied.repoured.contains(p));
        touched.extend(touched_now.filter(|p| !applied.repoured.contains(p)));
        spliced += cache.spliced().len();
        whole += cache.retiled().len().saturating_sub(cache.spliced().len());
        // the same board poured from scratch
        let mut fb = BoardBuilder::from_board(b.board().clone());
        let frule = ModelClearance::new(fb.board());
        let mut fg = from_model(fb.board());
        let mut fc = PourCache::new(tile);
        fc.pour_all(&mut fg, &mut fb, &frule);
        for p in &polys {
            let (live, want) = (
                &b.board().polygon(*p).unwrap().fill,
                &fb.board().polygon(*p).unwrap().fill,
            );
            // each touch reverses the user's fill once more
            if touched.iter().filter(|x| *x == p).count() % 2 == 1 {
                let mut rev = live.clone().unwrap();
                rev.reverse();
                assert!(
                    Some(rev) == *want,
                    "step {step} (edit {kind}): touched polygon {p:?}; live == want {}",
                    live == want
                );
            } else {
                assert!(
                    live == want,
                    "step {step} (edit {kind}): polygon {p:?} fill differs from a fresh pour"
                );
            }
            if let Err(e) = same_geometry(&g, b.board(), *p, &mut r) {
                panic!(
                    "step {step} (edit {kind}): polygon {p:?}: {e} touched {}",
                    touched.contains(p)
                );
            }
        }
    }
    println!(
        "fill splice: {steps} edits, {spliced} spliced stores, {whole} other re-poured stores"
    );
    assert!(
        spliced > steps / 2,
        "the splice path is hardly used: {spliced} of {steps}"
    );
}

/// A pour that loses all its copper and gets it back goes through the whole
/// store both ways (the object is removed, then rebuilt chunked).
#[test]
fn pour_emptied_and_refilled() {
    let mut b = BoardBuilder::new(2, 1600 * UM);
    b.outline(Contour::rect(Rect::new(
        Point::new(0, 0),
        Point::new(20 * MM, 20 * MM),
    )));
    let gnd = b.net("GND");
    let sig = b.net("S");
    b.add_rule(
        "all",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 10 * MIL },
    );
    let zone = Contour::rect(Rect::new(
        Point::new(5 * MM, 5 * MM),
        Point::new(9 * MM, 9 * MM),
    ));
    let pid = b.add_polygon(
        "GND",
        Layer::Copper(0),
        zone,
        Some(gnd),
        PourSettings::default(),
    );
    b.add_smd_pad(
        None,
        "1",
        Point::new(6 * MM, 6 * MM),
        Layer::Copper(0),
        PadShape::rect(MM / 2, MM / 2),
        Some(gnd),
    );
    // other-net vias: enough fill vertices for the indexed (chunked) form
    for k in 0..4 {
        b.add_via(
            Point::new(7 * MM + k % 2 * MM, 7 * MM + k / 2 * MM),
            600 * UM,
            300 * UM,
            Some(sig),
        );
    }
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(MM);
    cache.pour_all(&mut g, &mut b, &rule);
    let _ = b.take_changes();
    assert!(g.get(pid.0).is_some());
    let mut r = Rng::new(9);
    // a big other-net fill over the whole zone: no copper left
    let f = b.add_fill(
        Layer::Copper(0),
        Point::new(4 * MM, 4 * MM),
        Point::new(10 * MM, 10 * MM),
        0.0,
        Some(sig),
    );
    cache.apply(&mut g, &mut b, &rule);
    assert!(g.get(pid.0).is_none(), "pour should be empty");
    same_geometry(&g, b.board(), pid, &mut r).unwrap();
    b.remove(f);
    cache.apply(&mut g, &mut b, &rule);
    assert!(g.get(pid.0).is_some(), "pour should be back");
    same_geometry(&g, b.board(), pid, &mut r).unwrap();
    // and a small edit afterwards is spliced again
    let t = b.add_track(
        Layer::Copper(0),
        Point::new(5500 * UM, 5500 * UM),
        Point::new(5600 * UM, 5500 * UM),
        4 * MIL,
        Some(sig),
    );
    cache.apply(&mut g, &mut b, &rule);
    assert_eq!(cache.spliced(), &[pid]);
    same_geometry(&g, b.board(), pid, &mut r).unwrap();
    let _ = t;
}
