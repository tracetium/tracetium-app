//! Board outline / cut-out rings (run 81): a closed chain of live wall tracks separates its
//! inside from its outside, so the grid search answers "unreachable" without flooding the
//! board. Checked here: the point-in-ring test against an independent crossing count, the
//! rings an import registers, the proof dropping out as soon as one wall is gone / replaced /
//! hidden by a wrapper, and the search result equal to the exhaustive search without rings.

use crate::perf;
use std::time::Instant;

use tr_model::{Board, Contour, Defaults, Range3, Rect};
use tr_route::diffpair::Without;
use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng, MM};
use tr_route::geom::Pt;
use tr_route::item::{ConstClearance, Item, NetId, Shape, FIXED_NET};
use tr_route::model::import;
use tr_route::search::{search_route, SearchSettings};
use tr_route::shove::Overlay;
use tr_route::tune::FixedOnly;
use tr_route::walkaround::TrackStyle;
use tr_route::world::{Obstacles, Ring, World};

/// Crossings of a ray from `p` towards -x (the ring's own test casts towards +x): same parity
/// for points off the ring's line.
fn inside_ref(pts: &[Pt], p: Pt) -> bool {
    let n = pts.len();
    let mut c = 0;
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        if (a.y > p.y) != (b.y > p.y) {
            let t = (p.y - a.y) as f64 / (b.y - a.y) as f64;
            let x = a.x as f64 + t * (b.x - a.x) as f64;
            if x < p.x as f64 {
                c += 1;
            }
        }
    }
    c % 2 == 1
}

#[test]
fn ring_inside_matches_a_crossing_count() {
    let mut rng = Rng::new(81);
    let mut checked = 0;
    for _ in 0..200 {
        // a random star-shaped (often concave) polygon
        let n = rng.range(3, 14) as usize;
        let c = Pt::new(rng.range(-5 * MM, 5 * MM), rng.range(-5 * MM, 5 * MM));
        let pts: Vec<Pt> = (0..n)
            .map(|k| {
                let ang = std::f64::consts::TAU
                    * (k as f64 + 0.3 * rng.range(0, 100) as f64 / 100.0)
                    / n as f64;
                let r = rng.range(MM, 10 * MM) as f64;
                Pt::new(c.x + (r * ang.cos()) as i64, c.y + (r * ang.sin()) as i64)
            })
            .collect();
        let ring = Ring::new(pts.clone()).unwrap();
        for _ in 0..200 {
            let p = Pt::new(
                c.x + rng.range(-12 * MM, 12 * MM),
                c.y + rng.range(-12 * MM, 12 * MM),
            );
            assert_eq!(ring.inside(p), inside_ref(&pts, p), "{pts:?} {p:?}");
            checked += 1;
        }
    }
    assert_eq!(checked, 40_000);
    assert!(Ring::new(vec![Pt::new(0, 0), Pt::new(1, 1)]).is_none());
}

fn board_with_cutouts() -> World {
    let mut b = Board::builder(2, tr_model::mm(1.6));
    b.outline_rect(Rect::new(Pt::new(0, 0), Pt::new(30 * MM, 30 * MM)));
    b.add_cutout(Contour::circle(Pt::new(8 * MM, 8 * MM), 3 * MM));
    // an L-shaped (concave) cut-out
    b.add_cutout(Contour::from_points([
        Pt::new(15 * MM, 15 * MM),
        Pt::new(25 * MM, 15 * MM),
        Pt::new(25 * MM, 18 * MM),
        Pt::new(18 * MM, 18 * MM),
        Pt::new(18 * MM, 25 * MM),
        Pt::new(15 * MM, 25 * MM),
    ]));
    b.defaults(Defaults {
        clearance: MM / 8,
        width: Range3::fixed(MM / 5),
        via_diameter: MM / 2,
        via_hole: MM / 4,
    });
    import(&b.build())
}

#[test]
fn import_registers_outline_and_cutouts() {
    let w = board_with_cutouts();
    assert_eq!(w.rings().len(), 3);
    let board = Pt::new(5 * MM, 25 * MM);
    let off = Pt::new(-4 * MM, 12 * MM);
    let hole = Pt::new(8 * MM, 8 * MM);
    let notch = Pt::new(16 * MM, 22 * MM); // inside the L
    let elbow = Pt::new(22 * MM, 22 * MM); // in the L's concave corner: on the board
    for l in 0..2 {
        assert!(w.separated(board, off, l));
        assert!(w.separated(board, hole, l));
        assert!(w.separated(board, notch, l));
        assert!(
            w.separated(off, notch, l),
            "outside the board vs inside a cut-out"
        );
        assert!(!w.separated(board, elbow, l));
        assert!(!w.separated(board, board, l));
        assert!(!w.separated(off, Pt::new(50 * MM, -9 * MM), l));
    }
    // no such layer: no walls, no proof
    assert!(!w.separated(board, off, 5));
}

fn wall_ids(w: &World, layer: u8) -> Vec<u64> {
    w.iter()
        .filter(|it| {
            it.net == FIXED_NET && matches!(it.shape, Shape::Track { layer: l, .. } if l == layer)
        })
        .map(|it| it.id)
        .collect()
}

#[test]
fn a_missing_or_hidden_wall_drops_the_proof() {
    let w = board_with_cutouts();
    let (inside, outside) = (Pt::new(5 * MM, 25 * MM), Pt::new(-4 * MM, 12 * MM));
    let walls0 = wall_ids(&w, 0);
    assert!(!walls0.is_empty());
    // every single wall of layer 0: removed / replaced / hidden by an overlay
    let mut outline_walls = 0;
    for &id in &walls0 {
        let mut w2 = w.clone();
        w2.remove(id);
        let breaks = !w2.separated(inside, outside, 0);
        assert!(w2.separated(inside, outside, 1), "layer 1 keeps its walls");
        // the removed wall belonged to the outline iff the proof broke
        let it = w.get(id).unwrap();
        let on_outline = matches!(it.shape, Shape::Track { a, b, .. }
            if [a, b].iter().all(|p| p.x == 0 || p.y == 0 || p.x == 30 * MM || p.y == 30 * MM));
        assert_eq!(breaks, on_outline, "wall {id}");
        outline_walls += on_outline as usize;
        // replaced by another shape under the same id
        let mut w3 = w.clone();
        let mut moved = it.clone();
        if let Shape::Track { ref mut b, .. } = moved.shape {
            b.x += 1;
        }
        w3.insert(moved);
        assert_eq!(!w3.separated(inside, outside, 0), on_outline);
        // removed in a shove overlay
        let mut ov = Overlay::new(&w);
        ov.remove(id);
        assert_eq!(!ov.separated(inside, outside, 0), on_outline);
    }
    assert_eq!(outline_walls, 4);
    // wrappers: hiding the wall net drops the proof, keeping fixed copper keeps it
    let hide = Without {
        inner: &w,
        nets: [FIXED_NET, NetId(7)],
    };
    assert!(!hide.separated(inside, outside, 0));
    let keep = Without {
        inner: &w,
        nets: [NetId(7), NetId(8)],
    };
    assert!(keep.separated(inside, outside, 0));
    let fixed = FixedOnly {
        inner: &w,
        vias: true,
    };
    assert!(fixed.separated(inside, outside, 0));
    // without registered rings: unknown
    let mut bare = w.clone();
    bare.clear_rings();
    assert!(!bare.separated(inside, outside, 0));
}

/// Searches across the outline answer `None` at once, exactly like the exhaustive search on
/// the same board without rings (no expansion cap).
#[test]
fn timing_separated_search_equals_the_exhaustive_search() {
    let w = dense_two_layer(&DenseBoardSpec::default());
    let mut bare = w.clone();
    bare.clear_rings();
    let cp = ConstClearance(MM / 8);
    let exhaustive = SearchSettings {
        max_expansions: usize::MAX,
        ..SearchSettings::default()
    };
    let mut rng = Rng::new(8100);
    let (mut sep, mut fast_ms, mut slow_ms) = (0, 0.0, 0.0);
    for k in 0..400 {
        let st = TrackStyle {
            width: MM / 5,
            net: NetId(30_000 + k),
            layer: (k % 2) as u8,
        };
        let a = Pt::new(rng.range(0, 40 * MM), rng.range(0, 40 * MM));
        let b = Pt::new(rng.range(-12 * MM, 52 * MM), rng.range(-12 * MM, 52 * MM));
        let free = |p: Pt| w.is_clear(&st.segment(p, p), &cp);
        if !free(a) || !free(b) || !w.separated(a, b, st.layer) {
            continue;
        }
        sep += 1;
        let t0 = Instant::now();
        let fast = search_route(&w, &cp, &st, a, b, &exhaustive);
        fast_ms += t0.elapsed().as_secs_f64() * 1e3;
        if sep <= 25 {
            // the exhaustive proof is slow (whole board interior or exterior): a sample
            let t0 = Instant::now();
            let slow = search_route(&bare, &cp, &st, a, b, &exhaustive);
            slow_ms += t0.elapsed().as_secs_f64() * 1e3;
            assert_eq!(slow, None, "{a:?} -> {b:?}: the walls do not separate?");
        }
        assert_eq!(fast, None);
    }
    assert!(sep > 50, "{sep} separated pairs");
    eprintln!(
        "separated searches: {sep}, with rings {:.4} ms each; exhaustive without rings {:.1} ms each",
        fast_ms / sep as f64,
        slow_ms / sep.min(25) as f64
    );
    if !cfg!(debug_assertions) {
        assert!(fast_ms / (sep as f64) < perf::slacked(0.5));
    }
}

/// An unlocked track never forms a ring: only import registers rings, and a ring only counts
/// while its own walls are there.
#[test]
fn hand_built_worlds_have_no_rings() {
    let mut w = World::new(MM);
    for (a, b) in [
        (Pt::new(0, 0), Pt::new(MM, 0)),
        (Pt::new(MM, 0), Pt::new(MM, MM)),
        (Pt::new(MM, MM), Pt::new(0, 0)),
    ] {
        w.insert(Item {
            id: 0,
            net: FIXED_NET,
            shape: Shape::Track {
                a,
                b,
                width: 10,
                layer: 0,
            },
            locked: true,
        });
    }
    assert!(w.rings().is_empty());
    assert!(!w.separated(Pt::new(MM / 2, MM / 4), Pt::new(5 * MM, 5 * MM), 0));
}
