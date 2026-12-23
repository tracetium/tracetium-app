//! Block-wise and incremental neck evaluation against the one-opening
//! reference (DESIGN.md §6f): random plates with slots (bridges), spurs,
//! long thin snakes across many blocks, separate thin strips and acute
//! wedges; small block pitches so that sites are cut by window borders.

use tr_geom::boolean::{self, Shapes};
use tr_geom::neck::{neck_sites, BlockSites, FillCells, NeckSite};
use tr_geom::shape::{BBox, Coord, Pt, MM, UM};
use tr_geom::synth::Rng;

fn rect(x0: Coord, y0: Coord, x1: Coord, y1: Coord) -> Shapes {
    tr_geom::pour::rect_shapes(BBox {
        min: Pt::new(x0.min(x1), y0.min(y1)),
        max: Pt::new(x0.max(x1), y0.max(y1)),
    })
}

/// One random feature (copper to add, or `None` for a slot to cut).
fn feature(r: &mut Rng, size: Coord) -> (bool, Shapes) {
    let x = r.range(0, size);
    let y = r.range(0, size);
    match r.range(0, 6) {
        // slot: a bridge / notch next to it
        0 | 1 => {
            let (w, l) = (r.range(200, 1500) * UM, r.range(1, 6) * MM);
            let s = if r.chance(0.5) {
                rect(x, y, x + l, y + w)
            } else {
                rect(x, y, x + w, y + l)
            };
            (false, s)
        }
        // spur / snake: thin strip, sometimes long (crosses blocks)
        2 | 3 => {
            let w = r.range(60, 180) * UM;
            let l = if r.chance(0.3) {
                r.range(8, 20) * MM
            } else {
                r.range(1, 4) * MM
            };
            let s = if r.chance(0.5) {
                rect(x, y, x + l, y + w)
            } else {
                rect(x, y, x + w, y + l)
            };
            (true, s)
        }
        // wedge (acute corner)
        4 => {
            let l = r.range(1, 3) * MM;
            let t = r.range(100, 400) * UM;
            let tri: Shapes = vec![vec![vec![
                boolean::ip(Pt::new(x, y)),
                boolean::ip(Pt::new(x + l, y - t)),
                boolean::ip(Pt::new(x + l, y + t)),
            ]]];
            (true, tri)
        }
        // hole (round notch environment)
        _ => {
            let c = tr_geom::shape::Shape::Circle {
                c: Pt::new(x, y),
                r: r.range(200, 900) * UM,
            };
            (false, boolean::inflated(&c, 0, 5 * UM, true))
        }
    }
}

fn board(seed: u64, n: usize, size: Coord) -> Shapes {
    let mut r = Rng::new(seed);
    let mut x = rect(0, 0, size, size);
    for _ in 0..n {
        let (add, f) = feature(&mut r, size);
        x = if add {
            boolean::union(&x, &f)
        } else {
            boolean::difference(&x, &f)
        };
    }
    x
}

/// Same sites: count, location / depth within `d`, thickness within `t`,
/// same contact count.
fn assert_same(what: &str, got: &[NeckSite], want: &[NeckSite], d: Coord, t: Coord) {
    let mut used = vec![false; got.len()];
    for w in want {
        let k = got.iter().enumerate().position(|(i, g)| {
            !used[i]
                && (g.at.x - w.at.x).abs() <= d
                && (g.at.y - w.at.y).abs() <= d
                && (g.depth - w.depth).abs() <= d
                && (g.thickness - w.thickness).abs() <= t
                && g.contacts == w.contacts
        });
        match k {
            Some(i) => used[i] = true,
            None => panic!(
                "{what}: reference site {w:?} missing; got {:?}",
                got.iter()
                    .map(|g| (g.at.x, g.at.y, g.thickness, g.contacts, g.depth))
                    .collect::<Vec<_>>()
            ),
        }
    }
    if let Some(i) = used.iter().position(|u| !u) {
        panic!(
            "{what}: extra site {:?}; got {} sites, want {}",
            got[i],
            got.len(),
            want.len()
        );
    }
}

fn exact() -> (Coord, Coord) {
    std::env::var("NECK_TOL_NM")
        .ok()
        .and_then(|v| v.parse::<Coord>().ok())
        .map_or((0, 0), |n| (n * tr_geom::shape::NM, n * tr_geom::shape::NM))
}

#[test]
fn blockwise_equals_one_opening_and_any_decomposition() {
    let tol = 5 * UM;
    let width = 300 * UM;
    let (d, t) = exact();
    let mut total = 0;
    for seed in 1..=12u64 {
        let x = board(seed, 60, 30 * MM);
        let want = neck_sites(&x, width, tol);
        total += want.len();
        // sliced cells (stored single-shape fills) and two block pitches
        for pitch in [3 * MM, 7 * MM] {
            let a = BlockSites::new(&FillCells::sliced(&x, 2 * MM), width, tol, pitch);
            assert_same(&format!("seed {seed} pitch {pitch}"), &a.sites, &want, d, t);
            // the copper's decomposition into pieces does not matter (exactly)
            let b = BlockSites::new(&FillCells::sliced(&x, 5 * MM), width, tol, pitch);
            assert_eq!(a, b, "seed {seed} pitch {pitch}: cells of 2 mm vs 5 mm");
        }
    }
    assert!(total > 120, "too few sites to be a test: {total}");
}

#[test]
fn update_equals_new_exactly() {
    let tol = 5 * UM;
    let width = 300 * UM;
    let (d, t) = exact();
    let mut recomputed = 0usize;
    for seed in 20..=31u64 {
        let size = 30 * MM;
        let mut x = board(seed, 40, size);
        let mut bs = BlockSites::new(&FillCells::sliced(&x, 4 * MM), width, tol, 5 * MM);
        let mut r = Rng::new(seed * 7 + 1);
        for step in 0..6 {
            let (add, f) = feature(&mut r, size);
            let nx = if add {
                boolean::union(&x, &f)
            } else {
                boolean::difference(&x, &f)
            };
            let changed = boolean::shape_bboxes(&boolean::xor(&x, &nx));
            let cells = FillCells::sliced(&nx, 4 * MM);
            bs.update(&cells, &changed);
            let fresh = BlockSites::new(&cells, width, tol, 5 * MM);
            assert_eq!(bs, fresh, "seed {seed} step {step}");
            assert_same(
                &format!("seed {seed} step {step} vs one opening"),
                &bs.sites,
                &neck_sites(&nx, width, tol),
                d,
                t,
            );
            recomputed += bs.sites.len();
            x = nx;
        }
    }
    assert!(recomputed > 100);
}

#[test]
fn nothing_changed_keeps_everything_and_empty_fill_is_empty() {
    let tol = 5 * UM;
    let x = board(5, 30, 20 * MM);
    let cells = FillCells::sliced(&x, 3 * MM);
    let mut bs = BlockSites::new(&cells, 300 * UM, tol, 5 * MM);
    let before = bs.clone();
    bs.update(&cells, &[]);
    assert_eq!(bs, before);
    let none = FillCells::from_pieces(Vec::new());
    assert!(BlockSites::new(&none, 300 * UM, tol, 5 * MM)
        .sites
        .is_empty());
    assert!(BlockSites::new(&cells, 0, tol, 5 * MM).sites.is_empty());
}
