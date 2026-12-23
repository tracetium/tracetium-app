//! Opening-cache measurements shared by `tests/window_local.rs` and
//! `tests/budgets.rs` (run 29).
#![allow(dead_code)]

use std::time::Instant;
use tr_geom::boolean::{self, Shapes};
use tr_geom::neck::{opening, reach, FillCells};
use tr_geom::shape::{BBox, Coord, Pt, NM, UM};

/// Largest distance (nm) from a vertex of `a` to the boundary of `b` and back,
/// counted only for vertices inside `core`.
pub fn hausdorff_in(a: &Shapes, b: &Shapes, core: &BBox) -> f64 {
    let segs = |s: &Shapes| -> Vec<([f64; 2], [f64; 2])> {
        s.iter()
            .flatten()
            .flat_map(|c| (0..c.len()).map(move |i| (c[i], c[(i + 1) % c.len()])))
            .map(|(p, q)| {
                let (p, q) = (boolean::pt(p), boolean::pt(q));
                ([p.x as f64, p.y as f64], [q.x as f64, q.y as f64])
            })
            .collect()
    };
    let d = |p: [f64; 2], s: &[([f64; 2], [f64; 2])]| -> f64 {
        s.iter()
            .map(|&(a, b)| {
                let (vx, vy) = (b[0] - a[0], b[1] - a[1]);
                let l2 = vx * vx + vy * vy;
                let t = if l2 > 0.0 {
                    (((p[0] - a[0]) * vx + (p[1] - a[1]) * vy) / l2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                ((a[0] + t * vx - p[0]).powi(2) + (a[1] + t * vy - p[1]).powi(2)).sqrt()
            })
            .fold(f64::INFINITY, f64::min)
    };
    let (sa, sb) = (segs(a), segs(b));
    let inside =
        |p: Pt| p.x > core.min.x && p.x < core.max.x && p.y > core.min.y && p.y < core.max.y;
    let mut m = 0.0f64;
    for (src, dst) in [(a, &sb), (b, &sa)] {
        for p in src.iter().flatten().flatten() {
            let q = boolean::pt(*p);
            if inside(q) {
                m = m.max(d([q.x as f64, q.y as f64], dst));
            }
        }
    }
    m
}

pub struct TiledOpening {
    pub n: usize,
    pub direct_ms: f64,
    pub assemble_ms: f64,
    pub one_tile_ms: f64,
    pub same: usize,
    pub worst: f64,
    pub tile: Coord,
}

impl std::fmt::Display for TiledOpening {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "tile {} um, {} block windows: direct opening {:.2} ms; from cached tiles {:.2} ms + worst single-tile recompute {:.2} ms; core identical {}/{}, worst {:.1} nm",
            self.tile / UM,
            self.n,
            self.direct_ms,
            self.assemble_ms,
            self.one_tile_ms,
            self.same,
            self.n,
            self.worst / NM as f64
        )
    }
}

/// For each `(cells index, block)`: the block window as `BlockSites` reads
/// it (block + 2 reach); its opening directly vs assembled from per-tile
/// openings (tile grown by 3h, opened, clipped to the tile; tiles united and
/// clipped to the window). Times are per window; `same` / `worst`: the two
/// inside the window shrunk by 3h.
pub fn tiled_opening(
    cells: &[FillCells],
    blocks: &[(usize, BBox)],
    h: Coord,
    tol: Coord,
    tile: Coord,
) -> TiledOpening {
    let clip = |e: &Shapes, c: BBox| boolean::intersection_local(e, &tr_geom::pour::rect_shapes(c));
    let m = 2 * reach(h, tol);
    let (mut t_direct, mut t_one, mut t_assemble) = (0f64, 0f64, 0f64);
    let (mut same, mut worst) = (0usize, 0.0f64);
    for &(ci, b) in blocks {
        let cells = &cells[ci];
        let w = b.inflate(m);
        let t0 = Instant::now();
        let direct = opening(&cells.window(w), h, tol);
        t_direct += t0.elapsed().as_secs_f64();
        let (i0, i1) = (w.min.x.div_euclid(tile), w.max.x.div_euclid(tile));
        let (j0, j1) = (w.min.y.div_euclid(tile), w.max.y.div_euclid(tile));
        let mut tiles = Vec::new();
        let mut one = 0f64;
        for j in j0..=j1 {
            for i in i0..=i1 {
                let tb = BBox {
                    min: Pt::new(i * tile, j * tile),
                    max: Pt::new((i + 1) * tile, (j + 1) * tile),
                };
                let t0 = Instant::now();
                let o = clip(&opening(&cells.window(tb.inflate(3 * h)), h, tol), tb);
                one = one.max(t0.elapsed().as_secs_f64());
                tiles.extend(o);
            }
        }
        t_one += one;
        let t0 = Instant::now();
        let assembled = clip(&boolean::union(&tiles, &Vec::new()), w);
        t_assemble += t0.elapsed().as_secs_f64();
        let core = w.inflate(-3 * h);
        let (a, b) = (
            boolean::canonical(clip(&assembled, core)),
            boolean::canonical(clip(&direct, core)),
        );
        same += usize::from(a == b);
        worst = worst.max(hausdorff_in(&a, &b, &core.inflate(-10 * UM)));
    }
    let n = blocks.len().max(1);
    let ms = |t: f64| t * 1e3 / n as f64;
    TiledOpening {
        n: blocks.len(),
        direct_ms: ms(t_direct),
        assemble_ms: ms(t_assemble),
        one_tile_ms: ms(t_one),
        same,
        worst,
        tile,
    }
}

/// Stage profile of [`opening`] over block windows (run 30): vertex counts of
/// the window copper, its erosion, the dilation and the result, and the time
/// per stage (erode, dilate, clean-up, ∩ copper), averaged per window.
pub struct OpeningProfile {
    pub n: usize,
    pub v_in: usize,
    pub v_eroded: usize,
    pub v_dilated: usize,
    pub v_out: usize,
    pub ms: [f64; 4],
    /// Vertices of the erosion within 2 · tol of the straight line through
    /// their neighbours (what a collinear drop at 2 · tol would remove).
    pub v_eroded_flat: usize,
}

impl std::fmt::Display for OpeningProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = self.n.max(1);
        write!(
            f,
            "{} windows, vertices / window: copper {}, erosion {} ({} near-collinear at 2 tol), dilation {}, opening {}; ms / window: erode {:.2}, dilate {:.2}, clean {:.2}, ∩ {:.2}",
            self.n,
            self.v_in / n,
            self.v_eroded / n,
            self.v_eroded_flat / n,
            self.v_dilated / n,
            self.v_out / n,
            self.ms[0],
            self.ms[1],
            self.ms[2],
            self.ms[3]
        )
    }
}

fn verts(s: &Shapes) -> usize {
    s.iter().flatten().map(|r| r.len()).sum()
}

fn near_collinear(s: &Shapes, eps: f64) -> usize {
    let mut k = 0;
    for r in s.iter().flatten() {
        let n = r.len();
        if n < 4 {
            continue;
        }
        for i in 0..n {
            let (a, p, b) = (r[(i + n - 1) % n], r[i], r[(i + 1) % n]);
            let (vx, vy) = (b.x as f64 - a.x as f64, b.y as f64 - a.y as f64);
            let l = (vx * vx + vy * vy).sqrt();
            if l > 0.0
                && ((p.x as f64 - a.x as f64) * vy - (p.y as f64 - a.y as f64) * vx).abs() / l
                    <= eps
            {
                k += 1;
            }
        }
    }
    k
}

pub fn opening_profile(
    cells: &[FillCells],
    blocks: &[(usize, BBox)],
    h: Coord,
    tol: Coord,
) -> OpeningProfile {
    use tr_geom::boolean::Join;
    let m = 2 * reach(h, tol);
    let mut p = OpeningProfile {
        n: blocks.len(),
        v_in: 0,
        v_eroded: 0,
        v_dilated: 0,
        v_out: 0,
        ms: [0.0; 4],
        v_eroded_flat: 0,
    };
    let eps = 2.0 * tol as f64 / tr_geom::boolean::GRID as f64;
    for &(ci, b) in blocks {
        let x = cells[ci].window(b.inflate(m));
        let j = Join::Round(tol.max(100));
        let t = Instant::now();
        let e = boolean::offset(&x, -h, j);
        p.ms[0] += t.elapsed().as_secs_f64();
        let t = Instant::now();
        let d = boolean::offset(&e, h, j);
        p.ms[1] += t.elapsed().as_secs_f64();
        let t = Instant::now();
        let c = boolean::drop_spikes(
            boolean::drop_slit_holes(d.clone(), boolean::SLIT_WIDTH),
            2 * boolean::GRID,
        );
        p.ms[2] += t.elapsed().as_secs_f64();
        let t = Instant::now();
        let o = boolean::intersection(&c, &x);
        p.ms[3] += t.elapsed().as_secs_f64();
        assert_eq!(
            boolean::canonical(o.clone()),
            boolean::canonical(opening(&x, h, tol))
        );
        p.v_in += verts(&x);
        p.v_eroded += verts(&e);
        p.v_eroded_flat += near_collinear(&e, eps);
        p.v_dilated += verts(&d);
        p.v_out += verts(&o);
    }
    let n = blocks.len().max(1) as f64;
    for t in &mut p.ms {
        *t = *t * 1e3 / n;
    }
    p
}
