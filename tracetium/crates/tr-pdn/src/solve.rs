//! DC solver: stationary current flow in 2D copper layers joined by plated barrels.
//!
//! Method (textbook finite elements, e.g. Zienkiewicz & Taylor, *The Finite Element Method*, vol. 1, ch. 3):
//! each copper layer of a net is a sheet of conductance `σ·t`; the potential is linear on triangles (P1) and the
//! element conductance matrix is `σ t (bᵢbⱼ + cᵢcⱼ) / (4A)`. A barrel segment between two layers is a resistor
//! `L / (σ π (r² − (r − t_p)²))` attached to all nodes on its hole edge. Pads are equipotential patches. Devices are
//! stamped as conductances and current injections (nodal analysis); ideal sources (zero output resistance) and ideal
//! series drops are eliminated as fixed potential offsets between node groups, so the reduced system stays symmetric
//! positive definite and is solved by preconditioned conjugate gradients. Regulator inputs are found by fixed-point
//! iteration on the output current.

use std::collections::BTreeMap;

use crate::mesh::{self, Mesh};
use crate::sparse::{Csr, OrderedSystem};
use crate::{
    Assumption, Barrel, BarrelResult, DcProblem, DcResult, DeviceKind, DeviceTerminal, LayerField,
    LayerIndex, Location, NetKey, PdnError, PinRef, PinResult, Point, Poly, RailReference,
    RailResult, RailRole, RegulatorInput, Violation, ViolationKind,
};

/// Relative tolerance of the linear solve.
const TOL: f64 = 1e-11;
/// Largest number of conjugate gradient iterations.
const MAX_ITER: usize = 200_000;
/// Largest number of regulator fixed-point iterations.
const MAX_OUTER: usize = 100;
/// Largest relative current imbalance (Kirchhoff's current law against the load currents) a result may carry.
const BALANCE_TOL: f64 = 1e-6;
/// Sources and regulator outputs below this |voltage| (net ties, current probes) fix a potential but feed no rail:
/// they are treated like series parts, never as the voltage a drop is judged against.
const NET_TIE_V: f64 = 1e-3;
/// Ideal voltage below which a nominal reached through parts is taken as exactly 0 V (12 V less 12 V of drops).
const ZERO_V: f64 = 1e-9;
/// Judgements per net (output, return), and the nets left unjudged for too many references.
type Judged = (Vec<[Option<Nominal>; 2]>, Vec<bool>);
/// Most distinct references (equal paths of parts with different `v_drop`s) one net may take from one supply's role
/// search
/// before the circuit is rejected with [`PdnError::TooManyReferences`] (with a drop limit; without one that net and
/// those reached from it are left unjudged and named): every one can decide a verdict once later parts shift them,
/// so none is dropped.
const MAX_REFS: usize = 4096;
/// Resistance taken for an ideal series part when the share of a supply's current along its paths is estimated.
const IDEAL_PART_R: f64 = 1e-9;
/// Share of a supply's current a net must carry to take its role across series parts (see `Model::judgements`).
const SHARE: f64 = 0.01;
/// Relative change of regulator input currents that ends the fixed-point iteration.
const OUTER_TOL: f64 = 1e-9;

/// Relative change of regulator input currents below which a fixed-point iteration that no longer shrinks is
/// taken as converged (the device currents carry the rounding of the linear solve).
const OUTER_NOISE: f64 = 1e-7;

/// Solves the DC problem: voltage drop, current density, pin and barrel currents, rail summaries, limit violations.
pub fn solve_dc(problem: &DcProblem) -> Result<DcResult, PdnError> {
    solve_with(problem, &|| false)
}

/// [`solve_dc`] that stops when `cancel` is cancelled, with [`PdnError::Cancelled`]. It looks at the token before
/// and after every copper layer it meshes, every few iterations of the linear solve and in each round of the
/// regulator iteration, so it ends within about one of those steps; meshing one layer is not interrupted. A result
/// it returns is the same as [`solve_dc`]'s.
pub fn solve_dc_cancellable(
    problem: &DcProblem,
    cancel: &crate::CancelToken,
) -> Result<DcResult, PdnError> {
    solve_with(problem, &|| cancel.is_cancelled())
}

pub(crate) fn solve_with(
    problem: &DcProblem,
    stop: &dyn Fn() -> bool,
) -> Result<DcResult, PdnError> {
    check(stop)?;
    problem.validate()?;
    let model = Model::build(problem, stop)?;
    model.solve(problem, stop)
}

#[cfg(test)]
thread_local! {
    /// Whether this thread is judging roles (`Model::judgements`), for the cancel tests.
    pub(crate) static JUDGING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Marks the role judgement on this thread while it lives.
#[cfg(test)]
struct Judging;

#[cfg(test)]
impl Judging {
    fn start() -> Self {
        JUDGING.with(|j| j.set(true));
        Judging
    }
}

#[cfg(test)]
impl Drop for Judging {
    fn drop(&mut self) {
        JUDGING.with(|j| j.set(false));
    }
}

/// [`PdnError::Cancelled`] when `stop` asks for it.
fn check(stop: &dyn Fn() -> bool) -> Result<(), PdnError> {
    if stop() {
        Err(PdnError::Cancelled)
    } else {
        Ok(())
    }
}

/// Union-find over nodes with potential offsets: `u[i] = u[root] + off[i]`.
struct OffsetSets {
    parent: Vec<usize>,
    off: Vec<f64>,
}

impl OffsetSets {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
            off: vec![0.0; n],
        }
    }

    fn find(&mut self, i: usize) -> (usize, f64) {
        let mut path = Vec::new();
        let mut r = i;
        while self.parent[r] != r {
            path.push(r);
            r = self.parent[r];
        }
        // compress: walk from the node nearest the root outwards
        for &n in path.iter().rev() {
            let p = self.parent[n];
            if p != r {
                self.off[n] += self.off[p];
                self.parent[n] = r;
            }
        }
        (r, self.off[i])
    }

    /// Records `u[a] - u[b] = d`. Returns false when it contradicts earlier records.
    fn link(&mut self, a: usize, b: usize, d: f64) -> bool {
        let (ra, oa) = self.find(a);
        let (rb, ob) = self.find(b);
        if ra == rb {
            return (oa - ob - d).abs() <= 1e-9 * (1.0 + d.abs());
        }
        let (lo, hi, o) = if ra < rb {
            (ra, rb, -(d - oa + ob))
        } else {
            (rb, ra, d - oa + ob)
        };
        // keep the smaller index as root for determinism: u[hi] = u[lo] + o
        self.parent[hi] = lo;
        self.off[hi] = o;
        true
    }
}

/// Plain union-find (equipotential clusters without offsets).
#[derive(Clone)]
struct Sets(Vec<usize>);

impl Sets {
    fn find(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }
    fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
            self.0[hi] = lo;
        }
    }
}

/// Mesh of one net on one layer, placed in the global node numbering.
struct LayerMesh {
    net: usize,
    layer: LayerIndex,
    mesh: Mesh,
    first: usize,
    sheet_g: f64,
}

/// A two-terminal conductance between global nodes.
struct Link {
    a: usize,
    b: usize,
    g: f64,
    /// Barrel (net, barrel index, segment) when the link is a barrel segment.
    barrel: Option<(usize, usize)>,
}

/// Global node of a device terminal (all its pins merged).
struct TermNode {
    node: usize,
}

struct Model {
    meshes: Vec<LayerMesh>,
    links: Vec<Link>,
    n: usize,
    /// node of each device terminal, per device in order of `DeviceKind::terminals`
    dev_nodes: Vec<Vec<TermNode>>,
    /// equipotential merges (pads, barrel rings, device pins)
    merges: Vec<(usize, usize)>,
    /// (net, terminal index) -> global nodes of the pad on its meshes
    pad_nodes: BTreeMap<(usize, usize), Vec<usize>>,
    /// (net, terminal index) -> node the device joins (the soldered layer's contact of a through-hole pad)
    lead_node: BTreeMap<(usize, usize), usize>,
    /// net, barrel -> list of (layer, barrel-layer node)
    barrel_nodes: BTreeMap<(usize, usize), Vec<(LayerIndex, usize)>>,
    /// nodes of each barrel ring on each layer, with the barrel's (net, index)
    rings: Vec<((usize, usize), Vec<usize>)>,
    assumptions: Vec<Assumption>,
}

fn net_index(problem: &DcProblem, key: &NetKey) -> usize {
    problem
        .nets
        .iter()
        .position(|n| &n.net == key)
        .expect("validate() checked that every device net exists")
}

/// Largest relative difference between `perimeter / π` of a polygon hole and [`Barrel::drill_m`] for the hole to
/// count as the barrel's drilled hole (an equal-area or equal-perimeter polygon of a circle or slot lies well
/// inside; a cut-out or a loop of copper around a barrel without a land does not).
const HOLE_MATCH: f64 = 0.05;

/// Global nodes where barrel `b` joins the layer mesh `lm` (whose copper is `polys`): the nodes on the edge of the
/// polygon hole that contains the barrel centre and matches the drill in size (the drilled hole, whatever its
/// polygon form), or, in solid copper without a hole, the nodes within the drilled radius. Empty where the net has
/// no copper at the barrel on that layer, or only copper farther away than its drilled hole.
fn barrel_joint(polys: &[&Poly], lm: &LayerMesh, b: &Barrel) -> Vec<usize> {
    let nodes = lm
        .mesh
        .nodes
        .iter()
        .enumerate()
        .filter(|(k, _)| lm.mesh.used[*k]);
    if let Some(hole) = mesh::hole_around(polys, b.at) {
        let d = mesh::ring_perimeter(hole) / std::f64::consts::PI;
        if (d / b.drill_m - 1.0).abs() > HOLE_MATCH {
            return Vec::new();
        }
        let tol = 1e-6 * mesh::ring_extent(hole).max(1e-9);
        let bx = mesh::ring_box(hole);
        let bx = [bx[0] - tol, bx[1] - tol, bx[2] + tol, bx[3] + tol];
        return nodes
            .filter(|(_, p)| mesh::in_box(&bx, **p) && mesh::ring_dist(hole, **p) <= tol)
            .map(|(k, _)| lm.first + k)
            .collect();
    }
    if !polys.iter().any(|q| mesh::inside_or_on(q, b.at)) {
        return Vec::new();
    }
    let r = b.drill_m / 2.0;
    let tol = (r * 1e-6).max(1e-9);
    nodes
        .filter(|(_, p)| ((p.x - b.at.x).powi(2) + (p.y - b.at.y).powi(2)).sqrt() <= r + tol)
        .map(|(k, _)| lm.first + k)
        .collect()
}

/// Ideal potential of every active root: the component's reference root is 0 V, and every other root takes the
/// potential of the first fixed node it is joined to (breadth-first over the conductance stamps, in node order, so
/// the result is deterministic). Copper joins at equal potential; a device link in `offsets` (`u_a − u_b = v`: a
/// source or regulator output with `r_out`, a series part with `v_drop`) at its ideal voltage, so that its large
/// Norton current v / r cancels exactly in the deviation system. Roots of inactive components stay 0.
fn start_potentials(
    n: usize,
    roots: &[(usize, f64)],
    stamps: &[(usize, usize, f64)],
    offsets: &[(usize, usize, f64)],
    ref_node: &BTreeMap<usize, (usize, f64)>,
    active: &[bool],
) -> Vec<f64> {
    // the stamps of an offset link are replaced by the offset edge itself
    let linked: std::collections::HashMap<(usize, usize), f64> = offsets
        .iter()
        .flat_map(|&(a, b, v)| [((a, b), -v), ((b, a), v)])
        .collect();
    // adjacency of global nodes (CSR by counting), with the expected rise u_j − u_i along each edge
    let mut deg = vec![0usize; n + 1];
    for &(i, j, v) in stamps {
        if i != j && v != 0.0 {
            deg[i + 1] += 1;
        }
    }
    for k in 0..n {
        deg[k + 1] += deg[k];
    }
    let mut adj = vec![(0usize, 0.0f64, 0.0f64); deg[n]];
    let mut fill = deg.clone();
    for &(i, j, v) in stamps {
        if i != j && v != 0.0 {
            adj[fill[i]] = (j, linked.get(&(i, j)).copied().unwrap_or(0.0), v.abs());
            fill[i] += 1;
        }
    }
    // members of each root
    let mut first = vec![usize::MAX; n];
    let mut next = vec![usize::MAX; n];
    for i in (0..n).rev() {
        let r = roots[i].0;
        next[i] = first[r];
        first[r] = i;
    }
    let mut val = vec![0.0; n];
    let mut seen = vec![false; n];
    // grow along the most conductive edges first (a maximum spanning tree, by decades of conductance): copper and
    // ideal parts set a net's potential before a large resistor to another net can, so the start is near the
    // solution and the accuracy scale is the real currents
    const DECADES: usize = 80;
    let decade = |g: f64| (g.log10().floor() + 40.0).clamp(0.0, (DECADES - 1) as f64) as usize;
    let mut buckets: Vec<Vec<(usize, f64)>> = vec![Vec::new(); DECADES];
    let mut top = 0usize;
    let push_edges = |r: usize,
                      buckets: &mut Vec<Vec<(usize, f64)>>,
                      top: &mut usize,
                      val: &[f64],
                      seen: &[bool]| {
        let mut i = first[r];
        while i != usize::MAX {
            for &(j, rise, g) in &adj[deg[i]..deg[i + 1]] {
                let rj = roots[j].0;
                if seen[rj] {
                    continue;
                }
                // u_j ≈ u_i + rise: root value of j = u_j − off_j
                let k = decade(g);
                buckets[k].push((rj, val[r] + roots[i].1 + rise - roots[j].1));
                *top = (*top).max(k);
            }
            i = next[i];
        }
    };
    let mut starts: Vec<usize> = ref_node
        .values()
        .map(|&(r, _)| r)
        .filter(|&r| active[r])
        .collect();
    starts.sort_unstable();
    starts.dedup();
    for r in starts {
        if !seen[r] {
            seen[r] = true;
            push_edges(r, &mut buckets, &mut top, &val, &seen);
        }
    }
    loop {
        while top > 0 && buckets[top].is_empty() {
            top -= 1;
        }
        let Some((rj, v)) = buckets[top].pop() else {
            break;
        };
        if seen[rj] {
            continue;
        }
        seen[rj] = true;
        val[rj] = v;
        push_edges(rj, &mut buckets, &mut top, &val, &seen);
    }
    val
}

impl Model {
    fn build(problem: &DcProblem, stop: &dyn Fn() -> bool) -> Result<Self, PdnError> {
        let sigma = problem.material.sigma();
        let mut meshes = Vec::new();
        let mut n = 0usize;
        for (ni, net) in problem.nets.iter().enumerate() {
            for area in &net.areas {
                let mut extra = Vec::new();
                for b in &net.barrels {
                    if b.from <= area.layer && area.layer <= b.to {
                        extra.push(b.at);
                    }
                }
                let mut lines: Vec<&[crate::Point]> = Vec::new();
                for t in &net.terminals {
                    for c in t.contacts.iter().filter(|c| c.layer == area.layer) {
                        extra.push(mesh::centroid(&c.poly));
                        lines.push(&c.poly.outer);
                        lines.extend(c.poly.holes.iter().map(Vec::as_slice));
                    }
                }
                check(stop)?;
                let m = mesh::mesh_layer(
                    &area.polys,
                    &extra,
                    &lines,
                    problem.mesh.max_edge_m,
                    problem.mesh.min_edge_m,
                )?;
                check(stop)?;
                let thickness = problem.layers[area.layer.0 as usize].thickness_m;
                let count = m.nodes.len();
                meshes.push(LayerMesh {
                    net: ni,
                    layer: area.layer,
                    mesh: m,
                    first: n,
                    sheet_g: sigma * thickness,
                });
                n += count;
            }
        }
        let mut merges = Vec::new();
        let mut pad_nodes = BTreeMap::new();
        // node a device joins on each terminal (the soldered layer's contact of a through-hole pad)
        let mut lead_node: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        let mut plating_unknown: Vec<String> = Vec::new();
        let mut plating_bad: Vec<String> = Vec::new();
        // through-hole pads with a soldered layer, joined once the barrels are known: (net, terminal, nodes per
        // layer, soldered layer, name)
        type Split = (
            usize,
            usize,
            BTreeMap<LayerIndex, Vec<usize>>,
            LayerIndex,
            String,
        );
        let mut split: Vec<Split> = Vec::new();
        for (ni, net) in problem.nets.iter().enumerate() {
            for (ti, t) in net.terminals.iter().enumerate() {
                // nodes per layer of the pad
                let mut by_layer: BTreeMap<LayerIndex, Vec<usize>> = BTreeMap::new();
                for c in &t.contacts {
                    for lm in meshes
                        .iter()
                        .filter(|lm| lm.net == ni && lm.layer == c.layer)
                    {
                        for (k, p) in lm.mesh.nodes.iter().enumerate() {
                            if mesh::inside_or_on(&c.poly, *p) && lm.mesh.used[k] {
                                by_layer.entry(c.layer).or_default().push(lm.first + k);
                            }
                        }
                    }
                }
                let nodes: Vec<usize> = by_layer.values().flatten().copied().collect();
                if nodes.is_empty() {
                    return Err(PdnError::MissingData {
                        what: format!(
                            "pad {} ({}.{}) does not touch the copper of net {}",
                            t.pad_id, t.pin.component, t.pin.pin, net.net.0
                        ),
                    });
                }
                // a through-hole pad: contacts on several layers around a barrel of the net
                let plated = by_layer.len() > 1
                    && net.barrels.iter().any(|b| {
                        t.contacts.iter().any(|c| {
                            let outline = Poly {
                                outer: c.poly.outer.clone(),
                                holes: Vec::new(),
                            };
                            b.from <= c.layer
                                && c.layer <= b.to
                                && mesh::inside_or_on(&outline, b.at)
                        })
                    });
                let name = || format!("{}.{} ({})", t.pin.component, t.pin.pin, t.pad_id);
                let soldered = match (plated, t.soldered) {
                    (true, Some(l)) if by_layer.contains_key(&l) => Some(l),
                    (true, Some(_)) => {
                        plating_bad.push(name());
                        None
                    }
                    (true, None) => {
                        plating_unknown.push(name());
                        None
                    }
                    (false, _) => None,
                };
                match soldered {
                    // decided below, once it is known which layers the plating inside the pad joins
                    Some(l) => split.push((ni, ti, by_layer.clone(), l, name())),
                    None => {
                        for w in nodes.windows(2) {
                            merges.push((w[0], w[1]));
                        }
                        lead_node.insert((ni, ti), nodes[0]);
                    }
                }
                pad_nodes.insert((ni, ti), nodes);
            }
        }
        let mut links = Vec::new();
        let mut barrel_nodes = BTreeMap::new();
        let mut rings = Vec::new();
        let mut assumptions = Vec::new();
        if !plating_unknown.is_empty() {
            assumptions.push(Assumption::new(
                Assumption::PAD_PLATING_NOT_CHECKED,
                format!(
                    "through-hole pads {}: the soldered layer is not given, so all their layers are held at one \
                     potential and the current in their plating is not checked",
                    plating_unknown.join(", ")
                ),
            ));
        }
        if !plating_bad.is_empty() {
            assumptions.push(Assumption::new(
                Assumption::PAD_PLATING_NOT_CHECKED,
                format!(
                    "through-hole pads {}: the given soldered layer has no contact of the pad, so all their layers \
                     are held at one potential and the current in their plating is not checked",
                    plating_bad.join(", ")
                ),
            ));
        }
        for (ni, net) in problem.nets.iter().enumerate() {
            // copper of the net per layer mesh, gathered once for all its barrels
            let layer_polys: Vec<Vec<&Poly>> = meshes
                .iter()
                .map(|lm| {
                    if lm.net != ni {
                        return Vec::new();
                    }
                    net.areas
                        .iter()
                        .filter(|a| a.layer == lm.layer)
                        .flat_map(|a| a.polys.iter())
                        .collect()
                })
                .collect();
            for (bi, b) in net.barrels.iter().enumerate() {
                let r = b.drill_m / 2.0;
                let mut touched: Vec<(LayerIndex, usize)> = Vec::new();
                for (li, lm) in meshes.iter().enumerate() {
                    if lm.net != ni || b.from > lm.layer || lm.layer > b.to {
                        continue;
                    }
                    let ring = barrel_joint(&layer_polys[li], lm, b);
                    if let Some(&first) = ring.first() {
                        for &k in &ring[1..] {
                            merges.push((first, k));
                        }
                        touched.push((lm.layer, first));
                        rings.push(((ni, bi), ring.clone()));
                    }
                }
                touched.sort_by_key(|t| t.0);
                if touched.len() < 2 {
                    assumptions.push(Assumption::new(
                        Assumption::BARREL_NOT_CONNECTED,
                        format!(
                            "barrel {} of net {} reaches copper of its net on {} layer(s) and carries no current",
                            b.id,
                            net.net.0,
                            touched.len()
                        ),
                    ));
                }
                let area = std::f64::consts::PI * (r * r - (r - b.plating_m).powi(2));
                for w in touched.windows(2) {
                    // validate() guarantees heights fall strictly with the index, so the length is positive
                    let len = problem.layers[w[0].0 .0 as usize].z_m
                        - problem.layers[w[1].0 .0 as usize].z_m;
                    links.push(Link {
                        a: w[0].1,
                        b: w[1].1,
                        g: sigma * area / len,
                        barrel: Some((ni, bi)),
                    });
                }
                barrel_nodes.insert((ni, bi), touched);
            }
        }
        // a pad with a soldered layer: each layer's contact is one patch and the layers meet only through the
        // plating, if the copper and barrels of its net join every layer's contact to the soldered one's (nodes,
        // not layer numbers: a via may end on an island of its own, or two vias meet on separate pieces of an inner
        // layer); otherwise the pad is held at one potential as without a soldered layer, and named, so a soldered
        // layer never parts copper that is joined without it
        let mut root: Vec<usize> = (0..n).collect();
        fn find(root: &mut [usize], mut k: usize) -> usize {
            while root[k] != k {
                root[k] = root[root[k]];
                k = root[k];
            }
            k
        }
        fn join(root: &mut [usize], a: usize, b: usize) {
            let (ra, rb) = (find(root, a), find(root, b));
            if ra != rb {
                root[ra.max(rb)] = ra.min(rb);
            }
        }
        for lm in &meshes {
            for t in &lm.mesh.triangles {
                join(&mut root, lm.first + t[0], lm.first + t[1]);
                join(&mut root, lm.first + t[1], lm.first + t[2]);
            }
        }
        for &(a, b) in &merges {
            join(&mut root, a, b);
        }
        for l in &links {
            join(&mut root, l.a, l.b);
        }
        let mut plating_short: Vec<String> = Vec::new();
        let mut plating_around: Vec<String> = Vec::new();
        for (ni, ti, by_layer, l, name) in split {
            // each layer's contact is one patch either way: joined at once, without copying the sets
            let mut patch: Vec<(usize, usize)> = Vec::new();
            for v in by_layer.values() {
                for w in v.windows(2) {
                    patch.push((w[0], w[1]));
                    join(&mut root, w[0], w[1]);
                }
            }
            let lead = find(&mut root, by_layer[&l][0]);
            if by_layer.values().all(|v| find(&mut root, v[0]) == lead) {
                merges.extend(patch);
                lead_node.insert((ni, ti), by_layer[&l][0]);
                // joined, but by no barrel inside the pad that reaches two of its layers (its own hole matches no
                // drill): the current between its layers goes round through the net's other copper, so say so
                let net = &problem.nets[ni];
                let t = &net.terminals[ti];
                let own = net.barrels.iter().enumerate().any(|(bi, b)| {
                    let inside = t.contacts.iter().any(|c| {
                        let outline = Poly {
                            outer: c.poly.outer.clone(),
                            holes: Vec::new(),
                        };
                        mesh::inside_or_on(&outline, b.at)
                    });
                    inside
                        && barrel_nodes[&(ni, bi)]
                            .iter()
                            .filter(|(tl, _)| by_layer.contains_key(tl))
                            .count()
                            >= 2
                });
                if !own {
                    plating_around.push(name);
                }
            } else {
                let nodes: Vec<usize> = by_layer.values().flatten().copied().collect();
                for w in nodes.windows(2) {
                    merges.push((w[0], w[1]));
                    join(&mut root, w[0], w[1]);
                }
                lead_node.insert((ni, ti), nodes[0]);
                plating_short.push(name);
            }
        }
        if !plating_around.is_empty() {
            assumptions.push(Assumption::new(
                Assumption::PAD_PLATING_NOT_CHECKED,
                format!(
                    "through-hole pads {}: no barrel inside the pad joins two of its layers, so the current between \
                     its layers is taken through the net's copper and barrels elsewhere and their own plating carries \
                     none",
                    plating_around.join(", ")
                ),
            ));
        }
        if !plating_short.is_empty() {
            assumptions.push(Assumption::new(
                Assumption::PAD_PLATING_NOT_CHECKED,
                format!(
                    "through-hole pads {}: no plating or copper of the net joins all their layers to the soldered one, \
                     so all their layers are held at one potential and the current in their plating is not checked",
                    plating_short.join(", ")
                ),
            ));
        }
        let mut dev_nodes = Vec::new();
        for dev in &problem.devices {
            let mut nodes = Vec::new();
            for term in dev.kind.terminals() {
                let node = n;
                n += 1;
                let ni = net_index(problem, &term.net);
                for pin in &term.pins {
                    for (ti, t) in problem.nets[ni].terminals.iter().enumerate() {
                        if &t.pin == pin {
                            if let Some(&lead) = lead_node.get(&(ni, ti)) {
                                merges.push((node, lead));
                            }
                        }
                    }
                }
                if term.pins.len() > 1 {
                    assumptions.push(Assumption::new(
                        Assumption::PIN_CURRENT_SHARED,
                        format!(
                            "device {}: the current of its {} pins on net {} is shared by the copper",
                            dev.id.0,
                            term.pins.len(),
                            term.net.0
                        ),
                    ));
                }
                nodes.push(TermNode { node });
            }
            dev_nodes.push(nodes);
        }
        Ok(Self {
            meshes,
            links,
            n,
            dev_nodes,
            merges,
            pad_nodes,
            lead_node,
            barrel_nodes,
            rings,
            assumptions,
        })
    }

    fn solve(&self, problem: &DcProblem, stop: &dyn Fn() -> bool) -> Result<DcResult, PdnError> {
        // Equipotential clusters (for currents through ideal devices) and offset sets (for the reduced unknowns).
        let mut clusters = Sets((0..self.n).collect());
        let mut sets = OffsetSets::new(self.n);
        for &(a, b) in &self.merges {
            clusters.union(a, b);
            sets.link(a, b, 0.0);
        }
        // ideal devices: offsets
        let mut ideal: Vec<Option<(usize, usize)>> = vec![None; problem.devices.len()];
        for (d, dev) in problem.devices.iter().enumerate() {
            let t = &self.dev_nodes[d];
            let link = match &dev.kind {
                DeviceKind::VoltageSource { v, r_out, .. } if *r_out == 0.0 => {
                    Some((t[0].node, t[1].node, *v))
                }
                DeviceKind::Series { r, v_drop, .. } if *r == 0.0 => {
                    Some((t[1].node, t[0].node, -*v_drop))
                }
                DeviceKind::Regulator { v_out, r_out, .. } if *r_out == 0.0 => {
                    Some((t[2].node, t[3].node, *v_out))
                }
                _ => None,
            };
            if let Some((a, b, v)) = link {
                if !sets.link(a, b, v) {
                    return Err(PdnError::InvalidInput {
                        field: format!("devices[{d}]"),
                        reason: "ideal sources or drops form a loop with contradicting voltages"
                            .into(),
                    });
                }
                ideal[d] = Some((a, b));
            }
        }
        let roots: Vec<(usize, f64)> = (0..self.n).map(|i| sets.find(i)).collect();

        // Regulator inputs by fixed-point iteration.
        check(stop)?;
        let prep = self.prepare(problem, &roots);
        check(stop)?;
        let mut reg_in = vec![0.0; problem.devices.len()];
        let mut x_prev: Option<Vec<f64>> = None;
        let mut outer = 0;
        let mut last_change = f64::INFINITY;
        loop {
            let sol =
                self.solve_prepared(problem, &roots, &prep, &reg_in, x_prev.as_deref(), stop)?;
            let currents = self.device_currents(problem, &sol, &mut clusters, &ideal, &reg_in);
            let mut change: f64 = 0.0;
            // the change is measured against the circuit's currents too: an unloaded regulator's own current is
            // rounding noise and cannot settle relative to itself
            let mut scale: f64 = currents.iter().fold(0.0, |m, c| m.max(c.abs()));
            let mut next = reg_in.clone();
            for (d, dev) in problem.devices.iter().enumerate() {
                if let DeviceKind::Regulator { input, .. } = &dev.kind {
                    let t = &self.dev_nodes[d];
                    let i_out = currents[d];
                    let v_out = sol.diff(t[2].node, t[3].node);
                    let v_in = sol.diff(t[0].node, t[1].node);
                    // `in_pos` is the positive input: a regulator on a negative rail takes its input with
                    // `in_pos` on ground and `in_neg` on the negative rail. A collapsed or reversed input cannot
                    // supply the output
                    if v_in < NET_TIE_V {
                        return Err(PdnError::InvalidInput {
                            field: format!("devices[{d}]"),
                            reason: format!(
                                "regulator {} sees {v_in:.4} V at its input (in_pos − in_neg): the input rail cannot \
                                 supply it; on a negative rail put in_pos on ground and in_neg on the negative rail",
                                dev.id.0
                            ),
                        });
                    }
                    next[d] = match input {
                        // linear: the output current passes through, plus the quiescent current, whatever the
                        // output's polarity
                        RegulatorInput::Bias(iq) => i_out.abs() + iq,
                        RegulatorInput::Efficiency(e) => v_out * i_out / (e * v_in),
                    };
                    change = change.max((next[d] - reg_in[d]).abs());
                    scale = scale.max(next[d].abs());
                }
            }
            reg_in = next;
            outer += 1;
            // converged, or the change has stopped shrinking at the noise level of the linear solve
            let done = change <= OUTER_TOL * scale.max(1e-15)
                || (outer >= 3 && change > 0.5 * last_change && change <= OUTER_NOISE * scale);
            last_change = change;
            x_prev = Some(sol.x.clone());
            if done {
                let sol = if outer > 1 {
                    self.solve_prepared(problem, &roots, &prep, &reg_in, Some(&sol.x), stop)?
                } else {
                    sol
                };
                check(stop)?;
                let result = self.results(problem, &sol, stop)?;
                // a cancel that came while the result was put together still ends in Cancelled
                check(stop)?;
                return Ok(result);
            }
            if outer >= MAX_OUTER {
                return Err(PdnError::NotConverged {
                    iterations: outer,
                    residual: change / scale.max(1e-300),
                });
            }
        }
    }

    /// Element conductance matrices of a layer mesh (3×3 per triangle).
    fn element(lm: &LayerMesh, t: [usize; 3]) -> ([[f64; 3]; 3], f64) {
        let p = t.map(|k| lm.mesh.nodes[k]);
        let b = [p[1].y - p[2].y, p[2].y - p[0].y, p[0].y - p[1].y];
        let c = [p[2].x - p[1].x, p[0].x - p[2].x, p[1].x - p[0].x];
        let area = 0.5 * (b[0] * c[1] - b[1] * c[0]);
        let mut k = [[0.0; 3]; 3];
        if area > 0.0 {
            for i in 0..3 {
                for j in 0..3 {
                    k[i][j] = lm.sheet_g * (b[i] * b[j] + c[i] * c[j]) / (4.0 * area);
                }
            }
        }
        (k, area)
    }

    /// Assembles, reduces and factors the linear system once; regulator input currents only change its right-hand
    /// side between fixed-point steps (see [`Model::solve_prepared`]).
    fn prepare(&self, problem: &DcProblem, roots: &[(usize, f64)]) -> Prepared {
        // full-space injections b and conductance triplets on roots
        let mut b = vec![0.0; self.n];
        let mut stamps: Vec<(usize, usize, f64)> = Vec::new();
        for lm in &self.meshes {
            for t in &lm.mesh.triangles {
                let (k, _) = Self::element(lm, *t);
                let g = t.map(|x| lm.first + x);
                for i in 0..3 {
                    for j in 0..3 {
                        stamps.push((g[i], g[j], k[i][j]));
                    }
                }
            }
        }
        for l in &self.links {
            link(l.a, l.b, l.g, &mut stamps);
        }
        // `offsets`: device links whose ideal voltage the start potentials honour (u_a − u_b = v); `phys`: the load
        // currents, the scale that accuracy and current balance are judged against (not the Norton currents v / r)
        let mut offsets: Vec<(usize, usize, f64)> = Vec::new();
        let mut phys = vec![0.0; self.n];
        for (d, dev) in problem.devices.iter().enumerate() {
            let t = &self.dev_nodes[d];
            match &dev.kind {
                DeviceKind::VoltageSource { v, r_out, .. } if *r_out > 0.0 => {
                    let g = 1.0 / r_out;
                    link(t[0].node, t[1].node, g, &mut stamps);
                    b[t[0].node] += g * v;
                    b[t[1].node] -= g * v;
                    offsets.push((t[0].node, t[1].node, *v));
                }
                DeviceKind::CurrentSink { i, .. } => {
                    b[t[0].node] -= i;
                    b[t[1].node] += i;
                    phys[roots[t[0].node].0] -= i;
                    phys[roots[t[1].node].0] += i;
                }
                DeviceKind::Resistor { r, .. } => link(t[0].node, t[1].node, 1.0 / r, &mut stamps),
                DeviceKind::Series { r, v_drop, .. } if *r > 0.0 => {
                    let g = 1.0 / r;
                    link(t[0].node, t[1].node, g, &mut stamps);
                    b[t[0].node] += g * v_drop;
                    b[t[1].node] -= g * v_drop;
                    offsets.push((t[0].node, t[1].node, *v_drop));
                }
                DeviceKind::Regulator { v_out, r_out, .. } if *r_out > 0.0 => {
                    let g = 1.0 / r_out;
                    link(t[2].node, t[3].node, g, &mut stamps);
                    b[t[2].node] += g * v_out;
                    b[t[3].node] -= g * v_out;
                    offsets.push((t[2].node, t[3].node, *v_out));
                }
                _ => {}
            }
        }
        // Reduce: u_i = u_root + off_i. Row of root r collects the injections of all its members.
        let mut rb = vec![0.0; self.n];
        for (i, bi) in b.iter().enumerate() {
            rb[roots[i].0] += bi;
        }
        let mut rt: Vec<(usize, usize, f64)> = Vec::with_capacity(stamps.len());
        for &(i, j, v) in &stamps {
            rt.push((roots[i].0, roots[j].0, v));
        }
        // components of the reduced graph
        let mut comp = Sets((0..self.n).collect());
        for &(i, j, v) in &rt {
            if i != j && v != 0.0 {
                comp.union(i, j);
            }
        }
        // which components carry a device terminal; the reference of a component is the return terminal of a
        // source (or regulator output) where there is one: that terminal is 0 V
        let mut has_dev = vec![false; self.n];
        let mut ref_node: BTreeMap<usize, (usize, f64)> = BTreeMap::new();
        for (d, dev) in problem.devices.iter().enumerate() {
            for (k, tn) in self.dev_nodes[d].iter().enumerate() {
                let (r, o) = roots[tn.node];
                let c = comp.find(r);
                has_dev[c] = true;
                let is_return = matches!(
                    (&dev.kind, k),
                    (DeviceKind::VoltageSource { .. }, 1) | (DeviceKind::Regulator { .. }, 3)
                );
                if is_return {
                    ref_node.entry(c).or_insert((r, o));
                }
            }
        }
        // unknowns: roots in components with a device, minus one reference per component
        let mut index = vec![usize::MAX; self.n];
        let mut active = vec![false; self.n];
        let mut m = 0;
        for (i, &(r, _)) in roots.iter().enumerate() {
            if r != i {
                continue;
            }
            let c = comp.find(r);
            if !has_dev[c] {
                continue;
            }
            active[r] = true;
            let reference = ref_node.entry(c).or_insert((r, 0.0)).0;
            if reference != r {
                index[r] = m;
                m += 1;
            }
        }
        // Start from the ideal potentials (every copper region at the potential of the fixed node it touches first)
        // and solve for the deviation; its right-hand side is formed from potential differences, so the large
        // σt·V terms of ideal sources cancel exactly and small load currents keep their accuracy.
        let start = start_potentials(self.n, roots, &stamps, &offsets, &ref_node, &active);
        let u0: Vec<f64> = (0..self.n)
            .map(|i| start[roots[i].0] + roots[i].1)
            .collect();
        let mut r0 = rb.clone();
        for &(i, j, v) in &stamps {
            if i != j {
                // row i of A u0, written as Σ a_ij (u0_j − u0_i): rows of conductance stamps sum to zero
                r0[roots[i].0] -= v * (u0[j] - u0[i]);
            }
        }
        let mut t = Vec::with_capacity(rt.len());
        for &(i, j, v) in &rt {
            if index[i] != usize::MAX && index[j] != usize::MAX {
                t.push((index[i], index[j], v));
            }
        }
        drop(rt);
        let system = OrderedSystem::new(&Csr::from_triplets(m, t));
        let shift: Vec<f64> = (0..self.n)
            .map(|r| ref_node.get(&comp.find(r)).map_or(0.0, |x| x.1))
            .collect();
        Prepared {
            rb,
            r0,
            phys,
            comp,
            has_dev,
            index,
            active,
            m,
            system,
            start,
            shift,
        }
    }

    /// Solves the prepared system for the given regulator input currents, starting from the deviation `x0` of an
    /// earlier step when given.
    fn solve_prepared(
        &self,
        problem: &DcProblem,
        roots: &[(usize, f64)],
        prep: &Prepared,
        reg_in: &[f64],
        x0: Option<&[f64]>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Solution, PdnError> {
        // regulator inputs are injections: they change rb and r0 alike (u0 does not depend on them)
        let mut rb = prep.rb.clone();
        let mut r0 = prep.r0.clone();
        let mut phys = prep.phys.clone();
        for (d, dev) in problem.devices.iter().enumerate() {
            if let DeviceKind::Regulator { .. } = dev.kind {
                let t = &self.dev_nodes[d];
                for (k, sign) in [(0, -1.0), (1, 1.0)] {
                    let r = roots[t[k].node].0;
                    rb[r] += sign * reg_in[d];
                    r0[r] += sign * reg_in[d];
                    phys[r] += sign * reg_in[d];
                }
            }
        }
        // every component with a device must be balanced: its load currents (not the Norton currents v / r_out of
        // stiff sources, which cancel inside the component) sum to zero
        let mut comp = prep.comp.clone();
        let mut comp_sum: BTreeMap<usize, (f64, f64)> = BTreeMap::new();
        for (r, &v) in phys.iter().enumerate() {
            if v != 0.0 {
                let e = comp_sum.entry(comp.find(r)).or_insert((0.0, 0.0));
                e.0 += v;
                e.1 = e.1.max(v.abs());
            }
        }
        for (&c, &(sum, scale)) in &comp_sum {
            if sum.abs() > 1e-9 * scale.max(1e-15) && prep.has_dev[c] {
                return Err(self.unbalanced(problem, roots, &mut comp, c));
            }
        }
        let mut rhs = vec![0.0; prep.m];
        let mut load = vec![0.0; prep.m];
        for r in 0..self.n {
            if prep.index[r] != usize::MAX {
                rhs[prep.index[r]] = r0[r];
                load[prep.index[r]] = phys[r];
            }
        }
        // accuracy is judged against the currents that flow: the loads, or the deviation right-hand side where a
        // source drives copper or a resistor without a sink; never against the Norton currents v / r_out of stiff
        // sources, which cancel in the deviation system and would hide an error larger than the load
        let norm = |v: &[f64]| v.iter().map(|x| x * x).sum::<f64>().sqrt();
        let scale = norm(&rhs).max(norm(&load));
        let out = prep.system.solve(&rhs, x0, scale, TOL, MAX_ITER, stop);
        if out.cancelled {
            return Err(PdnError::Cancelled);
        }
        if !out.converged {
            return Err(PdnError::NotConverged {
                iterations: out.iterations,
                residual: out.residual,
            });
        }
        // current balance at every node against that scale, checked once more on the returned deviation
        let mut ax = vec![0.0; prep.m];
        prep.system.mul(&out.x, &mut ax);
        let imbalance = norm(&rhs.iter().zip(&ax).map(|(b, y)| b - y).collect::<Vec<_>>());
        if scale > 0.0 && imbalance > BALANCE_TOL * scale {
            return Err(PdnError::NotConverged {
                iterations: out.iterations,
                residual: imbalance / scale,
            });
        }
        // potentials, shifted so that each component's return terminal is at 0 V
        let mut u = vec![0.0; self.n];
        let mut base = vec![0.0; self.n];
        let mut dev = vec![0.0; self.n];
        let mut live = vec![false; self.n];
        for i in 0..self.n {
            let (r, o) = roots[i];
            if prep.active[r] {
                live[i] = true;
                if prep.index[r] != usize::MAX {
                    dev[i] = out.x[prep.index[r]];
                }
                base[i] = (prep.start[r] - prep.shift[r]) + o;
                u[i] = base[i] + dev[i];
            }
        }
        Ok(Solution {
            u,
            base,
            dev,
            live,
            residual: out.residual,
            x: out.x,
        })
    }

    fn unbalanced(
        &self,
        problem: &DcProblem,
        roots: &[(usize, f64)],
        comp: &mut Sets,
        c: usize,
    ) -> PdnError {
        // The culprit is a current-injecting device (sink or regulator input) whose two terminals sit in different
        // copper components, one of them the unbalanced one. Sinks are checked before regulator inputs.
        let mut culprits: Vec<(usize, usize, usize)> = Vec::new();
        for pass in 0..2 {
            for (d, dev) in problem.devices.iter().enumerate() {
                let pair = match (&dev.kind, pass) {
                    (DeviceKind::CurrentSink { .. }, 0) => (0, 1),
                    (DeviceKind::Regulator { .. }, 1) => (0, 1),
                    _ => continue,
                };
                let t = &self.dev_nodes[d];
                let (ca, cb) = (
                    comp.find(roots[t[pair.0].node].0),
                    comp.find(roots[t[pair.1].node].0),
                );
                if ca != cb && (ca == c || cb == c) {
                    culprits.push((d, pair.0, pair.1));
                }
            }
        }
        let Some(&(d, ka, kb)) = culprits.first() else {
            return PdnError::MissingData {
                what: "current injected into copper without a device that could carry it".into(),
            };
        };
        let dev = &problem.devices[d];
        let terms = dev.kind.terminals();
        // A terminal whose net has pads in another component means the net's copper is split.
        for k in [ka, kb] {
            let term: &DeviceTerminal = terms[k];
            let ni = net_index(problem, &term.net);
            let here = comp.find(roots[self.dev_nodes[d][k].node].0);
            let mut pins: Vec<PinRef> = Vec::new();
            let mut split = false;
            for (ti, t) in problem.nets[ni].terminals.iter().enumerate() {
                if let Some(first) = self.lead_node.get(&(ni, ti)) {
                    if comp.find(roots[*first].0) != here {
                        split = true;
                    }
                    if !pins.contains(&t.pin) {
                        pins.push(t.pin.clone());
                    }
                }
            }
            if split {
                return PdnError::Disconnected {
                    net: term.net.clone(),
                    pins,
                };
            }
        }
        PdnError::NoReturnPath {
            device: dev.id.clone(),
        }
    }

    /// Current of every device: out of `pos` (sources, regulator output) or into `pos` (sinks), from `a` to `b`.
    fn device_currents(
        &self,
        problem: &DcProblem,
        sol: &Solution,
        clusters: &mut Sets,
        ideal: &[Option<(usize, usize)>],
        reg_in: &[f64],
    ) -> Vec<f64> {
        let mut cur = vec![0.0; problem.devices.len()];
        // ideal devices as edges between the clusters of their two nodes (current delivered at `a`, taken at `b`)
        let mut edges: Vec<(usize, usize, usize)> = Vec::new();
        for (d, dev) in problem.devices.iter().enumerate() {
            let t = &self.dev_nodes[d];
            cur[d] = match &dev.kind {
                DeviceKind::VoltageSource { v, r_out, .. } if *r_out > 0.0 => {
                    sol.short_of(*v, t[0].node, t[1].node) / r_out
                }
                DeviceKind::CurrentSink { i, .. } => *i,
                DeviceKind::Resistor { r, .. } => sol.diff(t[0].node, t[1].node) / r,
                DeviceKind::Series { r, v_drop, .. } if *r > 0.0 => {
                    -sol.short_of(*v_drop, t[0].node, t[1].node) / r
                }
                DeviceKind::Regulator { v_out, r_out, .. } if *r_out > 0.0 => {
                    sol.short_of(*v_out, t[2].node, t[3].node) / r_out
                }
                _ => 0.0,
            };
            if let Some((a, b)) = ideal[d] {
                edges.push((d, clusters.find(a), clusters.find(b)));
            }
        }
        if edges.is_empty() {
            return cur;
        }
        // net current leaving each cluster an ideal device touches, through copper, links and known devices
        let mut out: BTreeMap<usize, f64> = edges
            .iter()
            .flat_map(|&(_, a, b)| [(a, 0.0), (b, 0.0)])
            .collect();
        let flow = |i: usize, j: usize, g: f64, out: &mut BTreeMap<usize, f64>, cl: &mut Sets| {
            let (ci, cj) = (cl.find(i), cl.find(j));
            if ci == cj {
                return;
            }
            let f = g * sol.diff(i, j);
            if let Some(x) = out.get_mut(&ci) {
                *x += f;
            }
            if let Some(x) = out.get_mut(&cj) {
                *x -= f;
            }
        };
        for lm in &self.meshes {
            for tri in &lm.mesh.triangles {
                let (k, _) = Self::element(lm, *tri);
                let g = tri.map(|x| lm.first + x);
                for i in 0..3 {
                    for j in (i + 1)..3 {
                        flow(g[i], g[j], -k[i][j], &mut out, clusters);
                    }
                }
            }
        }
        for l in &self.links {
            flow(l.a, l.b, l.g, &mut out, clusters);
        }
        // subtract currents of known devices delivered into those clusters
        for (d, dev) in problem.devices.iter().enumerate() {
            if ideal[d].is_some() {
                continue;
            }
            let t = &self.dev_nodes[d];
            let into: Vec<(usize, f64)> = match &dev.kind {
                DeviceKind::VoltageSource { .. } => vec![(t[0].node, cur[d]), (t[1].node, -cur[d])],
                DeviceKind::CurrentSink { .. }
                | DeviceKind::Resistor { .. }
                | DeviceKind::Series { .. } => {
                    vec![(t[0].node, -cur[d]), (t[1].node, cur[d])]
                }
                DeviceKind::Regulator { .. } => vec![(t[2].node, cur[d]), (t[3].node, -cur[d])],
            };
            for (node, i) in into {
                if let Some(x) = out.get_mut(&clusters.find(node)) {
                    *x -= i;
                }
            }
        }
        for (d, dev) in problem.devices.iter().enumerate() {
            if let DeviceKind::Regulator { .. } = dev.kind {
                // the regulator input is a sink of the current input estimate
                let t = &self.dev_nodes[d];
                for (node, i) in [(t[0].node, -reg_in[d]), (t[1].node, reg_in[d])] {
                    if let Some(x) = out.get_mut(&clusters.find(node)) {
                        *x -= i;
                    }
                }
            }
        }
        // Kirchhoff over the clusters with the ideal devices as edges: Σ_{a in c} i_d − Σ_{b in c} i_d = out_c. A tree
        // of ideal devices has one solution; parallel ideal devices (a loop) share by the least-squares solution,
        // which, like the rest, does not depend on the device order
        for (d, i) in ideal_flows(&edges, &out) {
            cur[d] = i;
        }
        cur
    }

    /// How each net is judged, decided by the circuit and never by the order or the ids of the devices. A net can
    /// hold two judgements, `[output, return]`, and is checked against the stricter of them:
    /// 1. output: a net on the output side (`pos`, `out_pos`) of a source or regulator of at least 1 mV: nominal `v`
    ///    (`v_out`) measured from that device's own return pin;
    /// 2. return: a net on the return side (`neg`, `out_neg`) of one: 0 V, judged against the lowest |voltage| of
    ///    the devices that return into it and measured from their return pins;
    /// 3. a net with neither takes, through series parts and ties below 1 mV, the judgements of the nets around it,
    ///    less `v_drop` (and back); over all paths the lowest |nominal| (an output) or the lowest basis (a return)
    ///    wins, found in rounds until nothing changes.
    ///
    /// Where several devices qualify (several feed one net, or several of the lowest voltage return into it), all of
    /// them are kept as references, each with its own polarity, and the drop is the worst over them. Each reference
    /// carries the voltage its device actually delivers at its own pins, so a drop is the copper's and the series
    /// parts', not the sources' `r_out`.
    fn judgements(
        &self,
        problem: &DcProblem,
        sol: &Solution,
        stop: &dyn Fn() -> bool,
    ) -> Result<Judged, PdnError> {
        #[cfg(test)]
        let _judging = Judging::start();
        let mut nom: Vec<[Option<Nominal>; 2]> = vec![[None, None]; problem.nets.len()];
        let net = |t: &DeviceTerminal| net_index(problem, &t.net);
        // (a net, b net, v_drop) with b = a − v_drop: series parts and sources or regulator outputs below NET_TIE_V
        let mut ties: Vec<(usize, usize, f64)> = Vec::new();
        // resistance of each tie (0 for an ideal part)
        let mut tie_r: Vec<f64> = Vec::new();
        // sources and regulator outputs of at least NET_TIE_V: (output net, return net, output seed, return seed)
        let mut feeds: Vec<(usize, usize, Nominal, Nominal)> = Vec::new();
        for (d, dev) in problem.devices.iter().enumerate() {
            let t = &self.dev_nodes[d];
            match &dev.kind {
                DeviceKind::Series { v_drop, r, a, b } => {
                    ties.push((net(a), net(b), *v_drop));
                    tie_r.push(*r);
                    continue;
                }
                DeviceKind::VoltageSource { .. } | DeviceKind::Regulator { .. } => {}
                _ => continue,
            }
            let (hi, lo, v_ideal, k) = match &dev.kind {
                DeviceKind::VoltageSource { v, pos, neg, .. } => (net(pos), net(neg), *v, 1),
                DeviceKind::Regulator {
                    v_out,
                    out_pos,
                    out_neg,
                    ..
                } => (net(out_pos), net(out_neg), *v_out, 3),
                _ => continue,
            };
            if v_ideal.abs() < NET_TIE_V {
                // a net tie or current probe fixes a potential but feeds nothing: a series part with v_drop = v
                ties.push((hi, lo, v_ideal));
                tie_r.push(0.0);
                continue;
            }
            let delivered = sol.diff(t[k - 1].node, t[k].node);
            let node = t[k].node;
            let out = Nominal {
                volts: v_ideal,
                refs: vec![Ref {
                    node,
                    ideal: v_ideal,
                    at: delivered,
                    basis: v_ideal.abs(),
                    dev: d,
                    k,
                }],
            };
            let ret = Nominal {
                volts: 0.0,
                refs: vec![Ref {
                    node,
                    ideal: 0.0,
                    at: 0.0,
                    basis: v_ideal.abs(),
                    dev: d,
                    k,
                }],
            };
            feeds.push((hi, lo, out, ret));
        }
        let n_nets = problem.nets.len();
        // a net on either output pin of a source or regulator has a role of its own
        let mut own_output = vec![false; n_nets];
        let mut own_role = vec![false; n_nets];
        for (hi, lo, _, _) in &feeds {
            own_output[*hi] = true;
            own_role[*hi] = true;
            own_role[*lo] = true;
        }
        // consumers: (one net, other net) of every load, resistor and regulator input, both ways
        let mut consumers: Vec<(usize, usize)> = Vec::new();
        for dev in &problem.devices {
            let pair = match &dev.kind {
                DeviceKind::CurrentSink { pos, neg, .. } => (net(pos), net(neg)),
                DeviceKind::Resistor { a, b, .. } => (net(a), net(b)),
                DeviceKind::Regulator { in_pos, in_neg, .. } => (net(in_pos), net(in_neg)),
                _ => continue,
            };
            consumers.push(pair);
            consumers.push((pair.1, pair.0));
        }
        // one search per source or regulator output, along series parts and ties, by the fewest parts: a net keeps
        // what reaches it first (all paths of that length), so a loop of parts adds nothing
        let search = |start: usize, seed: &Nominal, role: usize, enter: &dyn Fn(usize) -> bool| {
            let mut found: Vec<Vec<Ref>> = vec![Vec::new(); n_nets];
            let mut seen = vec![false; n_nets];
            // nets with more different references than MAX_REFS, or reached from one: not judged (only without a
            // drop limit; with one the solve is rejected)
            let mut tainted = vec![false; n_nets];
            seen[start] = true;
            found[start] = seed.refs.clone();
            let mut front = vec![start];
            while !front.is_empty() {
                check(stop)?;
                let mut next: BTreeMap<usize, Vec<Ref>> = BTreeMap::new();
                let mut taint_next: Vec<usize> = Vec::new();
                for &at in &front {
                    for &(a, b, v) in &ties {
                        // b = a − v_drop
                        for (from, to, sign) in [(a, b, -1.0), (b, a, 1.0)] {
                            if from != at || seen[to] || !enter(to) {
                                continue;
                            }
                            let slot = next.entry(to).or_default();
                            // a net left unjudged hands no references on: the nets behind it are unjudged too
                            if tainted[at] {
                                taint_next.push(to);
                                continue;
                            }
                            for r in &found[at] {
                                // a sum of drops that cancels the supply's voltage is 0, whatever the rounding
                                let ideal = r.ideal + sign * v;
                                let ideal = if ideal.abs() < ZERO_V { 0.0 } else { ideal };
                                let moved = Ref {
                                    ideal,
                                    at: r.at + sign * v,
                                    // an output behind a part is a rail of its own nominal, however small (|nominal|
                                    // 0 has no basis and is named); a return keeps its source's voltage
                                    basis: if role == 0 { ideal.abs() } else { r.basis },
                                    ..*r
                                };
                                if !slot.iter().any(|x| x.same(&moved)) {
                                    if slot.len() == MAX_REFS {
                                        if problem.limits.max_drop_fraction.is_some() {
                                            return Err(PdnError::TooManyReferences {
                                                net: problem.nets[to].net.clone(),
                                                count: MAX_REFS + 1,
                                            });
                                        }
                                        taint_next.push(to);
                                        continue;
                                    }
                                    slot.push(moved);
                                }
                            }
                        }
                    }
                }
                front = next.keys().copied().collect();
                for (to, refs) in next {
                    seen[to] = true;
                    found[to] = refs;
                }
                for to in taint_next {
                    tainted[to] = true;
                }
            }
            Ok((found, tainted))
        };
        // nets joined by series parts and ties, and the fewest parts from `start` to each, not entering `blocked`
        let mut adjacent: Vec<Vec<usize>> = vec![Vec::new(); n_nets];
        for &(a, b, _) in &ties {
            if a != b {
                adjacent[a].push(b);
                adjacent[b].push(a);
            }
        }
        // every net on some simple path of parts from `start` to one of `targets` through nets not `blocked`: the
        // nets of the blocks (biconnected pieces) on the way from `start` to each target in the block tree
        let on_paths = |start: usize, targets: &[bool], blocked: &dyn Fn(usize) -> bool| {
            let free = |k: usize| k == start || !blocked(k);
            let pieces = biconnected_blocks(&adjacent, start, &free);
            // block tree: nets 0..n_nets, blocks after them
            let mut tree: Vec<Vec<usize>> = vec![Vec::new(); n_nets + pieces.len()];
            for (bi, piece) in pieces.iter().enumerate() {
                for &k in piece {
                    tree[k].push(n_nets + bi);
                    tree[n_nets + bi].push(k);
                }
            }
            let mut parent = vec![usize::MAX; tree.len()];
            parent[start] = start;
            let mut queue = std::collections::VecDeque::from([start]);
            while let Some(at) = queue.pop_front() {
                for &to in &tree[at] {
                    if parent[to] == usize::MAX {
                        parent[to] = at;
                        queue.push_back(to);
                    }
                }
            }
            let mut on = vec![false; n_nets];
            for t in (0..n_nets).filter(|&t| targets[t] && parent[t] != usize::MAX) {
                check(stop)?;
                let mut way = vec![t];
                let mut at = t;
                while at != start {
                    at = parent[at];
                    if at >= n_nets {
                        way.extend(pieces[at - n_nets].iter().copied());
                    }
                }
                way.sort_unstable();
                way.dedup();
                // of those, the nets that carry a share of the current worth naming: 1 A from the target to the start
                // through the parts alone (each net one node), and a net counts if at least SHARE passes it
                let at_of = |k: usize| way.binary_search(&k).ok();
                let m = way.len();
                let mut lap = vec![vec![0.0; m]; m];
                for (e, &(a, b, _)) in ties.iter().enumerate() {
                    let (Some(i), Some(j)) = (at_of(a), at_of(b)) else {
                        continue;
                    };
                    if i == j || (blocked(a) && a != start) || (blocked(b) && b != start) {
                        continue;
                    }
                    let g = 1.0 / tie_r[e].max(IDEAL_PART_R);
                    lap[i][i] += g;
                    lap[j][j] += g;
                    lap[i][j] -= g;
                    lap[j][i] -= g;
                }
                let s0 = at_of(start).expect("on its own way");
                let ti = at_of(t).expect("on its own way");
                // the start held at 0 V
                for (i, row) in lap.iter_mut().enumerate() {
                    row[s0] = 0.0;
                    if i == s0 {
                        row.iter_mut().for_each(|x| *x = 0.0);
                        row[s0] = 1.0;
                    }
                }
                let mut rhs = vec![0.0; m];
                if ti != s0 {
                    rhs[ti] = 1.0;
                }
                let u = dense_solve(lap, rhs);
                let mut through = vec![0.0; m];
                for (e, &(a, b, _)) in ties.iter().enumerate() {
                    let (Some(i), Some(j)) = (at_of(a), at_of(b)) else {
                        continue;
                    };
                    if i == j || (blocked(a) && a != start) || (blocked(b) && b != start) {
                        continue;
                    }
                    let flow = ((u[i] - u[j]) / tie_r[e].max(IDEAL_PART_R)).abs();
                    through[i] += flow / 2.0;
                    through[j] += flow / 2.0;
                }
                for (i, &k) in way.iter().enumerate() {
                    if i == s0 || i == ti || through[i] >= SHARE {
                        on[k] = true;
                    }
                }
            }
            Ok(on)
        };
        // fewest parts from `start` to every net, not entering `blocked` (usize::MAX where none)
        let hops = |start: usize, blocked: &dyn Fn(usize) -> bool| {
            let mut d = vec![usize::MAX; n_nets];
            d[start] = 0;
            let mut queue = std::collections::VecDeque::from([start]);
            while let Some(at) = queue.pop_front() {
                for &to in &adjacent[at] {
                    if d[to] == usize::MAX && !blocked(to) {
                        d[to] = d[at] + 1;
                        queue.push_back(to);
                    }
                }
            }
            d
        };
        // a role crosses into a net with a role of its own only on the way of this supply's current (a net that
        // carries at least SHARE of it, estimated through the parts alone): a return on any path of parts from its
        // return net to a net where a consumer of this supply ends (an analog ground behind a ferrite, a power
        // ground behind that, also beside a shorter direct path), an output on any path from its output net to a
        // net where such a consumer starts (48 V behind a fuse that another supply stands on); an output never into
        // or through another output (two supplies joined by a diode). A consumer of this supply is a load, resistor
        // or regulator input with one end reached from the supply's output and the other from its return through
        // parts, whatever roles the nets on the way have, turned so that it runs from the output side to the return
        // side: the end nearer the output in parts is its start.
        let mut unjudged = vec![false; n_nets];
        for (hi, lo, out, ret) in &feeds {
            check(stop)?;
            let d_out = hops(*hi, &|k| own_output[k]);
            let d_ret = hops(*lo, &|_| false);
            let far = |d: usize| if d == usize::MAX { usize::MAX / 4 } else { d };
            let mut ends_out = vec![false; n_nets];
            let mut ends_ret = vec![false; n_nets];
            for &(x, y) in &consumers {
                if d_out[x] != usize::MAX
                    && d_ret[y] != usize::MAX
                    && far(d_out[x]) + far(d_ret[y]) < far(d_out[y]) + far(d_ret[x])
                {
                    ends_out[x] = true;
                    ends_ret[y] = true;
                }
            }
            let way_out = on_paths(*hi, &ends_out, &|k| own_output[k])?;
            let way_ret = on_paths(*lo, &ends_ret, &|_| false)?;
            let (out_reach, out_tainted) = search(*hi, out, 0, &|to| {
                !own_output[to] && (!own_role[to] || way_out[to])
            })?;
            let (ret_reach, ret_tainted) = search(*lo, ret, 1, &|to| !own_role[to] || way_ret[to])?;
            for (u, (a, b)) in unjudged
                .iter_mut()
                .zip(out_tainted.iter().zip(&ret_tainted))
            {
                *u |= *a || *b;
            }
            for (ni, refs) in out_reach.into_iter().enumerate() {
                if !refs.is_empty() {
                    merge_judgement(
                        &mut nom[ni][0],
                        Nominal {
                            volts: refs[0].ideal,
                            refs,
                        },
                        0,
                    );
                }
            }
            for (ni, refs) in ret_reach.into_iter().enumerate() {
                if !refs.is_empty() {
                    merge_judgement(
                        &mut nom[ni][1],
                        Nominal {
                            volts: refs[0].ideal,
                            refs,
                        },
                        1,
                    );
                }
            }
        }
        for (n, u) in nom.iter_mut().zip(&unjudged) {
            if *u {
                *n = [None, None];
            }
        }
        Ok((nom, unjudged))
    }

    fn results(
        &self,
        problem: &DcProblem,
        sol: &Solution,
        stop: &dyn Fn() -> bool,
    ) -> Result<DcResult, PdnError> {
        let u = &sol.u;
        let mut assumptions = self.assumptions.clone();
        let mut fields = Vec::new();
        let mut rail_power: BTreeMap<usize, f64> = BTreeMap::new();
        let mut density_worst: Vec<(f64, Location)> = Vec::new();
        for lm in &self.meshes {
            check(stop)?;
            let net = &problem.nets[lm.net].net;
            let t_m = problem.layers[lm.layer.0 as usize].thickness_m;
            let mut map = vec![u32::MAX; lm.mesh.nodes.len()];
            let mut nodes = Vec::new();
            let mut voltage = Vec::new();
            let mut triangles = Vec::new();
            let mut current_density = Vec::new();
            let mut dropped = 0usize;
            let mut worst = (0.0f64, Point::new(0.0, 0.0));
            for tri in &lm.mesh.triangles {
                let g = tri.map(|x| lm.first + x);
                if !g.iter().all(|&i| sol.live[i]) {
                    dropped += 1;
                    continue;
                }
                let (k, area) = Self::element(lm, *tri);
                let p = tri.map(|x| lm.mesh.nodes[x]);
                // gradient of the linear potential: grad u = Σ u_i (b_i, c_i) / (2A)
                let b = [p[1].y - p[2].y, p[2].y - p[0].y, p[0].y - p[1].y];
                let c = [p[2].x - p[1].x, p[0].x - p[2].x, p[1].x - p[0].x];
                let (mut gx, mut gy) = (0.0, 0.0);
                for i in 0..3 {
                    // Σ b_i = Σ c_i = 0: use differences to the first corner
                    let du = sol.diff(g[i], g[0]);
                    gx += du * b[i] / (2.0 * area);
                    gy += du * c[i] / (2.0 * area);
                }
                let sigma = lm.sheet_g / t_m;
                let j = [-sigma * gx, -sigma * gy];
                let mag = (j[0] * j[0] + j[1] * j[1]).sqrt();
                if mag > worst.0 {
                    worst = (
                        mag,
                        Point::new(
                            (p[0].x + p[1].x + p[2].x) / 3.0,
                            (p[0].y + p[1].y + p[2].y) / 3.0,
                        ),
                    );
                }
                let mut e = 0.0;
                for i in 0..3 {
                    for jj in 0..3 {
                        e += sol.diff(g[i], g[0]) * k[i][jj] * sol.diff(g[jj], g[0]);
                    }
                }
                *rail_power.entry(lm.net).or_insert(0.0) += e;
                let mut out = [0u32; 3];
                for (o, &x) in out.iter_mut().zip(tri.iter()) {
                    if map[x] == u32::MAX {
                        map[x] = u32::try_from(nodes.len()).unwrap_or(u32::MAX);
                        nodes.push(lm.mesh.nodes[x]);
                        voltage.push(u[lm.first + x]);
                    }
                    *o = map[x];
                }
                triangles.push(out);
                current_density.push(j);
            }
            if dropped > 0 {
                assumptions.push(Assumption::new(
                    Assumption::ISLAND_WITHOUT_TERMINAL,
                    format!(
                        "net {} layer {}: {dropped} mesh triangles on copper with no device connected were left out",
                        net.0, lm.layer.0
                    ),
                ));
            }
            density_worst.push((
                worst.0,
                Location {
                    net: net.clone(),
                    layer: lm.layer,
                    at: worst.1,
                },
            ));
            fields.push(LayerField {
                net: net.clone(),
                layer: lm.layer,
                nodes,
                triangles,
                voltage,
                current_density,
            });
        }
        // barrels
        let mut barrels = Vec::new();
        let mut barrel_worst: Vec<(f64, Location)> = Vec::new();
        for (&(ni, bi), touched) in &self.barrel_nodes {
            let b = &problem.nets[ni].barrels[bi];
            let mut current: f64 = 0.0;
            for l in self.links.iter().filter(|l| l.barrel == Some((ni, bi))) {
                current = current.max((l.g * sol.diff(l.a, l.b)).abs());
                *rail_power.entry(ni).or_insert(0.0) += l.g * sol.diff(l.a, l.b).powi(2);
            }
            let drop = match (touched.first(), touched.last()) {
                (Some(f), Some(l)) => sol.diff(f.1, l.1),
                _ => 0.0,
            };
            barrels.push(BarrelResult {
                id: b.id.clone(),
                net: problem.nets[ni].net.clone(),
                current,
                voltage_drop: drop,
            });
            barrel_worst.push((
                current,
                Location {
                    net: problem.nets[ni].net.clone(),
                    layer: b.from,
                    at: b.at,
                },
            ));
        }
        // pins: current from each pad into the copper outside it
        let mut pad_of = vec![usize::MAX; self.n];
        let pad_keys: Vec<(usize, usize)> = self.pad_nodes.keys().copied().collect();
        for (pi, key) in pad_keys.iter().enumerate() {
            for &k in &self.pad_nodes[key] {
                if pad_of[k] == usize::MAX {
                    pad_of[k] = pi;
                }
            }
        }
        // a barrel ring is one node with the pad it touches: the barrel's current enters that pad wherever on the
        // ring its segment starts. Where a ring touches several pads they are one node and the split between them
        // is not defined; the ring then counts to the first of them by pin name and an assumption says so
        let pin_name = |pi: usize| {
            let (ni, ti) = pad_keys[pi];
            let t = &problem.nets[ni].terminals[ti];
            (t.pin.component.clone(), t.pin.pin.clone(), t.pad_id.clone())
        };
        for ((ni, bi), ring) in &self.rings {
            let mut on: Vec<usize> = ring
                .iter()
                .map(|&k| pad_of[k])
                .filter(|&p| p != usize::MAX)
                .collect();
            on.sort_by_key(|&p| pin_name(p));
            on.dedup();
            let Some(&owner) = on.first() else { continue };
            for &k in ring {
                pad_of[k] = owner;
            }
            if on.len() > 1 {
                let names: Vec<String> = on
                    .iter()
                    .map(|&p| {
                        let (c, q, _) = pin_name(p);
                        format!("{c}.{q}")
                    })
                    .collect();
                assumptions.push(Assumption::new(
                    Assumption::SHARED_VIA_RING,
                    format!(
                        "pads {} share the ring of via {}: its current is reported on {}",
                        names.join(", "),
                        problem.nets[*ni].barrels[*bi].id,
                        names[0]
                    ),
                ));
            }
        }
        let mut pad_out = vec![0.0; pad_keys.len()];
        let mut add_flow = |i: usize, j: usize, g: f64| {
            let (pi, pj) = (pad_of[i], pad_of[j]);
            if pi == pj {
                return;
            }
            let f = g * sol.diff(i, j);
            if pi != usize::MAX {
                pad_out[pi] += f;
            }
            if pj != usize::MAX {
                pad_out[pj] -= f;
            }
        };
        for lm in &self.meshes {
            for tri in &lm.mesh.triangles {
                let (k, _) = Self::element(lm, *tri);
                let g = tri.map(|x| lm.first + x);
                for i in 0..3 {
                    for j in (i + 1)..3 {
                        add_flow(g[i], g[j], -k[i][j]);
                    }
                }
            }
        }
        for l in &self.links {
            add_flow(l.a, l.b, l.g);
        }
        let mut pins = Vec::new();
        let mut dead_pads = Vec::new();
        for (pi, (&(ni, ti), nodes)) in self.pad_nodes.iter().enumerate() {
            let t = &problem.nets[ni].terminals[ti];
            let Some(&k0) = self.lead_node.get(&(ni, ti)).or(nodes.first()) else {
                continue;
            };
            if !sol.live[k0] {
                // copper joined to no device: no defined voltage, no part in rails or limits
                dead_pads.push(format!("{}.{} ({})", t.pin.component, t.pin.pin, t.pad_id));
                continue;
            }
            pins.push(PinResult {
                pin: t.pin.clone(),
                net: problem.nets[ni].net.clone(),
                voltage: u[k0],
                current: -pad_out[pi],
            });
        }
        if !dead_pads.is_empty() {
            assumptions.push(Assumption::new(
                Assumption::ISLAND_WITHOUT_TERMINAL,
                format!(
                    "pads {} lie on copper joined to no device; they have no voltage and are not checked",
                    dead_pads.join(", ")
                ),
            ));
        }
        // a net whose copper falls apart into pieces that each carry a device (ground cut under a regulator) is solved
        // as it is drawn, each piece on its own: never in silence
        let mut pieces = Sets((0..self.n).collect());
        for lm in &self.meshes {
            for tri in &lm.mesh.triangles {
                let g = tri.map(|x| lm.first + x);
                pieces.union(g[0], g[1]);
                pieces.union(g[0], g[2]);
            }
        }
        for l in &self.links {
            pieces.union(l.a, l.b);
        }
        for &(a, b) in &self.merges {
            pieces.union(a, b);
        }
        let mut split: BTreeMap<usize, std::collections::BTreeSet<usize>> = BTreeMap::new();
        for nodes in self
            .pad_nodes
            .iter()
            .filter_map(|(&(ni, _), v)| v.first().map(|&k| (ni, k)))
        {
            let (ni, k) = nodes;
            if sol.live[k] {
                split.entry(ni).or_default().insert(pieces.find(k));
            }
        }
        for (ni, roots) in split {
            if roots.len() > 1 {
                assumptions.push(Assumption::new(
                    Assumption::NET_SPLIT,
                    format!(
                        "net {}: its copper falls into {} separate pieces with devices; they are joined only through \
                         the devices, as drawn",
                        problem.nets[ni].net.0,
                        roots.len()
                    ),
                ));
            }
        }
        // rails
        let mut rails = Vec::new();
        let mut violations = Vec::new();
        check(stop)?;
        let (judged, unjudged) = self.judgements(problem, sol, stop)?;
        check(stop)?;
        for (ni, net) in problem.nets.iter().enumerate() {
            check(stop)?;
            if judged[ni].iter().all(Option::is_none) {
                let used = problem
                    .devices
                    .iter()
                    .any(|d| d.kind.terminals().iter().any(|t| t.net == net.net));
                if unjudged[ni] {
                    assumptions.push(Assumption::new(
                        Assumption::NET_NOT_A_RAIL,
                        format!(
                            "net {}: paths of series parts give it more than {MAX_REFS} different voltages of one supply \
                             to be judged against; its drop is not checked",
                            net.net.0
                        ),
                    ));
                } else if used {
                    assumptions.push(Assumption::new(
                        Assumption::NET_NOT_A_RAIL,
                        format!(
                            "net {}: no source or regulator of at least 1 mV fixes its voltage; its drop is not checked",
                            net.net.0
                        ),
                    ));
                }
                continue;
            }
            // each judgement's worst place: the largest fraction of a reference's basis (each reference of a return
            // has the basis of its own device), or for a judgement with no basis the largest drop
            struct Worst<'a> {
                role: usize,
                nom: &'a Nominal,
                frac: f64,
                drop: f64,
                basis: f64,
                at: Location,
            }
            let mut found: Vec<Worst> = Vec::new();
            for (role, nom) in judged[ni].iter().enumerate() {
                let Some(nom) = nom else { continue };
                let mut worst: Option<Worst> = None;
                for lm in self.meshes.iter().filter(|lm| lm.net == ni) {
                    for (k, pt) in lm.mesh.nodes.iter().enumerate() {
                        let g = lm.first + k;
                        if !lm.mesh.used[k] || !sol.live[g] {
                            continue;
                        }
                        for r in &nom.refs {
                            let d = ref_drop(role, r, sol.diff(g, r.node)).max(0.0);
                            let frac = if r.basis > 0.0 {
                                d / r.basis
                            } else {
                                f64::NEG_INFINITY
                            };
                            let better = worst.as_ref().is_none_or(|w| {
                                frac > w.frac
                                    || (frac == w.frac
                                        && (d > w.drop || (d == w.drop && r.basis < w.basis)))
                            });
                            if better {
                                worst = Some(Worst {
                                    role,
                                    nom,
                                    frac,
                                    drop: d,
                                    basis: r.basis.max(0.0),
                                    at: Location {
                                        net: net.net.clone(),
                                        layer: lm.layer,
                                        at: *pt,
                                    },
                                });
                            }
                        }
                    }
                }
                found.extend(worst);
            }
            // the stricter judgement: the larger fraction of its basis (an output first on equal terms); one with no
            // basis only when no other can be judged
            let mut pick: Option<usize> = None;
            for i in 0..found.len() {
                if pick.is_none_or(|p| found[i].frac > found[p].frac) {
                    pick = Some(i);
                }
            }
            let Some(pick) = pick else { continue };
            let Worst {
                role,
                nom,
                drop,
                basis,
                at: worst_at,
                ..
            } = found.swap_remove(pick);
            if let Some(limit) = problem.limits.max_drop_fraction {
                // never a silent pass: a rail without a voltage to judge against says so
                if basis <= 0.0 {
                    assumptions.push(Assumption::new(
                        Assumption::NET_NOT_A_RAIL,
                        format!(
                            "net {}: no voltage to judge its drop against; its drop is not checked",
                            net.net.0
                        ),
                    ));
                }
                if basis > 0.0 && drop / basis > limit {
                    violations.push(Violation {
                        kind: ViolationKind::VoltageDrop,
                        at: worst_at.clone(),
                        value: drop / basis,
                        limit,
                    });
                }
            }
            // the references of the deciding basis (several where devices of that voltage tie)
            let same_basis = |r: &&Ref| (r.basis - basis).abs() <= 1e-12 * basis.max(1e-300);
            rails.push(RailResult {
                net: net.net.clone(),
                nominal: nom.volts,
                worst_drop: drop,
                worst_at,
                copper_power: rail_power.get(&ni).copied().unwrap_or(0.0),
                limit_basis: basis,
                measured_from: nom
                    .refs
                    .iter()
                    .filter(same_basis)
                    .map(|r| RailReference {
                        device: problem.devices[r.dev].id.clone(),
                        terminal: (*problem.devices[r.dev].kind.terminals()[r.k]).clone(),
                        voltage: u[r.node],
                        target: r.at,
                        role: if role == 0 {
                            RailRole::Output
                        } else {
                            RailRole::Return
                        },
                    })
                    .collect(),
            });
        }
        if let Some(limit) = problem.limits.max_current_density {
            for (v, loc) in density_worst {
                if v > limit {
                    violations.push(Violation {
                        kind: ViolationKind::CurrentDensity,
                        at: loc,
                        value: v,
                        limit,
                    });
                }
            }
        }
        if let Some(limit) = problem.limits.max_barrel_current {
            for (v, loc) in barrel_worst {
                if v > limit {
                    violations.push(Violation {
                        kind: ViolationKind::BarrelCurrent,
                        at: loc,
                        value: v,
                        limit,
                    });
                }
            }
        }
        check(stop)?;
        Ok(DcResult {
            fields,
            pins,
            barrels,
            rails,
            violations,
            assumptions,
            residual: sol.residual,
        })
    }
}

/// Adds the conductance `g` between nodes `a` and `c` to the triplets.
fn link(a: usize, c: usize, g: f64, stamps: &mut Vec<(usize, usize, f64)>) {
    stamps.push((a, a, g));
    stamps.push((c, c, g));
    stamps.push((a, c, -g));
    stamps.push((c, a, -g));
}

/// Currents of ideal devices (`(device, cluster a, cluster b)`, current delivered into `a` and taken from `b`) such
/// that each cluster's demand `out` is met: the minimum-norm solution of the incidence system, i = Bᵀ φ with
/// B Bᵀ φ = out, one cluster held at φ = 0 in each connected group.
fn ideal_flows(edges: &[(usize, usize, usize)], out: &BTreeMap<usize, f64>) -> Vec<(usize, f64)> {
    let nodes: Vec<usize> = out.keys().copied().collect();
    let idx = |c: usize| nodes.binary_search(&c).expect("cluster of an edge");
    let n = nodes.len();
    let mut lap = vec![vec![0.0; n]; n];
    let mut groups = Sets((0..n).collect());
    for &(_, a, b) in edges {
        let (i, j) = (idx(a), idx(b));
        if i == j {
            continue;
        }
        lap[i][i] += 1.0;
        lap[j][j] += 1.0;
        lap[i][j] -= 1.0;
        lap[j][i] -= 1.0;
        groups.union(i, j);
    }
    let mut rhs: Vec<f64> = nodes.iter().map(|c| out[c]).collect();
    // hold the smallest cluster of each group at 0
    for i in 0..n {
        if groups.find(i) == i {
            for v in lap[i].iter_mut() {
                *v = 0.0;
            }
            for row in lap.iter_mut() {
                row[i] = 0.0;
            }
            lap[i][i] = 1.0;
            rhs[i] = 0.0;
        }
    }
    let phi = dense_solve(lap, rhs);
    edges
        .iter()
        .map(|&(d, a, b)| (d, phi[idx(a)] - phi[idx(b)]))
        .collect()
}

/// Gaussian elimination with partial pivoting for a small dense nonsingular system.
fn dense_solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Vec<f64> {
    let n = b.len();
    for col in 0..n {
        let piv = (col..n)
            .max_by(|&x, &y| a[x][col].abs().total_cmp(&a[y][col].abs()))
            .unwrap_or(col);
        a.swap(col, piv);
        b.swap(col, piv);
        let d = a[col][col];
        if d == 0.0 {
            continue;
        }
        for row in (col + 1)..n {
            let f = a[row][col] / d;
            if f != 0.0 {
                let (top, bottom) = a.split_at_mut(row);
                for (x, &p) in bottom[0][col..].iter_mut().zip(&top[col][col..]) {
                    *x -= f * p;
                }
                b[row] -= f * b[col];
            }
        }
    }
    let mut x = vec![0.0; n];
    for col in (0..n).rev() {
        let s: f64 = ((col + 1)..n).map(|k| a[col][k] * x[k]).sum();
        x[col] = if a[col][col] == 0.0 {
            0.0
        } else {
            (b[col] - s) / a[col][col]
        };
    }
    x
}

/// Nets of each block (biconnected piece, a single part counted as one) of the graph `adjacent` reachable from
/// `start` through nets that `free` allows; one net may be in several blocks (a cut net).
fn biconnected_blocks(
    adjacent: &[Vec<usize>],
    start: usize,
    free: &dyn Fn(usize) -> bool,
) -> Vec<Vec<usize>> {
    let n = adjacent.len();
    let mut depth = vec![usize::MAX; n];
    let mut low = vec![0usize; n];
    let mut blocks: Vec<Vec<usize>> = Vec::new();
    let mut edges: Vec<(usize, usize)> = Vec::new();
    // (net, parent, next neighbour index, the edge index to the parent skipped once for parallel parts)
    let mut stack: Vec<(usize, usize, usize, bool)> = vec![(start, usize::MAX, 0, false)];
    depth[start] = 0;
    low[start] = 0;
    while let Some(&mut (at, parent, ref mut next, ref mut skipped)) = stack.last_mut() {
        if *next < adjacent[at].len() {
            let to = adjacent[at][*next];
            *next += 1;
            if !free(to) {
                continue;
            }
            if to == parent && !*skipped {
                // the part we came by (a second part between the same nets is a cycle)
                *skipped = true;
                continue;
            }
            if depth[to] == usize::MAX {
                depth[to] = depth[at] + 1;
                low[to] = depth[to];
                edges.push((at, to));
                stack.push((to, at, 0, false));
            } else if depth[to] < depth[at] {
                low[at] = low[at].min(depth[to]);
                edges.push((at, to));
            }
        } else {
            stack.pop();
            if parent != usize::MAX {
                low[parent] = low[parent].min(low[at]);
                if low[at] >= depth[parent] {
                    let mut piece = Vec::new();
                    while let Some(e) = edges.pop() {
                        piece.push(e.0);
                        piece.push(e.1);
                        if e == (parent, at) {
                            break;
                        }
                    }
                    piece.sort_unstable();
                    piece.dedup();
                    blocks.push(piece);
                }
            }
        }
    }
    blocks
}

/// One way a net is judged (see `Model::judgements`): as an output (slot 0) or as a return net (slot 1).
#[derive(Clone)]
struct Nominal {
    /// nominal voltage of the net relative to its references (0 for a return net)
    volts: f64,
    /// return terminals the net is measured from, each with the voltage its drop is compared with
    refs: Vec<Ref>,
}

/// Drop at a place `rel` volts above reference `r`: for an output (`role` 0) the shortfall of the voltage the device
/// delivers, in its own polarity; for a return net the deviation either way from where the reference puts it.
fn ref_drop(role: usize, r: &Ref, rel: f64) -> f64 {
    if role == 0 && r.ideal != 0.0 {
        r.ideal.signum() * (r.at - rel)
    } else {
        (rel - r.at).abs()
    }
}

/// Merges `cand` into a judgement slot (`role` 0 output, 1 return). An output: the lower |nominal| wins, and on a
/// tie the references of both are kept, each with its own polarity. A return keeps every reference, each judged
/// against its own device's voltage. Returns whether the slot changed.
fn merge_judgement(slot: &mut Option<Nominal>, cand: Nominal, role: usize) -> bool {
    if role == 0 {
        // an output: each reference carries its own signed nominal (`ideal`), and only those of the lowest |nominal|
        // stay, chosen here at the net and never from a nominal carried along for all of them
        let low = slot
            .iter()
            .flat_map(|c| c.refs.iter())
            .chain(cand.refs.iter())
            .map(|r| r.basis)
            .min_by(f64::total_cmp)
            .unwrap_or(0.0);
        let keep = |r: &Ref| r.basis <= low * (1.0 + 1e-12);
        let mut refs: Vec<Ref> = slot
            .iter()
            .flat_map(|c| c.refs.iter().copied())
            .filter(|r| keep(r))
            .collect();
        let before = refs.len();
        let had = slot.as_ref().map_or(0, |c| c.refs.len());
        for r in cand.refs.iter().copied().filter(|r| keep(r)) {
            if !refs.iter().any(|x| x.same(&r)) {
                refs.push(r);
            }
        }
        // +v and −v tie on one net: the reported nominal is the higher one
        let volts = refs
            .iter()
            .map(|r| r.ideal)
            .max_by(f64::total_cmp)
            .unwrap_or(cand.volts);
        refs.sort_by(|x, y| {
            (x.dev, x.k)
                .cmp(&(y.dev, y.k))
                .then(x.at.total_cmp(&y.at))
                .then(x.ideal.total_cmp(&y.ideal))
                .then(x.basis.total_cmp(&y.basis))
        });
        let changed = slot.is_none()
            || refs.len() != had
            || before != had
            || slot.as_ref().is_some_and(|c| c.volts != volts);
        *slot = Some(Nominal { volts, refs });
        return changed;
    }
    let Some(cur) = slot else {
        *slot = Some(cand);
        return true;
    };
    let mut changed = false;
    for r in cand.refs {
        if !cur.refs.iter().any(|x| x.same(&r)) {
            cur.refs.push(r);
            changed = true;
        }
    }
    // a return reports the nominal nearest 0
    let take = cand.volts.abs() < cur.volts.abs()
        || (cand.volts.abs() == cur.volts.abs() && cand.volts > cur.volts);
    if take {
        cur.volts = cand.volts;
        changed = true;
    }
    cur.refs.sort_by(|x, y| {
        (x.dev, x.k)
            .cmp(&(y.dev, y.k))
            .then(x.at.total_cmp(&y.at))
            .then(x.ideal.total_cmp(&y.ideal))
            .then(x.basis.total_cmp(&y.basis))
    });
    changed
}

/// A return terminal a rail is measured from.
#[derive(Clone, Copy)]
struct Ref {
    /// global node of the terminal
    node: usize,
    /// ideal voltage of the rail above this terminal, with the sign of its own device (0 for a return net)
    ideal: f64,
    /// voltage the device actually delivers there (after `r_out`), less series `v_drop`s on the way
    at: f64,
    /// voltage a drop measured from here is compared with: |nominal| of an output, the device's |voltage| for a
    /// return
    basis: f64,
    /// device and terminal index
    dev: usize,
    k: usize,
}

impl Ref {
    /// The same terminal reached the same way (equal within rounding, so a loop of parts adds nothing).
    fn same(&self, o: &Ref) -> bool {
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-12 * a.abs().max(b.abs()).max(1e-3);
        self.node == o.node
            && self.dev == o.dev
            && self.k == o.k
            && close(self.at, o.at)
            && close(self.ideal, o.ideal)
            && close(self.basis, o.basis)
    }
}

impl Solution {
    /// `u[i] − u[j]` without the rounding of large equal potentials.
    fn diff(&self, i: usize, j: usize) -> f64 {
        (self.base[i] - self.base[j]) + (self.dev[i] - self.dev[j])
    }

    /// `v − (u_i − u_j)`, part by part: where the start potentials already hold the ideal `v` across a device, the
    /// shortfall comes from the deviation alone and keeps its accuracy when it is far below `v`.
    fn short_of(&self, v: f64, i: usize, j: usize) -> f64 {
        (v - (self.base[i] - self.base[j])) - (self.dev[i] - self.dev[j])
    }
}

/// The reduced linear system without regulator inputs, assembled and factored once per solve.
struct Prepared {
    /// reduced injections per root
    rb: Vec<f64>,
    /// reduced right-hand side of the deviation system per root
    r0: Vec<f64>,
    /// reduced load currents per root (current sinks; regulator inputs are added per step)
    phys: Vec<f64>,
    /// components of the reduced conductance graph
    comp: Sets,
    /// component holds a device terminal
    has_dev: Vec<bool>,
    /// unknown index of each root (`usize::MAX`: reference or inactive)
    index: Vec<usize>,
    /// root lies in a component with a device
    active: Vec<bool>,
    /// number of unknowns
    m: usize,
    /// reduced conductance matrix, reordered, with its preconditioner
    system: OrderedSystem,
    /// ideal start potential per root
    start: Vec<f64>,
    /// offset of the component's return terminal per root (subtracted so that terminal is 0 V)
    shift: Vec<f64>,
}

/// Solved potentials of all global nodes.
struct Solution {
    u: Vec<f64>,
    /// `u = base + dev`: `base` is piecewise constant (the ideal start potentials), `dev` the small solved deviation;
    /// differences are taken part by part so that equal large potentials cancel exactly
    base: Vec<f64>,
    dev: Vec<f64>,
    /// reduced solution (deviation), the start of the next fixed-point step
    x: Vec<f64>,
    /// node belongs to copper with a device (islands are false)
    live: Vec<bool>,
    residual: f64,
}
