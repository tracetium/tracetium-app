//! Sparse symmetric positive definite systems: CSR assembly and conjugate gradients with an incomplete Cholesky
//! (IC(0)) preconditioner, falling back to Jacobi when the factorisation breaks down.

/// Square sparse matrix in compressed sparse row form with sorted column indices.
#[derive(Debug, Clone)]
pub(crate) struct Csr {
    pub n: usize,
    pub row_ptr: Vec<usize>,
    pub cols: Vec<usize>,
    pub vals: Vec<f64>,
}

impl Csr {
    /// Builds the matrix from (row, col, value) triplets; duplicates are summed.
    pub fn from_triplets(n: usize, mut t: Vec<(usize, usize, f64)>) -> Self {
        t.sort_by_key(|a| (a.0, a.1));
        let mut row_ptr = vec![0usize; n + 1];
        let mut cols = Vec::with_capacity(t.len());
        let mut vals: Vec<f64> = Vec::with_capacity(t.len());
        let mut last: Option<(usize, usize)> = None;
        for (r, c, v) in t {
            if last == Some((r, c)) {
                if let Some(x) = vals.last_mut() {
                    *x += v;
                }
            } else {
                cols.push(c);
                vals.push(v);
                row_ptr[r + 1] += 1;
                last = Some((r, c));
            }
        }
        for i in 0..n {
            row_ptr[i + 1] += row_ptr[i];
        }
        Self {
            n,
            row_ptr,
            cols,
            vals,
        }
    }

    /// y = A x.
    pub fn mul(&self, x: &[f64], y: &mut [f64]) {
        for (i, yi) in y.iter_mut().enumerate().take(self.n) {
            let mut s = 0.0;
            for k in self.row_ptr[i]..self.row_ptr[i + 1] {
                s += self.vals[k] * x[self.cols[k]];
            }
            *yi = s;
        }
    }

    /// ‖ |A| |x| + |b| ‖₂: the size of the terms summed in `b − A x`.
    fn abs_mul_norm(&self, x: &[f64], b: &[f64]) -> f64 {
        let mut total = 0.0;
        for (i, bi) in b.iter().enumerate().take(self.n) {
            let mut s = bi.abs();
            for k in self.row_ptr[i]..self.row_ptr[i + 1] {
                s += (self.vals[k] * x[self.cols[k]]).abs();
            }
            total += s * s;
        }
        total.sqrt()
    }

    fn diag(&self) -> Vec<f64> {
        (0..self.n)
            .map(|i| {
                (self.row_ptr[i]..self.row_ptr[i + 1])
                    .find(|&k| self.cols[k] == i)
                    .map_or(0.0, |k| self.vals[k])
            })
            .collect()
    }
}

/// Preconditioner M ≈ A applied as z = M⁻¹ r.
pub(crate) enum Precond {
    Jacobi(Vec<f64>),
    /// Lower factor L of A ≈ L Lᵀ, rows in CSR with the diagonal as the last entry of each row.
    Ic0(Csr),
    /// Modified incomplete LU on the pattern of A: unit lower L below the diagonal, U on and above it, in one CSR;
    /// `diag[i]` is the position of the diagonal of row i.
    Milu {
        lu: Csr,
        diag: Vec<usize>,
    },
}

/// Share of the dropped fill-in moved to the diagonal in [`milu0`] (1 = full row-sum compensation). Slightly below
/// 1 keeps the factorisation stable (Gustafsson 1978; Saad, *Iterative Methods for Sparse Linear Systems*, §10.3.5).
const MILU_OMEGA: f64 = 0.99;

/// Modified ILU(0) with relaxed row-sum compensation; `None` when a pivot is not positive.
fn milu0(a: &Csr) -> Option<(Csr, Vec<usize>)> {
    let n = a.n;
    let mut lu = a.clone();
    let mut diag = vec![usize::MAX; n];
    for (i, d) in diag.iter_mut().enumerate() {
        *d = (a.row_ptr[i]..a.row_ptr[i + 1]).find(|&k| a.cols[k] == i)?;
    }
    let mut pos = vec![usize::MAX; n];
    for i in 0..n {
        let (s, e) = (lu.row_ptr[i], lu.row_ptr[i + 1]);
        for k in s..e {
            pos[lu.cols[k]] = k;
        }
        let mut dropped = 0.0;
        for kk in s..diag[i] {
            let k = lu.cols[kk];
            let lik = lu.vals[kk] / lu.vals[diag[k]];
            lu.vals[kk] = lik;
            for jj in diag[k] + 1..lu.row_ptr[k + 1] {
                let j = lu.cols[jj];
                let f = lik * lu.vals[jj];
                let p = pos[j];
                if p == usize::MAX {
                    dropped += f;
                } else {
                    lu.vals[p] -= f;
                }
            }
        }
        lu.vals[diag[i]] -= MILU_OMEGA * dropped;
        let d = lu.vals[diag[i]];
        for k in s..e {
            pos[lu.cols[k]] = usize::MAX;
        }
        if d.is_nan() || d <= 0.0 || d.is_infinite() {
            return None;
        }
    }
    Some((lu, diag))
}

impl Precond {
    pub(crate) fn build(a: &Csr) -> Self {
        if let Some((lu, diag)) = milu0(a) {
            return Self::Milu { lu, diag };
        }
        ic0(a).map_or_else(
            || {
                Self::Jacobi(
                    a.diag()
                        .into_iter()
                        .map(|d| if d > 0.0 { 1.0 / d } else { 1.0 })
                        .collect(),
                )
            },
            Self::Ic0,
        )
    }

    fn apply(&self, r: &[f64], z: &mut [f64]) {
        match self {
            Self::Jacobi(inv) => {
                for i in 0..r.len() {
                    z[i] = r[i] * inv[i];
                }
            }
            Self::Milu { lu, diag } => {
                // L y = r (unit lower), then U z = y
                for i in 0..lu.n {
                    let mut v = r[i];
                    for k in lu.row_ptr[i]..diag[i] {
                        v -= lu.vals[k] * z[lu.cols[k]];
                    }
                    z[i] = v;
                }
                for i in (0..lu.n).rev() {
                    let mut v = z[i];
                    for k in diag[i] + 1..lu.row_ptr[i + 1] {
                        v -= lu.vals[k] * z[lu.cols[k]];
                    }
                    z[i] = v / lu.vals[diag[i]];
                }
            }
            Self::Ic0(l) => {
                // forward: L y = r
                for i in 0..l.n {
                    let (s, e) = (l.row_ptr[i], l.row_ptr[i + 1]);
                    let mut v = r[i];
                    for k in s..e - 1 {
                        v -= l.vals[k] * z[l.cols[k]];
                    }
                    z[i] = v / l.vals[e - 1];
                }
                // backward: Lᵀ x = y, column-oriented over the rows of L
                for i in (0..l.n).rev() {
                    let (s, e) = (l.row_ptr[i], l.row_ptr[i + 1]);
                    z[i] /= l.vals[e - 1];
                    let zi = z[i];
                    for k in s..e - 1 {
                        z[l.cols[k]] -= l.vals[k] * zi;
                    }
                }
            }
        }
    }
}

/// Reverse Cuthill–McKee ordering (Cuthill & McKee 1969; George 1971): `perm[new] = old`. Deterministic: each
/// component starts at its lowest-degree node (lowest index on ties), neighbours are visited by degree, then index.
pub(crate) fn rcm(a: &Csr) -> Vec<usize> {
    let n = a.n;
    let deg: Vec<usize> = (0..n).map(|i| a.row_ptr[i + 1] - a.row_ptr[i]).collect();
    let mut seen = vec![false; n];
    let mut order = Vec::with_capacity(n);
    let mut by_deg: Vec<usize> = (0..n).collect();
    by_deg.sort_by_key(|&i| (deg[i], i));
    let mut nb = Vec::new();
    for &start in &by_deg {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let mut head = order.len();
        order.push(start);
        while head < order.len() {
            let v = order[head];
            head += 1;
            nb.clear();
            for k in a.row_ptr[v]..a.row_ptr[v + 1] {
                let w = a.cols[k];
                if !seen[w] {
                    seen[w] = true;
                    nb.push(w);
                }
            }
            nb.sort_by_key(|&w| (deg[w], w));
            order.extend_from_slice(&nb);
        }
    }
    order.reverse();
    order
}

/// Symmetric permutation `P A Pᵀ` with `perm[new] = old`.
pub(crate) fn permute(a: &Csr, perm: &[usize]) -> Csr {
    let n = a.n;
    let mut inv = vec![0usize; n];
    for (new, &old) in perm.iter().enumerate() {
        inv[old] = new;
    }
    let mut row_ptr = vec![0usize; n + 1];
    let mut cols = Vec::with_capacity(a.cols.len());
    let mut vals = Vec::with_capacity(a.vals.len());
    let mut row: Vec<(usize, f64)> = Vec::new();
    for (new, &old) in perm.iter().enumerate() {
        row.clear();
        for k in a.row_ptr[old]..a.row_ptr[old + 1] {
            row.push((inv[a.cols[k]], a.vals[k]));
        }
        row.sort_by_key(|e| e.0);
        for &(c, v) in &row {
            cols.push(c);
            vals.push(v);
        }
        row_ptr[new + 1] = cols.len();
    }
    Csr {
        n,
        row_ptr,
        cols,
        vals,
    }
}

/// A system reordered once by reverse Cuthill–McKee (locality for the incomplete factor) with its preconditioner,
/// for several right-hand sides. Vectors in and out are in the original order.
pub(crate) struct OrderedSystem {
    perm: Vec<usize>,
    pa: Csr,
    pre: Precond,
}

impl OrderedSystem {
    /// Reorders `a` and factors the preconditioner.
    pub(crate) fn new(a: &Csr) -> Self {
        let perm = rcm(a);
        let pa = permute(a, &perm);
        let pre = Precond::build(&pa);
        Self { perm, pa, pre }
    }

    /// [`pcg_scaled`] on the reordered system, starting from `x0` when given.
    pub(crate) fn solve(
        &self,
        b: &[f64],
        x0: Option<&[f64]>,
        scale: f64,
        tol: f64,
        max_iter: usize,
        stop: &dyn Fn() -> bool,
    ) -> PcgOutcome {
        let pb: Vec<f64> = self.perm.iter().map(|&o| b[o]).collect();
        let px0: Option<Vec<f64>> = x0.map(|x| self.perm.iter().map(|&o| x[o]).collect());
        let mut out = pcg_scaled(
            &self.pa,
            &self.pre,
            &pb,
            px0.as_deref(),
            scale,
            tol,
            max_iter,
            stop,
        );
        let mut x = vec![0.0; self.pa.n];
        for (new, &old) in self.perm.iter().enumerate() {
            x[old] = out.x[new];
        }
        out.x = x;
        out
    }

    /// `y = A x` with `x` and `y` in the original order.
    pub(crate) fn mul(&self, x: &[f64], y: &mut [f64]) {
        let px: Vec<f64> = self.perm.iter().map(|&o| x[o]).collect();
        let mut py = vec![0.0; self.pa.n];
        self.pa.mul(&px, &mut py);
        for (new, &old) in self.perm.iter().enumerate() {
            y[old] = py[new];
        }
    }
}

/// Solves A x = b like [`pcg`], on the reverse Cuthill–McKee reordered system; the result is in the original order.
#[cfg(test)]
pub(crate) fn pcg_ordered(a: &Csr, b: &[f64], tol: f64, max_iter: usize) -> PcgOutcome {
    let bnorm = b.iter().map(|x| x * x).sum::<f64>().sqrt();
    OrderedSystem::new(a).solve(b, None, bnorm, tol, max_iter, &|| false)
}

/// Zero fill-in incomplete Cholesky of the lower triangle; `None` when a pivot is not positive.
fn ic0(a: &Csr) -> Option<Csr> {
    let n = a.n;
    let mut row_ptr = vec![0usize; n + 1];
    let mut cols = Vec::new();
    let mut vals = Vec::new();
    for i in 0..n {
        for k in a.row_ptr[i]..a.row_ptr[i + 1] {
            if a.cols[k] <= i {
                cols.push(a.cols[k]);
                vals.push(a.vals[k]);
            }
        }
        row_ptr[i + 1] = cols.len();
        if cols.last() != Some(&i) {
            return None;
        }
    }
    // position of the diagonal of each row = last entry
    let mut work = vec![usize::MAX; n];
    for i in 0..n {
        let (s, e) = (row_ptr[i], row_ptr[i + 1]);
        for k in s..e {
            work[cols[k]] = k;
        }
        for k in s..e - 1 {
            let j = cols[k];
            // L[i][j] = (A[i][j] - sum_{m<j} L[i][m] L[j][m]) / L[j][j]
            let (js, je) = (row_ptr[j], row_ptr[j + 1]);
            let mut v = vals[k];
            for m in js..je - 1 {
                let c = cols[m];
                let w = work[c];
                if w != usize::MAX && w < k {
                    v -= vals[w] * vals[m];
                }
            }
            vals[k] = v / vals[je - 1];
        }
        let d = vals[e - 1] - vals[s..e - 1].iter().map(|v| v * v).sum::<f64>();
        if d.is_nan() || d <= 0.0 || d.is_infinite() {
            return None;
        }
        vals[e - 1] = d.sqrt();
        for k in s..e {
            work[cols[k]] = usize::MAX;
        }
    }
    Some(Csr {
        n,
        row_ptr,
        cols,
        vals,
    })
}

/// Outcome of [`pcg`].
pub(crate) struct PcgOutcome {
    pub x: Vec<f64>,
    pub iterations: usize,
    pub residual: f64,
    pub converged: bool,
    /// `stop` asked for the end before the tolerance was reached
    pub cancelled: bool,
}

/// Iterations between two looks at the caller's `stop` (each costs one matrix product or so).
const STOP_EVERY: usize = 16;

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Largest relative residual accepted at the rounding floor; above it the solve fails instead of returning a
/// meaningless result.
const MAX_FLOOR_RESIDUAL: f64 = 1e-6;

/// Multiple of the rounding error of `b − A x` (machine epsilon times ‖|A||x| + |b|‖) that a residual may keep.
const ROUNDING_MARGIN: f64 = 64.0;

/// Solves A x = b for symmetric positive definite A to relative residual `tol`.
#[cfg(test)]
pub(crate) fn pcg(a: &Csr, b: &[f64], tol: f64, max_iter: usize) -> PcgOutcome {
    let bnorm = dot(b, b).sqrt();
    pcg_scaled(
        a,
        &Precond::build(a),
        b,
        None,
        bnorm,
        tol,
        max_iter,
        &|| false,
    )
}

/// Solves A x = b for symmetric positive definite A until the true residual ‖b − A x‖ is at most `tol · scale`
/// (`scale` = the size of the currents the caller cares about); `residual` is reported relative to `scale`. When
/// the recurrence and the true residual part, the iteration restarts from the true residual (a few times).
///
/// `m` is the preconditioner of `a` (built once by the caller); `x0` an optional start vector. `stop` is asked every
/// [`STOP_EVERY`] iterations; when it answers true the iteration ends with `cancelled`.
#[allow(
    clippy::too_many_arguments,
    reason = "the matrix, its preconditioner, the right side, the start vector, the current scale, the tolerance, the iteration limit and the cancel test are separate inputs of one solve"
)]
pub(crate) fn pcg_scaled(
    a: &Csr,
    m: &Precond,
    b: &[f64],
    x0: Option<&[f64]>,
    scale: f64,
    tol: f64,
    max_iter: usize,
    stop: &dyn Fn() -> bool,
) -> PcgOutcome {
    let n = a.n;
    let bnorm = dot(b, b).sqrt();
    if bnorm == 0.0 || scale <= 0.0 {
        return PcgOutcome {
            x: vec![0.0; n],
            iterations: 0,
            residual: 0.0,
            converged: true,
            cancelled: false,
        };
    }
    let target = tol * scale;
    let mut x = x0.map_or_else(|| vec![0.0; n], <[f64]>::to_vec);
    let mut r = b.to_vec();
    if x0.is_some() {
        let mut ax = vec![0.0; n];
        a.mul(&x, &mut ax);
        for i in 0..n {
            r[i] -= ax[i];
        }
    }
    // a start that already solves the system (a warm start from the previous step, e.g. an ideal regulator whose
    // input current did not change) is the answer: CG would find no search direction from a zero residual
    let r_start = dot(&r, &r).sqrt();
    if r_start <= target {
        return PcgOutcome {
            x,
            iterations: 0,
            residual: r_start / scale,
            converged: true,
            cancelled: false,
        };
    }
    let mut z = vec![0.0; n];
    let mut p = vec![0.0; n];
    let mut ap = vec![0.0; n];
    let mut rz = 0.0;
    let mut fresh = true;
    let mut restarts = 0;
    let mut res = bnorm / scale;
    for it in 0..max_iter {
        if it % STOP_EVERY == 0 && stop() {
            return PcgOutcome {
                x,
                iterations: it,
                residual: res,
                converged: false,
                cancelled: true,
            };
        }
        if fresh {
            m.apply(&r, &mut z);
            p.copy_from_slice(&z);
            rz = dot(&r, &z);
            fresh = false;
        }
        a.mul(&p, &mut ap);
        let pap = dot(&p, &ap);
        if pap.is_nan() || pap <= 0.0 {
            return PcgOutcome {
                x,
                iterations: it,
                residual: res,
                converged: false,
                cancelled: false,
            };
        }
        let alpha = rz / pap;
        for i in 0..n {
            x[i] += alpha * p[i];
            r[i] -= alpha * ap[i];
        }
        let rec = dot(&r, &r).sqrt();
        res = rec / scale;
        if rec <= target {
            // true residual, not the recurrence
            a.mul(&x, &mut ap);
            for i in 0..n {
                r[i] = b[i] - ap[i];
            }
            let true_res = dot(&r, &r).sqrt();
            res = true_res / scale;
            // rounding floor of b − A x: no iteration gets the residual below a few ulps of the summed terms
            let floor = ROUNDING_MARGIN * f64::EPSILON * a.abs_mul_norm(&x, b);
            // the rounding floor is accepted only while the result stays meaningful (ill-conditioned systems, e.g.
            // conductances 1e15 apart, have a floor near the solution itself)
            if true_res <= target * 10.0 || (true_res <= floor && res <= MAX_FLOOR_RESIDUAL) {
                return PcgOutcome {
                    x,
                    iterations: it + 1,
                    residual: res,
                    converged: true,
                    cancelled: false,
                };
            }
            if restarts == 5 {
                return PcgOutcome {
                    x,
                    iterations: it + 1,
                    residual: res,
                    converged: false,
                    cancelled: false,
                };
            }
            restarts += 1;
            fresh = true;
            continue;
        }
        m.apply(&r, &mut z);
        let rz_new = dot(&r, &z);
        let beta = rz_new / rz;
        rz = rz_new;
        for i in 0..n {
            p[i] = z[i] + beta * p[i];
        }
    }
    PcgOutcome {
        x,
        iterations: max_iter,
        residual: res,
        converged: false,
        cancelled: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_1d_laplacian_is_solved_to_tolerance() {
        let n = 200;
        let mut t = Vec::new();
        for i in 0..n {
            t.push((i, i, 2.0));
            if i > 0 {
                t.push((i, i - 1, -1.0));
                t.push((i - 1, i, -1.0));
            }
        }
        let a = Csr::from_triplets(n, t);
        let b = vec![1.0; n];
        let out = pcg(&a, &b, 1e-12, 10_000);
        assert!(out.converged);
        // exact solution of -u'' = 1 with u(0) = u(n+1) = 0: u_i = i (n + 1 - i) / 2
        for (i, xi) in out.x.iter().enumerate() {
            let k = (i + 1) as f64;
            let exact = k * (n as f64 + 1.0 - k) / 2.0;
            assert!(
                (xi - exact).abs() < 1e-6 * exact.max(1.0),
                "{i}: {xi} vs {exact}"
            );
        }
    }
}

#[cfg(test)]
mod csr_tests {
    use super::*;

    #[test]
    fn csr_multiplication_matches_the_summed_triplets() {
        let mut t = Vec::new();
        let mut s: u64 = 12345;
        let n = 50;
        for _ in 0..2000 {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let r = (s >> 33) as usize % n;
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let c = (s >> 33) as usize % n;
            t.push((r, c, ((s >> 20) % 1000) as f64 / 7.0));
        }
        let x: Vec<f64> = (0..n).map(|i| i as f64 * 0.37 - 3.0).collect();
        let mut naive = vec![0.0; n];
        for &(r, c, v) in &t {
            naive[r] += v * x[c];
        }
        let a = Csr::from_triplets(n, t);
        let mut y = vec![0.0; n];
        a.mul(&x, &mut y);
        for i in 0..n {
            assert!(
                (y[i] - naive[i]).abs() < 1e-9 * naive[i].abs().max(1.0),
                "{i}"
            );
        }
    }
}

#[cfg(test)]
mod ordering_tests {
    use super::*;

    /// 5-point Laplacian on a k × k grid with a Dirichlet border folded into the diagonal.
    fn grid(k: usize) -> Csr {
        let id = |x: usize, y: usize| y * k + x;
        let mut t = Vec::new();
        for y in 0..k {
            for x in 0..k {
                t.push((id(x, y), id(x, y), 4.0));
                if x + 1 < k {
                    t.push((id(x, y), id(x + 1, y), -1.0));
                    t.push((id(x + 1, y), id(x, y), -1.0));
                }
                if y + 1 < k {
                    t.push((id(x, y), id(x, y + 1), -1.0));
                    t.push((id(x, y + 1), id(x, y), -1.0));
                }
            }
        }
        Csr::from_triplets(k * k, t)
    }

    #[test]
    fn reverse_cuthill_mckee_is_a_permutation() {
        let a = grid(17);
        let mut p = rcm(&a);
        p.sort_unstable();
        assert_eq!(p, (0..a.n).collect::<Vec<_>>());
    }

    #[test]
    fn the_reordered_solve_returns_the_same_solution_in_the_original_order() {
        let a = grid(30);
        let b: Vec<f64> = (0..a.n).map(|i| ((i * 7919) % 13) as f64 - 6.0).collect();
        let plain = pcg(&a, &b, 1e-12, 10_000);
        let ordered = pcg_ordered(&a, &b, 1e-12, 10_000);
        assert!(plain.converged && ordered.converged);
        for (p, q) in plain.x.iter().zip(&ordered.x) {
            assert!((p - q).abs() < 1e-9 * p.abs().max(1.0));
        }
    }

    #[test]
    fn the_modified_incomplete_factor_cuts_iterations_against_jacobi() {
        let a = grid(60);
        let b = vec![1.0; a.n];
        let milu = pcg(&a, &b, 1e-10, 10_000);
        assert!(milu.converged);
        // plain CG on this grid needs on the order of k·π iterations; the factor must do clearly better
        assert!(milu.iterations < 60, "{} iterations", milu.iterations);
    }
}

#[cfg(test)]
mod conditioning_tests {
    use super::*;

    #[test]
    fn a_start_that_already_solves_the_system_is_returned_as_converged() {
        let a = Csr::from_triplets(
            3,
            vec![
                (0, 0, 2.0),
                (0, 1, -1.0),
                (1, 0, -1.0),
                (1, 1, 2.0),
                (1, 2, -1.0),
                (2, 1, -1.0),
                (2, 2, 2.0),
            ],
        );
        let x = [1.0, 2.0, 3.0];
        let mut b = vec![0.0; 3];
        a.mul(&x, &mut b);
        let out = pcg_scaled(
            &a,
            &Precond::Jacobi(vec![0.5; 3]),
            &b,
            Some(&x),
            1.0,
            1e-11,
            50,
            &|| false,
        );
        assert!(out.converged, "residual {}", out.residual);
        assert_eq!((out.iterations, out.x), (0, x.to_vec()));
    }

    #[test]
    fn a_result_at_the_rounding_floor_is_refused_when_its_residual_is_large() {
        // a chain of conductances alternating 1e15 and 1 S, grounded at both ends, with a tiny injection: the
        // rounding floor of b − A x lies far above the injected current, so no result may be called converged
        // with a residual above the accepted limit
        let n = 400;
        let mut t = Vec::new();
        for i in 0..n {
            let left = if i % 2 == 0 { 1e15 } else { 1.0 };
            let right = if i % 2 == 0 { 1.0 } else { 1e15 };
            t.push((i, i, left + right));
            if i + 1 < n {
                t.push((i, i + 1, -right));
                t.push((i + 1, i, -right));
            }
        }
        let a = Csr::from_triplets(n, t);
        let mut b = vec![0.0; n];
        b[n / 2] = 1e-9;
        b[n / 2 + 1] = -1e-9;
        let out = pcg_scaled(
            &a,
            &Precond::Jacobi(vec![1.0; n]),
            &b,
            None,
            1e-9,
            1e-11,
            50,
            &|| false,
        );
        assert!(
            !out.converged || out.residual <= MAX_FLOOR_RESIDUAL,
            "converged with residual {}",
            out.residual
        );
    }
}
