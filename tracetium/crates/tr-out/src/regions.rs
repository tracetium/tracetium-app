//! Region validity (run 15). The Gerber specification (rev. 2024.05, 4.10.3) requires region contours that do not
//! self-intersect (only the coincident edges of cut-ins may touch); IPC-2581 and ODB++ readers assume the same of
//! polygons with holes. tr-model regions and fills come from the editor and from imported files, so they can be
//! anything: a bow-tie, a backtracking spike, a hole outside or crossing its outer contour, collinear points.
//!
//! [`region_contours`] checks a shape (flattened at [`ARC_TOL`]) and
//! - returns it unchanged (exact arcs kept) when it is valid,
//! - returns nothing when it has no area (fewer than 3 distinct points, or collinear points),
//! - otherwise rewrites it with `i_overlay` (MIT OR Apache-2.0): outer contour(s) minus holes under the non-zero
//!   fill rule, every resulting piece one region with its holes joined by cut-ins.
//!
//! The check is a sweep over the edges sorted by their left end (pairs whose x ranges overlap only): adjacent edges
//! may only share their common vertex (not fold back), all other edges must not touch at all; then every hole must
//! lie inside the outer contour and outside the other holes.

use tr_model::{Contour, Shape};

use crate::cutin::cut_in;
use crate::geom::{pt, Nm, Pt};
use crate::gerber::RVert;
use crate::pads::ARC_TOL;

/// What happened to one shape.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegionFix {
    Valid,
    /// No area at all – nothing is written.
    Empty,
    /// Rewritten as valid contours (count of resulting regions).
    Repaired(usize),
}

impl RegionFix {
    /// The `OutFile::skipped` entry for this outcome (`None` = nothing to report).
    pub fn report(&self) -> Option<&'static str> {
        match self {
            RegionFix::Valid => None,
            RegionFix::Empty => Some("region without area (not written)"),
            RegionFix::Repaired(_) => Some(
                "invalid region (self-intersecting or hole outside) rewritten as valid contours",
            ),
        }
    }
}

fn flat(c: &Contour) -> Vec<Pt> {
    let mut v: Vec<Pt> = c.flatten(ARC_TOL).into_iter().map(pt).collect();
    v.dedup();
    while v.len() > 1 && v.first() == v.last() {
        v.pop();
    }
    v
}

fn area2(c: &[Pt]) -> i128 {
    let n = c.len();
    (0..n)
        .map(|i| {
            let (a, b) = (c[i], c[(i + 1) % n]);
            a.x as i128 * b.y as i128 - b.x as i128 * a.y as i128
        })
        .sum()
}

fn orient(a: Pt, b: Pt, c: Pt) -> i128 {
    let v = (b.x - a.x) as i128 * (c.y - a.y) as i128 - (b.y - a.y) as i128 * (c.x - a.x) as i128;
    v.signum()
}

/// `p` on the closed segment a–b, given that the three are collinear.
fn on_seg(a: Pt, b: Pt, p: Pt) -> bool {
    p.x >= a.x.min(b.x) && p.x <= a.x.max(b.x) && p.y >= a.y.min(b.y) && p.y <= a.y.max(b.y)
}

/// Closed segments a–b and c–d share at least one point.
fn touch(a: Pt, b: Pt, c: Pt, d: Pt) -> bool {
    let (o1, o2, o3, o4) = (
        orient(a, b, c),
        orient(a, b, d),
        orient(c, d, a),
        orient(c, d, b),
    );
    if o1 != o2 && o3 != o4 {
        return true;
    }
    (o1 == 0 && on_seg(a, b, c))
        || (o2 == 0 && on_seg(a, b, d))
        || (o3 == 0 && on_seg(c, d, a))
        || (o4 == 0 && on_seg(c, d, b))
}

/// Strict point-in-polygon (even-odd; points on the boundary count as outside).
fn inside(c: &[Pt], p: Pt) -> bool {
    let n = c.len();
    let mut ins = false;
    for i in 0..n {
        let (a, b) = (c[i], c[(i + 1) % n]);
        if orient(a, b, p) == 0 && on_seg(a, b, p) {
            return false;
        }
        if (a.y > p.y) != (b.y > p.y) {
            // x of the edge at p.y, compared exactly: p.x < a.x + (p.y - a.y) (b.x - a.x) / (b.y - a.y)
            let lhs = (p.x - a.x) as i128 * (b.y - a.y) as i128;
            let rhs = (p.y - a.y) as i128 * (b.x - a.x) as i128;
            if (b.y > a.y && lhs < rhs) || (b.y < a.y && lhs > rhs) {
                ins = !ins;
            }
        }
    }
    ins
}

/// True when the contours (first outer, rest holes, each ≥ 3 points, no repeated consecutive points) form a valid
/// region: no edge touches another except adjacent edges at their common vertex, holes inside the outer contour
/// and outside each other, no zero-area contour.
pub fn is_valid(cs: &[Vec<Pt>]) -> bool {
    if cs.iter().any(|c| c.len() < 3 || area2(c) == 0) {
        return false;
    }
    // edges: (contour, index, a, b)
    let mut e: Vec<(usize, usize, Pt, Pt)> = Vec::new();
    for (k, c) in cs.iter().enumerate() {
        for i in 0..c.len() {
            e.push((k, i, c[i], c[(i + 1) % c.len()]));
        }
    }
    e.sort_by_key(|s| s.2.x.min(s.3.x));
    for i in 0..e.len() {
        let (ki, ii, a, b) = e[i];
        let xmax = a.x.max(b.x);
        for &(kj, ij, c, d) in &e[i + 1..] {
            if c.x.min(d.x) > xmax {
                break;
            }
            if ki == kj {
                let n = cs[ki].len();
                let (lo, hi) = if ii < ij { (ii, ij) } else { (ij, ii) };
                let adjacent = hi == lo + 1 || (lo == 0 && hi == n - 1);
                if adjacent {
                    // they share one vertex s; folding back (far ends on one ray from s) is invalid
                    let c = &cs[ki];
                    let (s, f1, f2) = if hi == lo + 1 {
                        (c[hi], c[lo], c[(hi + 1) % n])
                    } else {
                        (c[0], c[n - 1], c[1])
                    };
                    let dot = (f1.x - s.x) as i128 * (f2.x - s.x) as i128
                        + (f1.y - s.y) as i128 * (f2.y - s.y) as i128;
                    if orient(f1, s, f2) == 0 && dot > 0 {
                        return false;
                    }
                    continue;
                }
            }
            if touch(a, b, c, d) {
                return false;
            }
        }
    }
    let outer = &cs[0];
    for (k, h) in cs.iter().enumerate().skip(1) {
        if !inside(outer, h[0]) {
            return false;
        }
        for (j, g) in cs.iter().enumerate().skip(1) {
            if j != k && inside(g, h[0]) {
                return false;
            }
        }
    }
    true
}

/// Valid region contour(s) for `s`: see the module documentation.
pub fn region_contours(s: &Shape) -> (Vec<Vec<RVert>>, RegionFix) {
    let outer = flat(&s.outer);
    let holes: Vec<Vec<Pt>> = s.holes.iter().map(flat).filter(|h| h.len() >= 3).collect();
    if outer.len() < 3 {
        return (Vec::new(), RegionFix::Empty);
    }
    let mut cs = Vec::with_capacity(1 + holes.len());
    cs.push(outer);
    cs.extend(holes);
    if is_valid(&cs) {
        let pts = if cs.len() == 1 {
            crate::image::contour_rverts(&s.outer)
        } else {
            cut_in(&cs[0], &cs[1..])
                .into_iter()
                .map(RVert::line)
                .collect()
        };
        return (vec![pts], RegionFix::Valid);
    }
    let pieces = normalise(&cs);
    if pieces.is_empty() {
        return (Vec::new(), RegionFix::Empty);
    }
    let n = pieces.len();
    let out = pieces
        .into_iter()
        .map(|p| {
            cut_in(&p[0], &p[1..])
                .into_iter()
                .map(RVert::line)
                .collect()
        })
        .collect();
    (out, RegionFix::Repaired(n))
}

/// Board profile for the polygon outputs (IPC-2581 `Profile`, ODB++ `profile`), run 16.
#[derive(Clone, Debug)]
pub struct Profile {
    /// Outer contour (exact arcs when the input was valid).
    pub outer: Vec<RVert>,
    /// Cut-outs (board `cutouts` + `BoardCutout` regions), each strictly inside `outer`.
    pub cutouts: Vec<Vec<RVert>>,
    /// Report entries (`OutFile::skipped` keys) – empty for a valid board.
    pub report: Vec<&'static str>,
}

/// Profile of `board`: the outline and every cut-out as is when together they form a valid polygon with holes
/// ([`is_valid`]: simple outline, cut-outs inside it, not touching it or each other); otherwise outline minus
/// cut-outs is rebuilt with `i_overlay` (non-zero rule) and the largest piece is kept – a self-intersecting
/// outline, a cut-out crossing the edge (it becomes a notch) or overlapping cut-outs (merged). Cut-outs with fewer
/// than 3 distinct points are dropped. A board without outline (< 3 points) keeps its (degenerate) outline as is.
pub fn board_profile(board: &tr_model::Board) -> Profile {
    use crate::image::contour_rverts;
    let shape = board.shape();
    let mut cut_src: Vec<&Contour> = shape.cutouts.iter().map(|(_, c)| c).collect();
    cut_src.extend(
        board
            .regions()
            .iter()
            .filter(|r| r.kind == tr_model::RegionKind::BoardCutout)
            .map(|r| &r.shape.outer),
    );
    let mut report = Vec::new();
    let outer = flat(&shape.outline);
    let kept: Vec<&Contour> = cut_src
        .iter()
        .copied()
        .filter(|c| {
            let f = flat(c);
            f.len() >= 3 && area2(&f) != 0
        })
        .collect();
    if kept.len() < cut_src.len() {
        report.push("board cut-out without area (not written)");
    }
    if outer.len() < 3 {
        return Profile {
            outer: contour_rverts(&shape.outline),
            cutouts: kept.iter().map(|c| contour_rverts(c)).collect(),
            report,
        };
    }
    let mut cs = vec![outer];
    cs.extend(kept.iter().map(|c| flat(c)));
    if is_valid(&cs) {
        return Profile {
            outer: contour_rverts(&shape.outline),
            cutouts: kept.iter().map(|c| contour_rverts(c)).collect(),
            report,
        };
    }
    let mut pieces = normalise(&cs);
    if pieces.is_empty() {
        report.push("board outline without area (written as is)");
        return Profile {
            outer: contour_rverts(&shape.outline),
            cutouts: Vec::new(),
            report,
        };
    }
    report.push(
        "invalid board outline / cut-outs (self-intersecting, crossing or overlapping) rebuilt",
    );
    if pieces.len() > 1 {
        report.push("board outline piece apart from the largest (not written)");
    }
    let net_area = |p: &Vec<Vec<Pt>>| -> i128 {
        area2(&p[0]).abs() - p[1..].iter().map(|h| area2(h).abs()).sum::<i128>()
    };
    pieces.sort_by_key(|p| std::cmp::Reverse(net_area(p)));
    let best = pieces.swap_remove(0);
    let to_rv = |c: &Vec<Pt>| -> Vec<RVert> { c.iter().map(|&p| RVert::line(p)).collect() };
    Profile {
        outer: to_rv(&best[0]),
        cutouts: best[1..].iter().map(to_rv).collect(),
        report,
    }
}

/// Outer contour minus holes, non-zero fill rule, as valid pieces (first contour outer, rest holes).
pub fn normalise(cs: &[Vec<Pt>]) -> Vec<Vec<Vec<Pt>>> {
    use i_overlay::core::fill_rule::FillRule;
    use i_overlay::core::overlay_rule::OverlayRule;
    use i_overlay::float::single::SingleFloatOverlay;
    let f = |c: &Vec<Pt>| -> Vec<[f64; 2]> { c.iter().map(|p| [p.x as f64, p.y as f64]).collect() };
    let subj: Vec<Vec<[f64; 2]>> = vec![f(&cs[0])];
    let clip: Vec<Vec<[f64; 2]>> = cs[1..].iter().map(f).collect();
    let shapes = if clip.is_empty() {
        use i_overlay::float::simplify::SimplifyShape;
        subj.simplify_shape(FillRule::NonZero)
    } else {
        subj.overlay(&clip, OverlayRule::Difference, FillRule::NonZero)
    };
    shapes
        .into_iter()
        .map(|sh| {
            sh.into_iter()
                .map(|c| {
                    let mut v: Vec<Pt> = c
                        .into_iter()
                        .map(|p| Pt::new(p[0].round() as Nm, p[1].round() as Nm))
                        .collect();
                    v.dedup();
                    while v.len() > 1 && v.first() == v.last() {
                        v.pop();
                    }
                    v
                })
                .filter(|c| c.len() >= 3 && area2(c) != 0)
                .collect::<Vec<_>>()
        })
        .filter(|sh: &Vec<Vec<Pt>>| !sh.is_empty())
        .collect()
}

#[cfg(test)]
mod t {
    use super::*;

    fn p(x: i64, y: i64) -> Pt {
        Pt::new(x, y)
    }

    #[test]
    fn validity() {
        let sq = vec![p(0, 0), p(10, 0), p(10, 10), p(0, 10)];
        assert!(is_valid(std::slice::from_ref(&sq)));
        // bow-tie
        assert!(!is_valid(&[vec![p(0, 0), p(10, 10), p(10, 0), p(0, 10)]]));
        // spike folding back along an edge
        assert!(!is_valid(&[vec![p(0, 0), p(10, 0), p(5, 0), p(5, 5)]]));
        // collinear
        assert!(!is_valid(&[vec![p(0, 0), p(5, 0), p(10, 0)]]));
        // vertex touching a non-adjacent edge
        assert!(!is_valid(&[vec![
            p(0, 0),
            p(10, 0),
            p(10, 10),
            p(5, 0),
            p(0, 10)
        ]]));
        // hole inside / outside / crossing / nested / touching the outer contour
        let h = |x0: i64, y0: i64, s: i64| {
            vec![p(x0, y0), p(x0 + s, y0), p(x0 + s, y0 + s), p(x0, y0 + s)]
        };
        assert!(is_valid(&[sq.clone(), h(2, 2, 3)]));
        assert!(!is_valid(&[sq.clone(), h(20, 2, 3)]));
        assert!(!is_valid(&[sq.clone(), h(8, 2, 5)]));
        assert!(!is_valid(&[sq.clone(), h(1, 1, 8), h(3, 3, 2)]));
        assert!(!is_valid(&[sq.clone(), h(0, 2, 3)]));
        // two separate holes are fine, touching holes are not
        assert!(is_valid(&[sq.clone(), h(1, 1, 2), h(5, 5, 2)]));
        assert!(!is_valid(&[sq, h(1, 1, 2), h(3, 1, 2)]));
        // triangle (every edge pair adjacent)
        assert!(is_valid(&[vec![p(0, 0), p(10, 0), p(0, 10)]]));
    }

    fn area(cs: &[Vec<Pt>]) -> i128 {
        cs.iter()
            .enumerate()
            .map(|(i, c)| {
                if i == 0 {
                    area2(c).abs()
                } else {
                    -area2(c).abs()
                }
            })
            .sum()
    }

    #[test]
    fn repair() {
        // bow-tie → two triangles of area 25 each (×2 = 50 per triangle in area2 units)
        let bt = normalise(&[vec![p(0, 0), p(10, 10), p(10, 0), p(0, 10)]]);
        assert_eq!(bt.len(), 2);
        assert!(bt.iter().all(|s| is_valid(s)));
        let total: i128 = bt.iter().map(|s| area(s)).sum();
        assert_eq!(total, 100);
        // hole crossing the outer edge: a notch
        let sq = vec![p(0, 0), p(100, 0), p(100, 100), p(0, 100)];
        let r = normalise(&[
            sq.clone(),
            vec![p(80, 40), p(120, 40), p(120, 60), p(80, 60)],
        ]);
        assert_eq!(r.len(), 1);
        assert!(is_valid(&r[0]));
        assert_eq!(area(&r[0]), 2 * (10_000 - 400));
        // hole outside: dropped, outer unchanged
        let r = normalise(&[sq, vec![p(200, 0), p(210, 0), p(210, 10), p(200, 10)]]);
        assert_eq!(r.len(), 1);
        assert_eq!(area(&r[0]), 20_000);
    }

    #[test]
    fn shapes() {
        use tr_model::{Point, Rect};
        let ok = Shape::new(Contour::rect(Rect::new(Point::ORIGIN, Point::mm(1.0, 1.0))));
        let (v, f) = region_contours(&ok);
        assert_eq!((v.len(), f), (1, RegionFix::Valid));
        assert_eq!(v[0], crate::image::contour_rverts(&ok.outer));
        let line = Shape::new(Contour::from_points([
            Point::ORIGIN,
            Point::mm(1.0, 0.0),
            Point::mm(2.0, 0.0),
        ]));
        assert_eq!(region_contours(&line), (Vec::new(), RegionFix::Empty));
        let bow = Shape::new(Contour::from_points([
            Point::ORIGIN,
            Point::mm(1.0, 1.0),
            Point::mm(1.0, 0.0),
            Point::mm(0.0, 1.0),
        ]));
        let (v, f) = region_contours(&bow);
        assert_eq!((v.len(), f), (2, RegionFix::Repaired(2)));
    }
}
