//! Random copper for the neck removal property tests (run 47's generator,
//! shared since run 48): unions of axis-aligned rectangles, rotated strips
//! (40–400 µm wide ones are bridges / spurs), acute triangles 8°–80°, minus
//! rectangular holes.
#![allow(dead_code)]

use tr_geom::boolean::{self, Shapes, GRID, IP};
use tr_geom::synth::Rng;

pub fn ccw(mut r: Vec<IP>) -> Option<Vec<Vec<IP>>> {
    let k = r.len();
    let a2: i64 = (0..k)
        .map(|j| {
            let (p, q) = (r[j], r[(j + 1) % k]);
            p.x as i64 * q.y as i64 - q.x as i64 * p.y as i64
        })
        .sum();
    if a2 == 0 {
        return None;
    }
    if a2 < 0 {
        r.reverse();
    }
    Some(vec![r])
}

/// Random copper in a `span` nm square: rectangles, rotated rectangles
/// (thin ones are bridges), acute triangles; some rectangular holes.
pub fn copper(r: &mut Rng, n: usize, span: i64) -> Shapes {
    let mut pos: Shapes = Vec::new();
    let mut neg: Shapes = Vec::new();
    for i in 0..n {
        let cx = r.range(0, span) as f64;
        let cy = r.range(0, span) as f64;
        let ring: Vec<(f64, f64)> = match i % 5 {
            // axis-aligned block
            0 | 1 => {
                let (w, h) = (
                    r.range(span / 20, span / 3) as f64,
                    r.range(span / 20, span / 3) as f64,
                );
                vec![(cx, cy), (cx + w, cy), (cx + w, cy + h), (cx, cy + h)]
            }
            // rotated strip: thin ones (40–400 µm) make bridges / spurs
            2 => {
                let len = r.range(span / 10, span / 2) as f64;
                let wid = r.range(40_000, 400_000) as f64;
                let a = (r.range(0, 3599) as f64 / 10.0).to_radians();
                let (ux, uy) = (a.cos(), a.sin());
                let (nx, ny) = (-uy * wid / 2.0, ux * wid / 2.0);
                vec![
                    (cx + nx, cy + ny),
                    (cx + ux * len + nx, cy + uy * len + ny),
                    (cx + ux * len - nx, cy + uy * len - ny),
                    (cx - nx, cy - ny),
                ]
            }
            // acute triangle (tip angle 8°–80°)
            3 => {
                let len = r.range(span / 15, span / 4) as f64;
                let tip = (r.range(8, 80) as f64).to_radians();
                let a = (r.range(0, 3599) as f64 / 10.0).to_radians();
                let (b, c) = (a - tip / 2.0, a + tip / 2.0);
                vec![
                    (cx, cy),
                    (cx + len * b.cos(), cy + len * b.sin()),
                    (cx + len * c.cos(), cy + len * c.sin()),
                ]
            }
            // hole
            _ => {
                let (w, h) = (
                    r.range(span / 40, span / 8) as f64,
                    r.range(span / 40, span / 8) as f64,
                );
                let ring: Vec<IP> = [(cx, cy), (cx + w, cy), (cx + w, cy + h), (cx, cy + h)]
                    .iter()
                    .map(|&(x, y)| IP::new(x as i32, y as i32))
                    .collect();
                neg.extend(ccw(ring));
                continue;
            }
        };
        let ring: Vec<IP> = ring
            .iter()
            .map(|&(x, y)| IP::new(x.round() as i32, y.round() as i32))
            .collect();
        pos.extend(ccw(ring));
    }
    boolean::difference(&boolean::union_all(std::iter::once(&pos)), &neg)
}

/// Perimeter in model units (`Shapes` are on the 1 nm grid).
pub fn perimeter(s: &Shapes) -> f64 {
    s.iter()
        .flatten()
        .map(|ring| {
            let n = ring.len();
            (0..n)
                .map(|j| {
                    let (p, q) = (ring[j], ring[(j + 1) % n]);
                    ((q.x - p.x) as f64).hypot((q.y - p.y) as f64)
                })
                .sum::<f64>()
        })
        .sum::<f64>()
        * GRID as f64
}
