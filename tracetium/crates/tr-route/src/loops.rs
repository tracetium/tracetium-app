//! Loop removal after a re-route (DESIGN.md §3.100).
//!
//! When a new route starts and ends on copper of its net that was connected before, the old
//! copper between the two points has become a loop. [`remove_loop`] finds that old path in the
//! board as it was BEFORE the commit and says what to take out – only when taking it out cannot
//! cut anything off: the old path must not pass a pad, a branch, locked copper or copper wider
//! than the new route.
//!
//! Pure and deterministic: it reads the world, returns ids to remove and the shortened pieces of
//! tracks the new route joins in the middle.

use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use crate::geom::{dist_point_seg, Coord, Pt, PtExt};
use crate::item::{Item, ItemId, LayerId, NetId, Shape};
use crate::world::World;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopSettings {
    /// A via on the old path goes with it (when nothing else uses it); off: a via keeps the loop.
    pub with_vias: bool,
    /// Dead-end copper left hanging at the two ends of the removed path goes too (a stub that
    /// ends in a via stays).
    pub antennas: bool,
}

impl Default for LoopSettings {
    fn default() -> Self {
        LoopSettings {
            with_vias: true,
            antennas: true,
        }
    }
}

/// Why a loop was left on the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// The old path passes a point where other copper of the net branches off.
    Branch(Pt),
    /// The old path passes a pad or other fixed copper of the net.
    Fixed(Pt),
    /// The old path holds copper wider than the new route.
    Wider(Pt),
    /// The old path passes a via (`with_vias` off, the via is locked, or other copper uses it).
    Via(Pt),
    /// The old path holds part of an arc (an arc goes whole or not at all).
    Arc(Pt),
}

/// The result: what to take out of the board the commit was computed on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LoopEdit {
    /// Old tracks, arc chords and vias to remove (ascending).
    pub removed: Vec<ItemId>,
    /// What stays of removed tracks the new route joins in the middle (ids 0).
    pub added: Vec<Item>,
    /// Removed as antennas (a subset of `removed`: items that went whole as a dead end).
    pub antennas: Vec<ItemId>,
    /// Dead ends removed (chains; a dead end can be the part of a cut track beyond the cut).
    pub dead_ends: usize,
    /// Length of the removed loop (board units), without antennas.
    pub length: f64,
    /// A loop was found and left alone.
    pub kept: Option<Kept>,
}

impl LoopEdit {
    pub fn is_empty(&self) -> bool {
        self.removed.is_empty()
    }
}

/// A graph edge: a track (or a part of one, or an arc chord) between two nodes.
#[derive(Clone, Debug)]
struct Edge {
    item: ItemId,
    a: Pt,
    b: Pt,
    na: usize,
    nb: usize,
    width: Coord,
    layer: LayerId,
    /// The edge is the whole item (not a part of a split track).
    whole: bool,
    /// The item is a chord of an imported arc: group id (the arc's origin object).
    arc: Option<u64>,
    /// A locked track: never removed, and it keeps a loop it is part of.
    locked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum NodeKind {
    /// A point where track ends meet.
    Joint,
    Via(ItemId),
    /// A pad or other locked copper.
    Fixed(ItemId),
}

struct Graph {
    kinds: Vec<NodeKind>,
    at: Vec<Pt>,
    edges: Vec<Edge>,
    /// Edge indices per node.
    adj: Vec<Vec<usize>>,
}

/// Disjoint sets over node candidates.
struct Dsu(Vec<usize>);

impl Dsu {
    fn find(&mut self, x: usize) -> usize {
        let mut r = x;
        while self.0[r] != r {
            r = self.0[r];
        }
        let mut c = x;
        while self.0[c] != r {
            let n = self.0[c];
            self.0[c] = r;
            c = n;
        }
        r
    }
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            // the lower index stays the root: deterministic node numbering
            let (lo, hi) = (a.min(b), a.max(b));
            self.0[hi] = lo;
        }
    }
}

/// A point of the new route on `layer` and what it is given to: extra attachment points of the
/// graph (the route's start and end).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anchor {
    pub at: Pt,
    pub layer: LayerId,
}

fn param(p: Pt, a: Pt, b: Pt) -> f64 {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let l2 = dx * dx + dy * dy;
    if l2 == 0.0 {
        return 0.0;
    }
    ((((p.x - a.x) as f64) * dx + ((p.y - a.y) as f64) * dy) / l2).clamp(0.0, 1.0)
}

fn build(world: &World, net: NetId, anchors: &[Anchor]) -> (Graph, Vec<Option<usize>>) {
    let um = (tr_model::units::UNITS_PER_NM * 1000) as f64;
    let items: Vec<&Item> = world.iter().filter(|it| it.net == net).collect();
    // tracks and arc chords are edges – also a LOCKED track (it keeps its own id on import; a
    // pad drawn as a capsule gets a fresh one): it must show up on the old path to keep the
    // loop; vias, pads and other fixed copper are nodes
    let is_edge = |it: &Item| match it.shape {
        Shape::Track { a, b, .. } => {
            !it.locked || (a != b && world.origin(it.id).is_none_or(|o| o.0 == it.id))
        }
        _ => false,
    };
    let tracks: Vec<&Item> = items.iter().copied().filter(|it| is_edge(it)).collect();
    let hubs: Vec<&Item> = items.iter().copied().filter(|it| !is_edge(it)).collect();
    // node candidates: hubs first, then both ends of every track, then the anchors
    let n_hub = hubs.len();
    let end = |i: usize, k: usize| n_hub + 2 * i + k;
    let n_ends = n_hub + 2 * tracks.len();
    let mut dsu = Dsu((0..n_ends + anchors.len()).collect());
    let seg = |it: &Item| match it.shape {
        Shape::Track { a, b, width, layer } => (a, b, width, layer),
        _ => unreachable!("edges are tracks"),
    };
    let on_hub = |h: &Item, p: Pt, layer: LayerId| {
        h.on_layer(layer) && h.core_dist_point(p) <= h.half_width() as f64
    };
    // ends on hubs, ends on ends
    for (i, t) in tracks.iter().enumerate() {
        let (a, b, w, layer) = seg(t);
        for (k, p) in [a, b].into_iter().enumerate() {
            for (h, hub) in hubs.iter().enumerate() {
                if on_hub(hub, p, layer) {
                    dsu.join(h, end(i, k));
                }
            }
            for (j, u) in tracks.iter().enumerate().skip(i + 1) {
                let (ua, ub, uw, ul) = seg(u);
                if ul != layer {
                    continue;
                }
                let tol = ((w.min(uw) / 2) as f64).max(um);
                for (m, q) in [ua, ub].into_iter().enumerate() {
                    if p.dist(q) <= tol {
                        dsu.join(end(i, k), end(j, m));
                    }
                }
            }
        }
    }
    // split points of every track: track ends (and anchors) inside its copper, away from its ends
    let mut splits: Vec<Vec<(f64, usize)>> = vec![Vec::new(); tracks.len()];
    let mut inside = |i: usize, p: Pt, layer: LayerId, who: usize, hw: Coord, dsu: &mut Dsu| {
        let (a, b, w, l) = seg(tracks[i]);
        if l != layer || a == b {
            return false;
        }
        if dist_point_seg(p, a, b) > (w / 2) as f64 {
            return false;
        }
        let tol = (((w / 2).min(hw.max(1))) as f64).max(um);
        if p.dist(a) <= tol {
            dsu.join(end(i, 0), who);
        } else if p.dist(b) <= tol {
            dsu.join(end(i, 1), who);
        } else {
            splits[i].push((param(p, a, b), who));
        }
        true
    };
    for (j, u) in tracks.iter().enumerate() {
        let (ua, ub, uw, ul) = seg(u);
        for (m, q) in [ua, ub].into_iter().enumerate() {
            for i in 0..tracks.len() {
                if i != j {
                    inside(i, q, ul, end(j, m), uw / 2, &mut dsu);
                }
            }
        }
    }
    // anchors: a hub that holds the point, else every track whose copper holds it
    let mut anchored = vec![false; anchors.len()];
    for (k, an) in anchors.iter().enumerate() {
        let who = n_ends + k;
        for (h, hub) in hubs.iter().enumerate() {
            if on_hub(hub, an.at, an.layer) {
                dsu.join(h, who);
                anchored[k] = true;
            }
        }
        for (i, t) in tracks.iter().enumerate() {
            let (_, _, w, _) = seg(t);
            if inside(i, an.at, an.layer, who, w / 2, &mut dsu) {
                anchored[k] = true;
            }
        }
    }
    // nodes = set roots, numbered in ascending root order
    let total = n_ends + anchors.len();
    let mut index: BTreeMap<usize, usize> = BTreeMap::new();
    for x in 0..total {
        let r = dsu.find(x);
        let n = index.len();
        index.entry(r).or_insert(n);
    }
    let node_of = |x: usize, dsu: &mut Dsu| index[&dsu.find(x)];
    let mut kinds = vec![NodeKind::Joint; index.len()];
    let mut at = vec![Pt::new(0, 0); index.len()];
    for (i, t) in tracks.iter().enumerate() {
        let (a, b, ..) = seg(t);
        at[node_of(end(i, 0), &mut dsu)] = a;
        at[node_of(end(i, 1), &mut dsu)] = b;
    }
    for (k, an) in anchors.iter().enumerate() {
        if anchored[k] {
            at[node_of(n_ends + k, &mut dsu)] = an.at;
        }
    }
    for (h, hub) in hubs.iter().enumerate() {
        let n = node_of(h, &mut dsu);
        // a via wins over a pad it sits in only when no fixed copper is in the set: fixed copper
        // never goes, so the stricter kind is kept
        let k = match hub.shape {
            Shape::Via { .. } if !hub.locked => NodeKind::Via(hub.id),
            _ => NodeKind::Fixed(hub.id),
        };
        if !matches!(kinds[n], NodeKind::Fixed(_)) {
            kinds[n] = k;
        }
        at[n] = hub.spine().0;
    }
    // edges: every track cut at its split points
    let mut edges = Vec::new();
    for (i, t) in tracks.iter().enumerate() {
        let (a, b, width, layer) = seg(t);
        let arc = world.origin(t.id).filter(|o| o.0 != t.id).map(|o| o.0);
        let mut cuts: Vec<(f64, usize)> = splits[i]
            .iter()
            .map(|&(f, who)| (f, node_of(who, &mut dsu)))
            .collect();
        cuts.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1)));
        cuts.dedup_by(|x, y| x.1 == y.1);
        let (n0, n1) = (node_of(end(i, 0), &mut dsu), node_of(end(i, 1), &mut dsu));
        let mut prev = (a, n0);
        let whole = cuts.is_empty();
        for (f, n) in cuts {
            let p = crate::geom::lerp(a, b, f);
            if n != prev.1 {
                edges.push(Edge {
                    item: t.id,
                    a: prev.0,
                    b: p,
                    na: prev.1,
                    nb: n,
                    width,
                    layer,
                    whole: false,
                    arc,
                    locked: t.locked,
                });
                at[n] = p;
            }
            prev = (p, n);
        }
        if prev.1 != n1 || whole {
            edges.push(Edge {
                item: t.id,
                a: prev.0,
                b,
                na: prev.1,
                nb: n1,
                width,
                layer,
                whole,
                arc,
                locked: t.locked,
            });
        }
    }
    let mut adj = vec![Vec::new(); kinds.len()];
    for (e, ed) in edges.iter().enumerate() {
        adj[ed.na].push(e);
        if ed.nb != ed.na {
            adj[ed.nb].push(e);
        }
    }
    let anchor_nodes = (0..anchors.len())
        .map(|k| anchored[k].then(|| node_of(n_ends + k, &mut dsu)))
        .collect();
    (
        Graph {
            kinds,
            at,
            edges,
            adj,
        },
        anchor_nodes,
    )
}

/// Shortest path between two nodes: the edge indices in order, `None` when not connected.
fn shortest(g: &Graph, from: usize, to: usize) -> Option<Vec<usize>> {
    #[derive(PartialEq)]
    struct State(f64, usize);
    impl Eq for State {}
    impl Ord for State {
        fn cmp(&self, o: &Self) -> std::cmp::Ordering {
            // min-heap on the length, ties by the lower node
            o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
        }
    }
    impl PartialOrd for State {
        fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(o))
        }
    }
    let n = g.kinds.len();
    let mut dist = vec![f64::INFINITY; n];
    let mut via: Vec<Option<usize>> = vec![None; n];
    let mut heap = BinaryHeap::new();
    dist[from] = 0.0;
    heap.push(State(0.0, from));
    while let Some(State(d, u)) = heap.pop() {
        if d > dist[u] {
            continue;
        }
        if u == to {
            break;
        }
        for &e in &g.adj[u] {
            let ed = &g.edges[e];
            let v = if ed.na == u { ed.nb } else { ed.na };
            let nd = d + ed.a.dist(ed.b);
            // ties: the path through the lower edge index (deterministic)
            if nd < dist[v] || (nd == dist[v] && via[v].is_some_and(|x| e < x)) {
                dist[v] = nd;
                via[v] = Some(e);
                heap.push(State(nd, v));
            }
        }
    }
    if !dist[to].is_finite() {
        return None;
    }
    let mut path = Vec::new();
    let mut cur = to;
    while cur != from {
        let e = via[cur]?;
        path.push(e);
        let ed = &g.edges[e];
        cur = if ed.nb == cur { ed.na } else { ed.nb };
    }
    path.reverse();
    Some(path)
}

/// The loop a new route closes, in the board BEFORE the commit.
///
/// `world` is the board the route was computed on, `net` its net, `from` / `to` the route's two
/// end points with their layers, `new_width` the narrowest width of the new copper.
pub fn remove_loop(
    world: &World,
    net: NetId,
    from: Anchor,
    to: Anchor,
    new_width: Coord,
    settings: &LoopSettings,
) -> LoopEdit {
    let mut out = LoopEdit::default();
    if crate::item::model_net(net).is_none() {
        // copper without a net is not "one net": nothing to compare
        return out;
    }
    let (g, anchors) = build(world, net, &[from, to]);
    let (Some(a), Some(b)) = (anchors[0], anchors[1]) else {
        return out;
    };
    if a == b {
        return out;
    }
    let Some(path) = shortest(&g, a, b) else {
        return out;
    };
    if path.is_empty() {
        return out;
    }
    // inner nodes of the path, in order
    let mut cur = a;
    let mut inner = Vec::new();
    for &e in &path {
        let ed = &g.edges[e];
        cur = if ed.na == cur { ed.nb } else { ed.na };
        if cur != b {
            inner.push(cur);
        }
    }
    let on_path: BTreeSet<usize> = path.iter().copied().collect();
    // (c) width, (d) locked copper, arcs go whole
    for &e in &path {
        let ed = &g.edges[e];
        if ed.locked {
            out.kept = Some(Kept::Fixed(ed.a));
            return out;
        }
        if ed.width > new_width {
            out.kept = Some(Kept::Wider(ed.a));
            return out;
        }
        if let Some(arc) = ed.arc {
            let all_on = g
                .edges
                .iter()
                .enumerate()
                .filter(|(_, x)| x.arc == Some(arc))
                .all(|(i, x)| on_path.contains(&i) && x.whole);
            if !all_on {
                out.kept = Some(Kept::Arc(ed.a));
                return out;
            }
        }
    }
    // (a) / (b) inner nodes: nothing but the two path edges, no fixed copper, vias by the option
    let mut vias = Vec::new();
    for &n in &inner {
        let p = g.at[n];
        match g.kinds[n] {
            NodeKind::Fixed(_) => {
                out.kept = Some(Kept::Fixed(p));
                return out;
            }
            NodeKind::Via(id) => {
                if !settings.with_vias || g.adj[n].iter().any(|e| !on_path.contains(e)) {
                    out.kept = Some(Kept::Via(p));
                    return out;
                }
                vias.push(id);
            }
            NodeKind::Joint => {
                if g.adj[n].iter().any(|e| !on_path.contains(e)) {
                    out.kept = Some(Kept::Branch(p));
                    return out;
                }
            }
        }
    }
    // take the path out: whole items go; of a cut track the parts off the path stay
    let mut gone: BTreeSet<usize> = on_path.clone();
    out.length = path.iter().map(|&e| g.edges[e].a.dist(g.edges[e].b)).sum();
    // antennas at the two ends: a chain of plain joints that ends in nothing
    let mut antenna_edges: BTreeSet<usize> = BTreeSet::new();
    if settings.antennas {
        for &root in &[a, b] {
            for &e0 in &g.adj[root] {
                if gone.contains(&e0) {
                    continue;
                }
                let mut chain = vec![e0];
                let mut prev = root;
                let mut e = e0;
                let dead = loop {
                    let ed = &g.edges[e];
                    let n = if ed.na == prev { ed.nb } else { ed.na };
                    if n == a || n == b || g.kinds[n] != NodeKind::Joint {
                        break false;
                    }
                    let next: Vec<usize> = g.adj[n].iter().copied().filter(|x| *x != e).collect();
                    match next.as_slice() {
                        [] => break true,
                        [x] if !gone.contains(x) && chain.len() < g.edges.len() => {
                            prev = n;
                            e = *x;
                            chain.push(e);
                        }
                        _ => break false,
                    }
                };
                // locked copper and partial arcs never go as antennas
                if dead
                    && chain
                        .iter()
                        .all(|x| g.edges[*x].arc.is_none() && !g.edges[*x].locked)
                {
                    out.dead_ends += 1;
                    antenna_edges.extend(chain);
                }
            }
        }
    }
    gone.extend(antenna_edges.iter().copied());
    let mut by_item: BTreeMap<ItemId, Vec<usize>> = BTreeMap::new();
    for (i, ed) in g.edges.iter().enumerate() {
        by_item.entry(ed.item).or_default().push(i);
    }
    for (item, es) in &by_item {
        if !es.iter().any(|e| gone.contains(e)) {
            continue;
        }
        out.removed.push(*item);
        if es.iter().all(|e| antenna_edges.contains(e)) {
            out.antennas.push(*item);
        }
        let Some(src) = world.get(*item) else {
            continue;
        };
        // the parts that stay, neighbours joined again into one track
        let mut run: Option<(Pt, Pt)> = None;
        let flush = |run: &mut Option<(Pt, Pt)>, out: &mut LoopEdit| {
            if let Some((p, q)) = run.take() {
                if p != q {
                    let ed = &g.edges[es[0]];
                    out.added.push(Item {
                        id: 0,
                        net: src.net,
                        shape: Shape::Track {
                            a: p,
                            b: q,
                            width: ed.width,
                            layer: ed.layer,
                        },
                        locked: false,
                    });
                }
            }
        };
        for e in es {
            let ed = &g.edges[*e];
            if gone.contains(e) {
                flush(&mut run, &mut out);
            } else {
                run = Some(match run {
                    Some((p, _)) => (p, ed.b),
                    None => (ed.a, ed.b),
                });
            }
        }
        flush(&mut run, &mut out);
    }
    out.removed.extend(vias);
    out.removed.sort_unstable();
    out.removed.dedup();
    out
}
