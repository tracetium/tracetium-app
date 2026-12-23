//! Window-clip locality (run 29, DESIGN.md §6f): `FillCells::window(w)` must
//! be a pure function of the copper – the same point set cut into pieces in
//! different ways (grid slices of several pitches, the whole fill as one
//! piece, overlapping random clips) gives the identical window, vertex for
//! vertex. This is the premise for caching per-tile intermediate results
//! (eroded copper) and building window openings from them.
//!
//! A second test measures (does not assert) how far the erosion of a window
//! differs from the erosion of a larger window inside their common core –
//! the outline offset has no constant-snap solver, so its locality is only
//! approximate; the numbers go to REPORT.md.

use tr_geom::boolean::{self, Join, Shapes};
use tr_geom::neck::FillCells;
use tr_geom::shape::{BBox, Coord, Pt, MM, NM, UM};

const GRID: Coord = tr_geom::boolean::GRID;
use tr_geom::synth::Rng;

use crate::opening;
use opening::{hausdorff_in, tiled_opening};

fn rect(x0: Coord, y0: Coord, x1: Coord, y1: Coord) -> Shapes {
    tr_geom::pour::rect_shapes(BBox {
        min: Pt::new(x0.min(x1), y0.min(y1)),
        max: Pt::new(x0.max(x1), y0.max(y1)),
    })
}

/// A random plate: slots, thin strips, round holes, acute wedges.
fn plate(seed: u64, n: usize, size: Coord) -> Shapes {
    let mut r = Rng::new(seed);
    let mut x = rect(0, 0, size, size);
    for _ in 0..n {
        let (cx, cy) = (r.range(0, size), r.range(0, size));
        x = match r.range(0, 5) {
            0 | 1 => {
                let (w, l) = (r.range(200, 1500) * UM, r.range(1, 6) * MM);
                let s = if r.chance(0.5) {
                    rect(cx, cy, cx + l, cy + w)
                } else {
                    rect(cx, cy, cx + w, cy + l)
                };
                boolean::difference(&x, &s)
            }
            2 => {
                let w = r.range(60, 180) * UM;
                let l = r.range(1, 12) * MM;
                let s = if r.chance(0.5) {
                    rect(cx, cy, cx + l, cy + w)
                } else {
                    rect(cx, cy, cx + w, cy + l)
                };
                boolean::union(&x, &s)
            }
            3 => {
                let (l, t) = (r.range(1, 3) * MM, r.range(100, 400) * UM);
                let tri: Shapes = vec![vec![vec![
                    boolean::ip(Pt::new(cx, cy)),
                    boolean::ip(Pt::new(cx + l, cy - t)),
                    boolean::ip(Pt::new(cx + l, cy + t)),
                ]]];
                boolean::union(&x, &tri)
            }
            _ => {
                let c = tr_geom::shape::Shape::Circle {
                    c: Pt::new(cx, cy),
                    r: r.range(200, 900) * UM,
                };
                boolean::difference(&x, &boolean::inflated(&c, 0, 5 * UM, true))
            }
        };
    }
    x
}

/// Overlapping decomposition: random boxes clipped from the fill, plus the
/// grid slices so that the union is the whole fill.
fn overlapping(x: &Shapes, seed: u64, size: Coord) -> Shapes {
    let mut r = Rng::new(seed ^ 0x5eed);
    let mut out = boolean::grid_slice(x, 7 * MM);
    for _ in 0..12 {
        let (x0, y0) = (r.range(-MM, size), r.range(-MM, size));
        let (w, h) = (r.range(2, 15) * MM, r.range(2, 15) * MM);
        out.extend(boolean::intersection(x, &rect(x0, y0, x0 + w, y0 + h)));
    }
    out
}

fn windows(seed: u64, size: Coord) -> Vec<BBox> {
    let mut r = Rng::new(seed ^ 0xb0c5);
    (0..10)
        .map(|_| {
            let (x0, y0) = (r.range(-MM, size), r.range(-MM, size));
            let (w, h) = (r.range(500, 12_000) * UM, r.range(500, 12_000) * UM);
            BBox {
                min: Pt::new(x0, y0),
                max: Pt::new(x0 + w, y0 + h),
            }
        })
        .collect()
}

#[test]
fn window_is_independent_of_decomposition() {
    let size = 30 * MM;
    let (mut checked, mut exact, mut worst) = (0usize, 0usize, 0.0f64);
    for seed in 1..=12u64 {
        let x = plate(seed, 40, size);
        let decomps = [
            ("whole", FillCells::from_pieces(x.clone())),
            ("slice 1.3", FillCells::sliced(&x, 1300 * UM)),
            ("slice 2.7", FillCells::sliced(&x, 2700 * UM)),
            ("slice 5", FillCells::sliced(&x, 5 * MM)),
            (
                "overlap",
                FillCells::from_pieces(overlapping(&x, seed, size)),
            ),
        ];
        for w in windows(seed, size) {
            let want = decomps[0].1.window(w);
            for (name, d) in &decomps[1..] {
                let got = d.window(w);
                checked += 1;
                if got == want {
                    exact += 1;
                    continue;
                }
                // a slanted edge that a slice cut already carries a rounded
                // vertex; its crossing with the window border can then round
                // to the neighbouring grid point (seed 1: 1 grid unit)
                let dev = hausdorff_in(&got, &want, &w.inflate(GRID));
                if std::env::var("WL_DUMP").is_ok() && dev > 10.0 * GRID as f64 {
                    let set = |s: &Shapes| {
                        s.iter()
                            .flatten()
                            .flatten()
                            .copied()
                            .collect::<std::collections::BTreeSet<_>>()
                    };
                    let (a, b) = (set(&got), set(&want));
                    eprintln!(
                        "{name}: only got {:?}\nonly want {:?}",
                        a.difference(&b).collect::<Vec<_>>(),
                        b.difference(&a).collect::<Vec<_>>()
                    );
                }
                worst = worst.max(dev);
                assert!(
                    dev <= 10.0 * GRID as f64,
                    "seed {seed} window {w:?}: {name} differs from the whole fill by {dev} nm"
                );
            }
        }
    }
    println!(
        "window locality: {exact}/{checked} identical, worst vertex deviation {:.1} nm",
        worst / NM as f64
    );
    assert_eq!(checked, 12 * 10 * 4);
    assert!(
        exact * 10 >= checked * 9,
        "only {exact}/{checked} windows identical"
    );
}

/// Erosion and opening of a window vs the same of a larger window, inside
/// the small window shrunk by 2h resp. 3h (where both see the same copper
/// within the operation's reach). Measured: how often the core clips are
/// identical and the worst vertex deviation; asserted: no gross difference.
#[test]
fn erosion_locality_measured() {
    let size = 30 * MM;
    let tol = 2 * UM;
    for h in [100 * UM, 200 * UM] {
        let (mut same, mut total, mut worst) = (0usize, 0usize, 0.0f64);
        let (mut osame, mut oworst) = (0usize, 0.0f64);
        for seed in 1..=16u64 {
            let x = plate(seed, 40, size);
            let cells = FillCells::sliced(&x, 2700 * UM);
            for w in windows(seed, size) {
                if w.max.x - w.min.x < 8 * h || w.max.y - w.min.y < 8 * h {
                    continue;
                }
                total += 1;
                let big = w.inflate(3 * MM);
                let (ws, wb) = (cells.window(w), cells.window(big));
                let core = w.inflate(-2 * h);
                let clip = |e: &Shapes, c: BBox| {
                    boolean::canonical(boolean::intersection_local(
                        e,
                        &tr_geom::pour::rect_shapes(c),
                    ))
                };
                let a = clip(&boolean::offset(&ws, -h, Join::Round(tol)), core);
                let b = clip(&boolean::offset(&wb, -h, Join::Round(tol)), core);
                same += usize::from(a == b);
                worst = worst.max(hausdorff_in(&a, &b, &core.inflate(-10 * UM)));
                let ocore = w.inflate(-3 * h);
                let a = clip(&tr_geom::neck::opening(&ws, h, tol), ocore);
                let b = clip(&tr_geom::neck::opening(&wb, h, tol), ocore);
                osame += usize::from(a == b);
                oworst = oworst.max(hausdorff_in(&a, &b, &ocore.inflate(-10 * UM)));
            }
        }
        let um = h / UM;
        println!("h {um} um: erosion {same}/{total} core clips identical, worst {:.1} nm; opening {osame}/{total}, worst {:.1} nm", worst / NM as f64, oworst / NM as f64);
        assert!(total > 0);
        // a gross failure (wrong copper, not snapping) would be ≥ h
        assert!(
            worst < h as f64 && oworst < h as f64,
            "h {um} um: erosion / opening differ by {worst} / {oworst} inside the core"
        );
    }
}

/// Opening of block windows assembled from cached per-tile openings vs
/// the direct window opening on random plates (measured; see
/// `common::opening::tiled_opening`).
#[test]
fn tiled_opening_measured() {
    let size = 30 * MM;
    let mut windows = Vec::new();
    let mut plates = Vec::new();
    for seed in 1..=6u64 {
        plates.push(FillCells::sliced(&plate(seed, 60, size), 2700 * UM));
    }
    for (pi, _) in plates.iter().enumerate() {
        for (bx, by) in [(5, 5), (10, 15), (20, 10), (15, 20)] {
            windows.push((
                pi,
                BBox {
                    min: Pt::new(bx * MM, by * MM),
                    max: Pt::new((bx + 5) * MM, (by + 5) * MM),
                },
            ));
        }
    }
    let r = tiled_opening(&plates, &windows, 100 * UM, 2 * UM, 1250 * UM);
    println!("random plates: {r}");
    assert!(r.worst < (100 * UM) as f64);
}
