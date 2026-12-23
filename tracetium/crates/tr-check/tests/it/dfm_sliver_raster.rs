//! Differential test of the copper sliver check (Q-421): the check works on polygons (offsets and booleans of
//! `tr-geom`), this file decides the same question on a raster with nothing but point-in-polygon and distance
//! transforms, and both must agree on a fixed set of pseudo-random poured boards.
//!
//! The raster is only exact to about a pixel, so it answers twice: copper it finds too thin even with everything
//! rounded in favour of the board MUST be reported, and a report MUST lie on copper it finds too thin with everything
//! rounded against the board. What lies between the two answers is not judged (the boundary tests in `dfm.rs` are).

use crate::common::{p, MM, UM};
use std::sync::atomic::AtomicBool;
use tr_check::dfm::{run, DfmCheck, Limit, Limits, Profile};
use tr_geom::model::{from_model, ModelClearance, PourCache};
use tr_geom::tiled::par_map;
use tr_model::{
    Board, Contour, Layer, PadShape, Point, PourSettings, Rect, RuleKind, Scope, Shape,
};

/// Board side, pixel and maker's limit, µm.
const SIDE: i64 = 5_000;
const PX: i64 = 5;
const LIMIT: i64 = 250;
/// Pixels per side.
const N: usize = (SIDE / PX) as usize;
/// Rounding the raster may be wrong by, pixels.
const SLOP: f64 = 2.0;

/// A small dense board poured with GND; `neck` = the pour's own neck threshold, µm.
fn board(case: u64, neck: i64) -> Board {
    let mut seed = 0x9e37_79b9_7f4a_7c15u64.wrapping_mul(case + 1) ^ 0x2a;
    let mut r = |lo: i64, hi: i64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        lo + (seed % (hi - lo) as u64) as i64
    };
    let mut b = Board::builder(2, 1600 * UM);
    b.outline_rect(Rect::new(p(0, 0), p(SIDE, SIDE)));
    let gap = r(150, 220) * UM;
    b.add_rule(
        "Clearance",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap },
    );
    let (gnd, other) = (b.net("GND"), b.net("A"));
    let top = Layer::Copper(0);
    for _ in 0..9 {
        let q = p(r(300, SIDE - 300), r(300, SIDE - 300));
        match r(0, 3) {
            0 => {
                b.add_via(q, r(400, 900) * UM, 200 * UM, Some(other));
            }
            1 => {
                let e = Point::new(q.x + r(-1_500, 1_500) * UM, q.y + r(-1_500, 1_500) * UM);
                b.add_track(top, q, e, r(150, 400) * UM, Some(other));
            }
            _ => {
                let shape = PadShape::rect(r(300, 1_300) * UM, r(300, 1_300) * UM);
                let id = b.add_smd_pad(None, "1", q, top, shape, Some(other));
                b.pad_mut(id).unwrap().rotation = r(0, 360) as f64;
            }
        }
    }
    let settings = PourSettings {
        min_neck: neck * UM,
        remove_dead_copper: false,
        ..PourSettings::default()
    };
    let area = Contour::rect(Rect::new(p(200, 200), p(SIDE - 200, SIDE - 200)));
    b.add_polygon("GND_TOP", top, area, Some(gnd), settings);
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(5 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    cache.merge_fills(&mut g, &mut b);
    b.build()
}

/// Pixels whose centre lies in the copper (even-odd rule per shape, scan line by scan line).
fn copper(fill: &[Shape]) -> Vec<bool> {
    let px = (PX * UM) as f64;
    let mut out = vec![false; N * N];
    for s in fill {
        for j in 0..N {
            let y = (j as f64 + 0.5) * px;
            let mut xs: Vec<f64> = Vec::new();
            for c in std::iter::once(&s.outer).chain(&s.holes) {
                let v = &c.vertices;
                for i in 0..v.len() {
                    assert!(v[i].arc.is_none(), "a poured fill has straight edges");
                    let (a, b) = (v[i].p, v[(i + 1) % v.len()].p);
                    let (ay, by) = (a.y as f64, b.y as f64);
                    if (ay <= y) != (by <= y) {
                        xs.push(a.x as f64 + (y - ay) / (by - ay) * (b.x - a.x) as f64);
                    }
                }
            }
            xs.sort_by(f64::total_cmp);
            for w in xs.chunks_exact(2) {
                let from = (w[0] / px - 0.5).ceil().max(0.0) as usize;
                let to = ((w[1] / px - 0.5).floor() + 1.0).clamp(0.0, N as f64) as usize;
                if from < to {
                    out[j * N + from..j * N + to].fill(true);
                }
            }
        }
    }
    out
}

/// Distance in pixels of every pixel centre to the nearest pixel where `to` holds (exact; two passes of lower
/// envelopes of parabolas).
fn distance(to: &[bool]) -> Vec<f64> {
    const FAR: f64 = 1e12;
    let line = |f: &[f64]| -> Vec<f64> {
        let n = f.len();
        let (mut v, mut z) = (vec![0usize; n], vec![f64::NEG_INFINITY; n + 1]);
        let mut k = 0;
        z[1] = f64::INFINITY;
        for q in 1..n {
            loop {
                let r = v[k];
                let s = ((f[q] + (q * q) as f64) - (f[r] + (r * r) as f64)) / (2 * (q - r)) as f64;
                if s > z[k] {
                    k += 1;
                    (v[k], z[k], z[k + 1]) = (q, s, f64::INFINITY);
                    break;
                }
                k -= 1;
            }
        }
        k = 0;
        (0..n)
            .map(|q| {
                while z[k + 1] < q as f64 {
                    k += 1;
                }
                (q as f64 - v[k] as f64).powi(2) + f[v[k]]
            })
            .collect()
    };
    let mut d: Vec<f64> = to.iter().map(|t| if *t { 0.0 } else { FAR }).collect();
    for row in d.chunks_exact_mut(N) {
        let l = line(row);
        row.copy_from_slice(&l);
    }
    for i in 0..N {
        let col: Vec<f64> = (0..N).map(|j| d[j * N + i]).collect();
        for (j, x) in line(&col).into_iter().enumerate() {
            d[j * N + i] = x;
        }
    }
    d.into_iter().map(f64::sqrt).collect()
}

/// Copper no disk of the asked width reaches: one connected patch of it.
struct Patch {
    /// Pixel box: x0, y0, x1, y1.
    bb: [usize; 4],
    /// Largest distance to copper that is wide enough, pixels.
    depth: f64,
    /// Separate stretches where the patch meets copper that is wide enough.
    contacts: usize,
}

fn neighbours(k: usize) -> impl Iterator<Item = usize> {
    let (x, y) = ((k % N) as i64, (k / N) as i64);
    (-1..=1)
        .flat_map(move |dy| (-1..=1).map(move |dx| (x + dx, y + dy)))
        .filter(|(x, y)| (0..N as i64).contains(x) && (0..N as i64).contains(y))
        .map(|(x, y)| y as usize * N + x as usize)
}

/// Connected groups of the pixels where `on` holds, seeds and steps restricted to `of`.
fn groups(of: &[usize], on: &dyn Fn(usize) -> bool) -> Vec<Vec<usize>> {
    let mut left: std::collections::BTreeSet<usize> =
        of.iter().copied().filter(|k| on(*k)).collect();
    let mut out = Vec::new();
    while let Some(k) = left.pop_first() {
        let (mut g, mut i) = (vec![k], 0);
        while i < g.len() {
            for m in neighbours(g[i]) {
                if left.remove(&m) {
                    g.push(m);
                }
            }
            i += 1;
        }
        out.push(g);
    }
    out
}

/// The patches of copper narrower than `width` pixels (morphological opening with a disk of that width).
fn patches(copper: &[bool], inside: &[f64], width: f64) -> Vec<Patch> {
    // the nearest pixel outside is half a pixel beyond the copper's edge
    let core: Vec<bool> = inside.iter().map(|d| d - 0.5 >= width / 2.0).collect();
    let to_core = distance(&core);
    let wide: Vec<bool> = (0..N * N)
        .map(|k| copper[k] && to_core[k] <= width / 2.0)
        .collect();
    let to_wide = distance(&wide);
    let thin: Vec<usize> = (0..N * N).filter(|k| copper[*k] && !wide[*k]).collect();
    groups(&thin, &|_| true)
        .into_iter()
        .map(|g| {
            let touching: Vec<usize> = g.iter().copied().filter(|k| to_wide[*k] < 1.5).collect();
            let mut bb = [N, N, 0, 0];
            for k in &g {
                let (x, y) = (k % N, k / N);
                bb = [bb[0].min(x), bb[1].min(y), bb[2].max(x), bb[3].max(y)];
            }
            Patch {
                bb,
                depth: g.iter().map(|k| to_wide[*k]).fold(0.0, f64::max),
                contacts: groups(&touching, &|_| true).len(),
            }
        })
        .collect()
}

#[test]
fn copper_slivers_agree_with_a_raster_of_the_same_copper() {
    let tol = PourSettings::default().arc_tolerance as f64 / (PX * UM) as f64;
    let limit = LIMIT as f64 / PX as f64;
    let edge = limit - 2.0 * tol;
    // pours that keep copper down to well under, around and at the width the check reports (0.2246 mm)
    let necks = [150, 195, 200, 205, 225, LIMIT];
    let verdicts = par_map(24, |case| {
        let neck = necks[case % necks.len()];
        let b = board(case as u64, neck);
        let copper = copper(b.polygons().iter().next().unwrap().fill.as_ref().unwrap());
        let inside = distance(&copper.iter().map(|c| !c).collect::<Vec<_>>());
        let noise = 2.0 * tol;
        // a patch is a sliver when it is a piece of its own, a bridge, or a dead end longer than half the width;
        // less deep than the rounding of the pour's arcs it is nothing
        let slivers = |width: f64, slop: f64| -> Vec<Patch> {
            patches(&copper, &inside, width + slop)
                .into_iter()
                .filter(|q| match q.contacts {
                    0 => true,
                    1 => q.depth > width / 2.0 + noise - slop,
                    _ => q.depth > noise - slop,
                })
                .collect()
        };
        // small pieces of its own a pour with the limit as its threshold keeps: only four tolerances under it
        let kept = |q: &Patch| {
            let span = (q.bb[2] - q.bb[0]).max(q.bb[3] - q.bb[1]) as f64;
            neck >= LIMIT && q.contacts == 0 && span <= 3.0 * limit
        };
        let mut sure = slivers(edge, -SLOP);
        sure.retain(|q| !kept(q));
        let mut maybe = slivers(edge, SLOP);
        maybe.retain(|q| !kept(q));
        if neck >= LIMIT {
            maybe.extend(slivers(limit - 4.0 * tol, SLOP));
        }
        let limits = Limits {
            copper_sliver: Some(Limit {
                min: LIMIT * UM,
                recommended: None,
                unverified: false,
            }),
            ..Default::default()
        };
        let profile = Profile {
            id: "test".into(),
            name: "Test maker".into(),
            process: "standard 2-layer".into(),
            copper_layers: vec![2],
            thickness_mm: vec![1.6],
            verified: None,
            capability_page: None,
            note: String::new(),
            limits,
            user: false,
        };
        let r = run(&b, &profile, &AtomicBool::new(false), &mut |_| {});
        let found = r
            .findings
            .iter()
            .find(|f| f.check == DfmCheck::CopperSliver)
            .map(|f| f.violation.clone());
        (case, neck, sure, maybe, found)
    });
    let (mut must, mut clean) = (0, 0);
    for (case, neck, sure, maybe, found) in verdicts {
        let what = format!("board {case} poured with min neck {neck} µm");
        must += usize::from(!sure.is_empty());
        clean += usize::from(maybe.is_empty());
        let Some(v) = found else {
            assert!(
                sure.is_empty(),
                "{what}: nothing reported, the raster finds a sliver at {:?}",
                sure[0].bb
            );
            continue;
        };
        let (x, y) = (v.at.x / (PX * UM), v.at.y / (PX * UM));
        let near = SLOP as i64 + 1;
        let on = |q: &Patch| {
            let b = q.bb.map(|k| k as i64);
            (b[0] - near..=b[2] + near).contains(&x) && (b[1] - near..=b[3] + near).contains(&y)
        };
        assert!(
            maybe.iter().any(on),
            "{what}: the raster finds no sliver there: {}",
            v.message
        );
    }
    // the set holds enough boards of both kinds for the agreement to mean something
    assert!(must >= 4 && clean >= 10, "{must} with, {clean} without");
}
