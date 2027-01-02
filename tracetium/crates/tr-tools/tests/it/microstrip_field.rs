//! The thickness correction of [`microstrip`] against a field calculation made here, which shares nothing with the
//! equations of the crate.
//!
//! Method: boundary elements. The surface of the trace is cut into flat pieces of constant charge, the ground plane and
//! the dielectric are replaced by image charges, and the charges follow from the same potential on every piece. A line
//! charge at height `a` above the board (permittivity `er`, thickness `h`, ground below) gives at height `b`, with
//! `K = (er - 1) / (er + 1)`, the direct potential, an image at distance `a + b` of weight `-K`, and images at
//! `a + b + 2 n h`, `n >= 1`, of weight `-(-K)^(n - 1) (1 - K^2)`: the series of the reflection at the board,
//! `-(K + q) / (1 + K q)` with `q = exp(-2 k h)`. For `er = 1` only the mirror image in the ground plane is left.
use std::f64::consts::PI;
use tr_tools::impedance::{microstrip, Microstrip};

/// Wave impedance of free space.
const ETA: f64 = 376.730_313_668;

/// A flat piece of the surface: from `(x, y)` over `length` along x or along y.
#[derive(Clone, Copy)]
struct Piece {
    x: f64,
    y: f64,
    length: f64,
    upright: bool,
}

impl Piece {
    fn middle(self) -> (f64, f64) {
        let half = self.length / 2.0;
        if self.upright {
            (self.x, self.y + half)
        } else {
            (self.x + half, self.y)
        }
    }
}

/// `count` pieces over `length`, finer towards both ends, where the charge gathers.
fn pieces(count: usize, x: f64, y: f64, length: f64, upright: bool) -> Vec<Piece> {
    let at = |i: usize| length * (1.0 - (PI * i as f64 / count as f64).cos()) / 2.0;
    (0..count)
        .map(|i| {
            let (from, to) = (at(i), at(i + 1));
            let (x, y) = if upright {
                (x, y + from)
            } else {
                (x + from, y)
            };
            Piece {
                x,
                y,
                length: to - from,
                upright,
            }
        })
        .collect()
}

/// Integral of `ln r` over a straight piece; `along` and `across` = the way from the point to its start.
fn log_integral(along: f64, across: f64, length: f64) -> f64 {
    let part = |u: f64| {
        let r2 = u * u + across * across;
        let turned = if across == 0.0 {
            0.0
        } else {
            across * (u / across).atan()
        };
        if r2 == 0.0 {
            0.0
        } else {
            u * r2.ln() / 2.0 - u + turned
        }
    };
    part(along + length) - part(along)
}

/// Capacitance per length in units of `eps0` of a trace `w` x `t` on a board of height 1.
fn capacitance(w: f64, t: f64, er: f64, count: usize) -> f64 {
    let mut all = pieces(count, 0.0, 0.0, w, false);
    if t > 0.0 {
        all.extend(pieces(count, 0.0, t, w, false));
        all.extend(pieces(count, 0.0, 0.0, t, true));
        all.extend(pieces(count, w, 0.0, t, true));
    }
    let k = (er - 1.0) / (er + 1.0);
    let mut images = vec![-k];
    let mut weight = -(1.0 - k * k);
    while weight.abs() > 1e-9 {
        images.push(weight);
        weight *= -k;
    }
    let mut rows: Vec<Vec<f64>> = all
        .iter()
        .map(|seen| {
            let (px, py) = seen.middle();
            let mut row: Vec<f64> = all
                .iter()
                .map(|p| {
                    let direct = if p.upright {
                        log_integral(p.y - py, p.x - px, p.length)
                    } else {
                        log_integral(p.x - px, p.y - py, p.length)
                    };
                    let mirrored = |(n, weight): (usize, &f64)| {
                        let up = p.y + py + 2.0 * n as f64;
                        weight
                            * if p.upright {
                                log_integral(up, p.x - px, p.length)
                            } else {
                                log_integral(p.x - px, up, p.length)
                            }
                    };
                    let sum = direct + images.iter().enumerate().map(mirrored).sum::<f64>();
                    -sum / (2.0 * PI)
                })
                .collect();
            row.push(1.0);
            row
        })
        .collect();
    let density = solve(&mut rows);
    all.iter().zip(density).map(|(p, q)| p.length * q).sum()
}

/// Gaussian elimination with row exchange; the last column is the right side.
fn solve(rows: &mut [Vec<f64>]) -> Vec<f64> {
    let n = rows.len();
    for i in 0..n {
        let best = (i..n).max_by(|&a, &b| rows[a][i].abs().total_cmp(&rows[b][i].abs()));
        rows.swap(i, best.unwrap());
        let (done, below) = rows.split_at_mut(i + 1);
        let pivot = &done[i];
        for row in below {
            let factor = row[i] / pivot[i];
            for (a, b) in row[i..].iter_mut().zip(&pivot[i..]) {
                *a -= factor * b;
            }
        }
    }
    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        let known: f64 = (i + 1..n).map(|j| rows[i][j] * x[j]).sum();
        x[i] = (rows[i][n] - known) / rows[i][i];
    }
    x
}

/// Impedance and effective permittivity of the field calculation.
fn field(w: f64, t: f64, er: f64, count: usize) -> (f64, f64) {
    let air = capacitance(w, t, 1.0, count);
    let board = capacitance(w, t, er, count);
    (ETA / (air * board).sqrt(), board / air)
}

fn line(w: f64, t: f64, er: f64) -> (f64, f64) {
    let z = microstrip(Microstrip {
        width_m: w,
        height_m: 1.0,
        thickness_m: t,
        relative_permittivity: er,
    })
    .unwrap();
    (z.impedance_ohm, z.effective_permittivity)
}

/// Difference of `got` from `want` in percent.
fn percent(got: f64, want: f64) -> f64 {
    100.0 * (got / want - 1.0)
}

/// Largest difference of the impedance and of the permittivity, in percent, over the sizes that `take` accepts.
fn largest_difference(take: impl Fn(f64, f64) -> bool) -> (f64, f64) {
    let mut worst = (0.0f64, 0.0f64);
    for er in [1.0, 2.2, 4.3, 10.0] {
        for t in [0.01, 0.05, 0.1, 0.2, 0.35, 0.5] {
            for w in [0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0] {
                if take(w, t) {
                    let (got, want) = (line(w, t, er), field(w, t, er, 20));
                    worst.0 = worst.0.max(percent(got.0, want.0).abs());
                    worst.1 = worst.1.max(percent(got.1, want.1).abs());
                }
            }
        }
    }
    worst
}

/// The calculation of this file gives the published field values, so it can judge the equations. Source: the field
/// solver column of the microstrip table quoted by `microstrip_agrees_with_published_field_calculation` in the crate
/// (trace 35 um thick, board 794 um, er 4.2).
#[test]
fn field_calculation_gives_the_published_values() {
    let h = 794.0;
    for (w, z) in [(3300.0, 30.09), (1500.0, 50.63), (450.0, 89.63)] {
        let (got, _) = field(w / h, 35.0 / h, 4.2, 40);
        assert!((got - z).abs() < 0.01, "w {w} um: {got} for {z} ohm");
        // Half as many pieces, as used for the sweeps below, are still within 0.05 %.
        let (coarse, _) = field(w / h, 35.0 / h, 4.2, 20);
        assert!(percent(coarse, z).abs() < 0.05, "w {w} um: {coarse}");
    }
}

/// A trace without thickness: both ways agree, so what differs below comes from the thickness.
#[test]
fn a_trace_without_thickness_agrees_with_the_field() {
    for er in [1.0, 4.3, 10.0] {
        for w in [0.1, 0.5, 1.0, 3.0, 10.0] {
            let (got, want) = (line(w, 0.0, er), field(w, 0.0, er, 40));
            assert!(percent(got.0, want.0).abs() < 0.1, "er {er} w {w}");
            assert!(percent(got.1, want.1).abs() < 0.12, "er {er} w {w}");
        }
    }
}

/// Every size with a trace at least as wide as thick: largest differences 0.56 % and 1.52 % (er 10, w = t = h / 2).
#[test]
fn thickness_correction_agrees_with_the_field() {
    let (z, er) = largest_difference(|w, t| w >= t);
    assert!(z < 0.6, "impedance differs by {z} %");
    assert!(er < 1.6, "permittivity differs by {er} %");
}

/// The limit of the equations: for a trace thicker than wide the difference grows to 5.2 % of the impedance (er 1) and
/// 9.4 % of the permittivity (er 10), both at w = 0.1 h, t = 0.5 h.
#[test]
fn a_trace_thicker_than_wide_is_less_exact() {
    let (z, er) = largest_difference(|w, t| w < t);
    assert!(z < 5.5, "impedance differs by {z} %");
    assert!(er < 10.0, "permittivity differs by {er} %");
}

/// The correction matters: without it, a trace of h / 5 by h / 10 on er 4.3 would be 11.7 % too high.
#[test]
fn without_the_correction_the_difference_is_large() {
    let (thin, _) = line(0.2, 0.0, 4.3);
    let (real, _) = field(0.2, 0.1, 4.3, 20);
    assert!((percent(thin, real) - 11.7).abs() < 0.2);
}
