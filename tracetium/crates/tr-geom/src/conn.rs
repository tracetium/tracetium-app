//! Geometric connectivity: which copper objects touch, connected copper
//! components, shorts (a component carrying more than one net) and opens (a
//! net split over more than one component). The primitive under tr-conn /
//! ratsnest / "un-routed net" and "short-circuit" checks.
//!
//! Two objects are connected when they share a copper layer and their copper
//! touches or overlaps there (edge-to-edge distance 0, exact predicates).
//! Objects on several layers (vias, through pads) connect their layers by
//! being one object. Same-net objects that merely come close do not connect.

use crate::board::{GeomBoard, ShortKey};
use crate::dist::core_dist_below;
use crate::index::{LayerId, ObjId};
use crate::shape::BBox;
use tr_model::NetId;

/// Copper of `a` and `b` touches on `layer` (both must have copper there).
pub fn touch_on(g: &GeomBoard, layer: LayerId, a: ObjId, b: ObjId) -> bool {
    let (Some(pa), Some(pb)) = (
        g.get(a).and_then(|o| o.part_on(layer)),
        g.get(b).and_then(|o| o.part_on(layer)),
    ) else {
        return false;
    };
    if pa.npth || pb.npth {
        return false; // a non-plated hole is no copper
    }
    let (ca, cb) = (&pa.core, &pb.core);
    // `core_dist <= ra + rb`; the bounded search keeps a pour fill's part of
    // the test to the edges right at the other object
    core_dist_below(ca, cb, (ca.r + cb.r).next_up()).is_some()
}

/// Objects whose copper touches `id` on any shared layer, sorted, each once.
pub fn touching(g: &GeomBoard, id: ObjId) -> Vec<ObjId> {
    let Some(o) = g.get(id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for part in &o.parts {
        let bb = part.core.bbox();
        for l in part.layers.iter().filter(|l| *l < g.n_layers) {
            for other in g.index.query_box(l, bb) {
                if other != id && touch_on(g, l, id, other) {
                    out.push(other);
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// A connected copper component.
#[derive(Clone, Debug, PartialEq)]
pub struct Component {
    /// Member objects, sorted.
    pub objs: Vec<ObjId>,
    /// Nets of the members (sorted, no-net objects excluded).
    pub nets: Vec<NetId>,
}

/// Connectivity of a whole board.
#[derive(Clone, Debug)]
pub struct Connectivity {
    /// Components ordered by their smallest object id.
    pub components: Vec<Component>,
    /// Component index of each object id (by `ObjId`), for lookups.
    comp_of: std::collections::HashMap<ObjId, u32>,
}

/// Nets shorted by copper: the component carrying them.
#[derive(Clone, Debug, PartialEq)]
pub struct Short {
    pub component: usize,
    pub nets: Vec<NetId>,
}

struct Dsu(Vec<u32>);
impl Dsu {
    fn find(&mut self, mut x: u32) -> u32 {
        while self.0[x as usize] != x {
            let p = self.0[self.0[x as usize] as usize];
            self.0[x as usize] = p;
            x = p;
        }
        x
    }
    fn union(&mut self, a: u32, b: u32) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            let (lo, hi) = if a < b { (a, b) } else { (b, a) };
            self.0[hi as usize] = lo;
        }
    }
}

impl Connectivity {
    /// Union-find over all touching pairs on every layer (index self-join
    /// with margin 0, then the exact touch test).
    pub fn build(g: &GeomBoard) -> Self {
        Self::build_inner(g, None)
    }

    /// [`Connectivity::build`] that also returns every touching pair of
    /// objects that is a short circuit ([`crate::board::obj_shorts`]) as
    /// `(layer, a, b)`, a < b, sorted – found in the same pass.
    pub fn build_with_shorts(g: &GeomBoard) -> (Self, Vec<(LayerId, ObjId, ObjId)>) {
        let mut pairs = Vec::new();
        let c = Self::build_inner(g, Some(&mut pairs));
        pairs.sort_unstable_by_key(|p| (p.1, p.2, p.0));
        (c, pairs)
    }

    fn build_inner(g: &GeomBoard, shorts: Option<&mut Vec<(LayerId, ObjId, ObjId)>>) -> Self {
        let ids: Vec<ObjId> = g.iter().map(|o| o.id).collect();
        let dense: std::collections::HashMap<ObjId, u32> = ids
            .iter()
            .enumerate()
            .map(|(i, id)| (*id, i as u32))
            .collect();
        let keys: Vec<ShortKey> = g.iter().map(ShortKey::of).collect();
        let want_shorts = shorts.is_some();
        // Layers on worker threads, each with its own union-find (so the
        // "already connected" shortcut still skips most exact tests); each
        // returns only the unions it made (a spanning forest of its layer)
        // and its short pairs. The merge below is order-independent:
        // components are sorted by their smallest id.
        let per_layer = crate::tiled::par_map(g.n_layers as usize, |l| {
            let l = l as LayerId;
            let mut dsu = Dsu((0..ids.len() as u32).collect());
            let (mut edges, mut sv) = (Vec::new(), Vec::new());
            g.index.candidate_pairs(l, 0, |a, b| {
                let (da, db) = (dense[&a], dense[&b]);
                if want_shorts && keys[da as usize].shorts(&keys[db as usize]) {
                    if touch_on(g, l, a, b) {
                        sv.push((l, a.min(b), a.max(b)));
                        if dsu.find(da) != dsu.find(db) {
                            dsu.union(da, db);
                            edges.push((da, db));
                        }
                    }
                    return;
                }
                if dsu.find(da) != dsu.find(db) && touch_on(g, l, a, b) {
                    dsu.union(da, db);
                    edges.push((da, db));
                }
            });
            (edges, sv)
        });
        let mut dsu = Dsu((0..ids.len() as u32).collect());
        let mut all_shorts = Vec::new();
        for (edges, sv) in per_layer {
            for (a, b) in edges {
                dsu.union(a, b);
            }
            all_shorts.extend(sv);
        }
        if let Some(out) = shorts {
            out.extend(all_shorts);
        }
        let mut groups: std::collections::BTreeMap<u32, Vec<ObjId>> = Default::default();
        for (i, id) in ids.iter().enumerate() {
            let r = dsu.find(i as u32);
            groups.entry(r).or_default().push(*id);
        }
        let mut components: Vec<Component> = groups
            .into_values()
            .map(|mut objs| {
                objs.sort_unstable();
                let mut nets: Vec<NetId> = objs
                    .iter()
                    .filter_map(|id| g.get(*id).and_then(|o| o.net))
                    .collect();
                nets.sort_unstable();
                nets.dedup();
                Component { objs, nets }
            })
            .collect();
        components.sort_by_key(|c| c.objs[0]);
        let comp_of = components
            .iter()
            .enumerate()
            .flat_map(|(k, c)| c.objs.iter().map(move |id| (*id, k as u32)))
            .collect();
        Connectivity {
            components,
            comp_of,
        }
    }

    pub fn component_of(&self, id: ObjId) -> Option<usize> {
        self.comp_of.get(&id).map(|k| *k as usize)
    }

    /// Components with copper of more than one net.
    pub fn shorts(&self) -> Vec<Short> {
        self.components
            .iter()
            .enumerate()
            .filter(|(_, c)| c.nets.len() > 1)
            .map(|(k, c)| Short {
                component: k,
                nets: c.nets.clone(),
            })
            .collect()
    }

    /// Per net, the components holding its copper; a net with more than one is
    /// open (not fully routed). Sorted by net.
    pub fn islands_per_net(&self) -> std::collections::BTreeMap<NetId, Vec<usize>> {
        let mut m: std::collections::BTreeMap<NetId, Vec<usize>> = Default::default();
        for (k, c) in self.components.iter().enumerate() {
            for n in &c.nets {
                m.entry(*n).or_default().push(k);
            }
        }
        m
    }

    /// Nets split over several components (count of pieces).
    pub fn opens(&self) -> Vec<(NetId, usize)> {
        self.islands_per_net()
            .into_iter()
            .filter(|(_, v)| v.len() > 1)
            .map(|(n, v)| (n, v.len()))
            .collect()
    }
}

/// Connectivity kept up to date per edit (DESIGN.md §6a): the touch graph
/// (edges = touching copper on any layer), the touching different-net pairs
/// (shorts, per layer) and the piece count of every net. An edit re-computes
/// the edges of the changed objects only, then re-counts the pieces of the
/// nets around them (BFS over the graph, crossing shorts like
/// [`Connectivity::build`]). Equal to a fresh build after every update (test).
#[derive(Clone, Debug, Default)]
pub struct OnlineConn {
    adj: HashMap<ObjId, Vec<ObjId>>,
    net_of: HashMap<ObjId, Option<NetId>>,
    members: HashMap<NetId, BTreeSet<ObjId>>,
    /// (a, b, layer), a < b: touching copper of different nets
    short_pairs: BTreeSet<(ObjId, ObjId, LayerId)>,
    /// per net: the smallest member of each piece, ascending (len = pieces)
    pieces: BTreeMap<NetId, Vec<ObjId>>,
    /// short keys touched and nets re-counted since the last
    /// [`OnlineConn::take_log`] (only while logging is on)
    log: Option<ConnLog>,
    /// component label of every object (components cross shorts)
    label: HashMap<ObjId, u32>,
    comps: HashMap<u32, Comp>,
    /// per net: the components holding a member of it
    net_comps: HashMap<NetId, BTreeSet<u32>>,
    next_comp: u32,
    /// work collected by the running update
    pend: Pending,
}

/// One connected component of the online graph.
#[derive(Clone, Debug, Default)]
struct Comp {
    objs: HashSet<ObjId>,
    /// members per net (for the smallest member of the net in this component)
    nets: BTreeMap<NetId, BTreeSet<ObjId>>,
}

/// Component work of one update: components that lost a member or an edge
/// (with the nodes next to the loss as split seeds), objects to (re-)insert,
/// edges that appeared between existing objects, nets whose pieces changed.
#[derive(Clone, Debug, Default)]
struct Pending {
    seeds: BTreeMap<u32, Vec<ObjId>>,
    fresh: Vec<ObjId>,
    edges: Vec<(ObjId, ObjId)>,
    touched: BTreeSet<NetId>,
}

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

/// Touched short keys `(a, b, layer)` and re-counted nets.
type ConnLog = (Vec<(ObjId, ObjId, LayerId)>, Vec<NetId>);

/// Objects touching `id`, with every layer they touch on.
fn touching_layers(g: &GeomBoard, id: ObjId, out: &mut Vec<(ObjId, LayerId)>) {
    out.clear();
    let Some(o) = g.get(id) else { return };
    for part in o.parts.iter().filter(|p| !p.npth) {
        let bb = part.core.bbox();
        for l in part.layers.iter().filter(|l| *l < g.n_layers) {
            for other in g.index.query_box(l, bb) {
                if other != id && touch_on(g, l, id, other) {
                    out.push((other, l));
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
}

impl OnlineConn {
    /// Build from scratch (every object is "changed").
    pub fn full(g: &GeomBoard) -> Self {
        // one index self-join per layer (like `Connectivity::build`) instead
        // of a box query per object: big pour objects would query the board
        let mut c = OnlineConn::default();
        for o in g.iter() {
            c.net_of.insert(o.id, o.net);
            c.adj.insert(o.id, Vec::new());
            if let Some(n) = o.net {
                c.members.entry(n).or_default().insert(o.id);
            }
        }
        let mut pairs: Vec<(ObjId, ObjId)> = Vec::new();
        for l in 0..g.n_layers {
            g.index.candidate_pairs(l, 0, |a, b| {
                if touch_on(g, l, a, b) {
                    let (a, b) = (a.min(b), a.max(b));
                    pairs.push((a, b));
                    if crate::board::obj_shorts(g.get(a).unwrap(), g.get(b).unwrap()) {
                        c.short_pairs.insert((a, b, l));
                    }
                }
            });
        }
        pairs.sort_unstable();
        pairs.dedup();
        for (a, b) in pairs {
            c.adj.get_mut(&a).expect("object").push(b);
            c.adj.get_mut(&b).expect("object").push(a);
        }
        for v in c.adj.values_mut() {
            v.sort_unstable();
        }
        let mut ids: Vec<ObjId> = c.adj.keys().copied().collect();
        ids.sort_unstable();
        let mut stack = Vec::new();
        for start in ids {
            if c.label.contains_key(&start) {
                continue;
            }
            let k = c.new_comp();
            c.attach(start, k);
            stack.push(start);
            while let Some(x) = stack.pop() {
                for i in 0..c.adj[&x].len() {
                    let y = c.adj[&x][i];
                    if !c.label.contains_key(&y) {
                        c.attach(y, k);
                        stack.push(y);
                    }
                }
            }
        }
        c.finish();
        c
    }

    /// Bring the graph in line with `g` after the objects `changed` were
    /// added, moved, re-netted or removed (ids no longer in `g` = removed).
    /// Returns the nets whose piece count was re-computed.
    pub fn update(&mut self, g: &GeomBoard, changed: &[ObjId]) -> Vec<NetId> {
        self.update_with_regions(g, changed, &[])
    }

    /// [`OnlineConn::update`] where big objects (pour fills) changed only
    /// inside known regions: `regions` = `(object, boxes)` as
    /// `PourCache::dirty` returns them. Their contacts are re-tested only with
    /// objects meeting a box – copper outside the boxes is unchanged, so are
    /// its contacts (a contact appears or vanishes only where copper changed).
    /// An object listed in both `changed` and `regions`, or no longer on the
    /// board, takes the full path.
    pub fn update_with_regions(
        &mut self,
        g: &GeomBoard,
        changed: &[ObjId],
        regions: &[(ObjId, Vec<BBox>)],
    ) -> Vec<NetId> {
        self.update_edges(g, changed);
        let mut ch: Vec<ObjId> = changed.to_vec();
        ch.sort_unstable();
        for (id, boxes) in regions {
            if ch.binary_search(id).is_ok() {
                continue;
            }
            let Some(o) = g.get(*id) else {
                self.update_edges(g, &[*id]);
                continue;
            };
            if !self.adj.contains_key(id) || self.net_of.get(id).copied().flatten() != o.net {
                self.update_edges(g, &[*id]);
                continue;
            }
            // candidates: objects meeting a dirty box on a layer of the object
            let mut cand: BTreeSet<ObjId> = BTreeSet::new();
            for part in o.parts.iter().filter(|p| !p.npth) {
                for l in part.layers.iter().filter(|l| *l < g.n_layers) {
                    for bx in boxes {
                        cand.extend(g.index.query_box(l, bx.inflate(1)).filter(|x| x != id));
                    }
                }
            }
            for other in cand {
                let mut layers: Vec<LayerId> = Vec::new();
                for part in o.parts.iter().filter(|p| !p.npth) {
                    for l in part.layers.iter().filter(|l| *l < g.n_layers) {
                        if touch_on(g, l, *id, other) {
                            layers.push(l);
                        }
                    }
                }
                let (a, b) = (id.min(&other), id.max(&other));
                let had = self
                    .adj
                    .get(id)
                    .is_some_and(|v| v.binary_search(&other).is_ok());
                let old_short: Vec<LayerId> = self
                    .short_pairs
                    .range((*a, *b, 0)..=(*a, *b, LayerId::MAX))
                    .map(|x| x.2)
                    .collect();
                for l in &old_short {
                    self.short_pairs.remove(&(*a, *b, *l));
                }
                let mut new_short = Vec::new();
                if g.get(other).is_some_and(|x| crate::board::obj_shorts(o, x)) {
                    for l in &layers {
                        self.short_pairs.insert((*a, *b, *l));
                        new_short.push(*l);
                    }
                }
                if let Some(lg) = self.log.as_mut() {
                    lg.0.extend(old_short.iter().chain(&new_short).map(|l| (*a, *b, *l)));
                }
                let has = !layers.is_empty();
                if had != has {
                    for (p, q) in [(*id, other), (other, *id)] {
                        let v = self.adj.entry(p).or_default();
                        match (v.binary_search(&q), has) {
                            (Err(k), true) => v.insert(k, q),
                            (Ok(k), false) => {
                                v.remove(k);
                            }
                            _ => {}
                        }
                    }
                    if has {
                        self.pend.edges.push((*id, other));
                    } else if let Some(&c) = self.label.get(id) {
                        self.pend.seeds.entry(c).or_default().extend([*id, other]);
                    }
                }
            }
        }
        self.finish()
    }

    /// Steps 1–2 of an update: edges, shorts and memberships of `changed`;
    /// objects whose net or neighbours changed leave their component (it
    /// becomes a split candidate) and are queued for re-insertion.
    fn update_edges(&mut self, g: &GeomBoard, changed: &[ObjId]) {
        let mut ch: Vec<ObjId> = changed.to_vec();
        ch.sort_unstable();
        ch.dedup();
        // 1. drop the old edges, shorts and memberships of the changed objects.
        // The old neighbour lists are taken before any edge goes: removing a
        // changed object's edges also removes it from its neighbours' lists,
        // and a later changed neighbour must still see it – else a chain of
        // changed objects (pad – no-net fill – pad of a flipped component)
        // leaves with one-neighbour lists, seeds no split and the pieces on
        // either side stay joined (run 25, component flips).
        let snap: Vec<Vec<ObjId>> = ch
            .iter()
            .map(|id| self.adj.get(id).cloned().unwrap_or_default())
            .collect();
        // shorts of the changed objects: a short pair always is an edge (both
        // ends in each other's neighbour list), so the old lists find them all
        // – no sweep over every short on the board (run 33: that sweep was
        // ~80 % of a component flip's connectivity update)
        for (&id, full) in ch.iter().zip(&snap) {
            for &n in full {
                let (a, b) = (id.min(n), id.max(n));
                let ks: Vec<(ObjId, ObjId, LayerId)> = self
                    .short_pairs
                    .range((a, b, 0)..=(a, b, LayerId::MAX))
                    .copied()
                    .collect();
                for k in ks {
                    self.short_pairs.remove(&k);
                    if let Some(l) = self.log.as_mut() {
                        l.0.push(k);
                    }
                }
            }
        }
        debug_assert!(self
            .short_pairs
            .iter()
            .all(|k| ch.binary_search(&k.0).is_err() && ch.binary_search(&k.1).is_err()));
        let mut old: HashMap<ObjId, (Option<NetId>, Vec<ObjId>)> = HashMap::new();
        for (&id, full) in ch.iter().zip(snap) {
            let nb = self.adj.remove(&id).unwrap_or_default();
            for n in &nb {
                if let Some(v) = self.adj.get_mut(n) {
                    if let Ok(k) = v.binary_search(&id) {
                        v.remove(k);
                    }
                }
            }
            let net = self.net_of.remove(&id).flatten();
            if let Some(x) = net {
                if let Some(m) = self.members.get_mut(&x) {
                    m.remove(&id);
                }
            }
            old.insert(id, (net, full));
        }
        // 2. new edges of the changed objects still on the board
        let mut buf = Vec::new();
        for &id in &ch {
            let (onet, onb) = old.remove(&id).unwrap_or_default();
            let Some(o) = g.get(id) else {
                self.leave(id, onet, onb);
                continue;
            };
            self.net_of.insert(id, o.net);
            if let Some(x) = o.net {
                self.members.entry(x).or_default().insert(id);
            }
            self.adj.entry(id).or_default();
            touching_layers(g, id, &mut buf);
            for &(other, l) in &buf {
                if g.get(other).is_some_and(|x| crate::board::obj_shorts(o, x)) {
                    let k = (id.min(other), id.max(other), l);
                    self.short_pairs.insert(k);
                    if let Some(lg) = self.log.as_mut() {
                        lg.0.push(k);
                    }
                }
                for (p, q) in [(id, other), (other, id)] {
                    let v = self.adj.entry(p).or_default();
                    if let Err(k) = v.binary_search(&q) {
                        v.insert(k, q);
                    }
                }
            }
            let mut nb: Vec<ObjId> = buf.iter().map(|x| x.0).collect();
            nb.dedup();
            // same net, same neighbours, still labelled: the components stand
            if onet == o.net && onb == nb && self.label.contains_key(&id) {
                continue;
            }
            self.leave(id, onet, onb);
            self.pend.fresh.push(id);
        }
    }

    fn new_comp(&mut self) -> u32 {
        self.next_comp += 1;
        self.comps.insert(self.next_comp, Comp::default());
        self.next_comp
    }

    /// Put `id` (net from `net_of`) into component `k`.
    fn attach(&mut self, id: ObjId, k: u32) {
        let net = self.net_of.get(&id).copied().flatten();
        let c = self.comps.get_mut(&k).expect("component");
        c.objs.insert(id);
        if let Some(n) = net {
            c.nets.entry(n).or_default().insert(id);
            self.net_comps.entry(n).or_default().insert(k);
            self.pend.touched.insert(n);
        }
        self.label.insert(id, k);
    }

    /// Take `id` (member of net `net`) out of its component, if any.
    fn detach(&mut self, id: ObjId, net: Option<NetId>) -> Option<u32> {
        let k = self.label.remove(&id)?;
        let c = self.comps.get_mut(&k).expect("component");
        c.objs.remove(&id);
        if let Some(n) = net {
            if let Some(m) = c.nets.get_mut(&n) {
                m.remove(&id);
                if m.is_empty() {
                    c.nets.remove(&n);
                    if let Some(s) = self.net_comps.get_mut(&n) {
                        s.remove(&k);
                    }
                }
            }
            self.pend.touched.insert(n);
        }
        if c.objs.is_empty() {
            self.comps.remove(&k);
        }
        Some(k)
    }

    /// `id` (old net, old neighbours) leaves its component; the component
    /// may split where it was attached.
    fn leave(&mut self, id: ObjId, net: Option<NetId>, nb: Vec<ObjId>) {
        if let Some(k) = self.detach(id, net) {
            if self.comps.contains_key(&k) && nb.len() > 1 {
                self.pend.seeds.entry(k).or_default().extend(nb);
            }
        }
    }

    /// Merge the components of `a` and `b` (small into large).
    fn union(&mut self, a: ObjId, b: ObjId) {
        let (Some(&ka), Some(&kb)) = (self.label.get(&a), self.label.get(&b)) else {
            return;
        };
        if ka == kb {
            return;
        }
        let (big, small) = if self.comps[&ka].objs.len() >= self.comps[&kb].objs.len() {
            (ka, kb)
        } else {
            (kb, ka)
        };
        let sc = self.comps.remove(&small).expect("component");
        // pending split seeds of the small component now belong to the big one
        if let Some(sd) = self.pend.seeds.remove(&small) {
            self.pend.seeds.entry(big).or_default().extend(sd);
        }
        let bc = self.comps.get_mut(&big).expect("component");
        for x in &sc.objs {
            bc.objs.insert(*x);
            self.label.insert(*x, big);
        }
        for (n, m) in sc.nets {
            bc.nets.entry(n).or_default().extend(m);
            if let Some(s) = self.net_comps.get_mut(&n) {
                s.remove(&small);
                s.insert(big);
            }
            self.pend.touched.insert(n);
        }
    }

    /// Component `k` lost members / edges next to `seeds`: find out whether
    /// it fell apart. Interleaved searches from every seed inside `k`;
    /// searches that meet join. When at most one group of searches can still
    /// grow, every exhausted group is a complete piece and moves to a new
    /// component – the cost is the size of the split-off pieces (plus the
    /// meeting walks), not of the whole component.
    fn split(&mut self, k: u32, seeds: Vec<ObjId>) {
        let mut s: Vec<ObjId> = seeds
            .into_iter()
            .filter(|x| self.label.get(x) == Some(&k))
            .collect();
        s.sort_unstable();
        s.dedup();
        let n = s.len();
        if n < 2 {
            return;
        }
        let mut parent: Vec<usize> = (0..n).collect();
        let mut queue: Vec<VecDeque<ObjId>> = s.iter().map(|x| VecDeque::from([*x])).collect();
        let mut nodes: Vec<Vec<ObjId>> = s.iter().map(|x| vec![*x]).collect();
        let mut owner: HashMap<ObjId, usize> = s.iter().enumerate().map(|(i, x)| (*x, i)).collect();
        fn find(p: &mut [usize], mut i: usize) -> usize {
            while p[i] != i {
                p[i] = p[p[i]];
                i = p[i];
            }
            i
        }
        let mut roots = n;
        loop {
            for i in 0..n {
                if parent[i] != i || queue[i].is_empty() {
                    continue;
                }
                let x = queue[i].pop_front().expect("queue");
                let mut me = i;
                for &y in self.adj.get(&x).map(|v| v.as_slice()).unwrap_or(&[]) {
                    if self.label.get(&y) != Some(&k) {
                        continue;
                    }
                    match owner.get(&y) {
                        None => {
                            owner.insert(y, me);
                            queue[me].push_back(y);
                            nodes[me].push(y);
                        }
                        Some(&j) => {
                            let r = find(&mut parent, j);
                            if r != me {
                                let (big, small) = if nodes[r].len() >= nodes[me].len() {
                                    (r, me)
                                } else {
                                    (me, r)
                                };
                                let q = std::mem::take(&mut queue[small]);
                                queue[big].extend(q);
                                let v = std::mem::take(&mut nodes[small]);
                                nodes[big].extend(v);
                                parent[small] = big;
                                me = big;
                                roots -= 1;
                            }
                        }
                    }
                }
                if roots == 1 {
                    return; // still one piece
                }
            }
            let live = (0..n)
                .filter(|&i| parent[i] == i && !queue[i].is_empty())
                .count();
            if live <= 1 {
                break;
            }
        }
        // every root is a complete piece except the one still growing (or
        // the largest when all are exhausted): that one keeps label `k`
        let rs: Vec<usize> = (0..n).filter(|&i| parent[i] == i).collect();
        let keep = rs
            .iter()
            .copied()
            .find(|&i| !queue[i].is_empty())
            .unwrap_or_else(|| {
                *rs.iter()
                    .max_by_key(|&&i| (nodes[i].len(), std::cmp::Reverse(i)))
                    .expect("root")
            });
        for r in rs {
            if r == keep {
                continue;
            }
            let nk = self.new_comp();
            for &x in &nodes[r] {
                let net = self.net_of.get(&x).copied().flatten();
                self.detach(x, net);
                self.attach(x, nk);
            }
        }
    }

    /// Step 3: splits, re-insertions, merges, then the pieces of every net
    /// whose components changed. Returns those nets (sorted).
    fn finish(&mut self) -> Vec<NetId> {
        let pend = std::mem::take(&mut self.pend);
        self.pend.touched = pend.touched;
        // splits first: they only look at old members of each component
        let mut seeds = pend.seeds;
        while let Some((k, sd)) = seeds.pop_first() {
            if self.comps.contains_key(&k) {
                self.split(k, sd);
            }
        }
        for &id in &pend.fresh {
            if self.net_of.contains_key(&id) && !self.label.contains_key(&id) {
                let k = self.new_comp();
                self.attach(id, k);
            }
        }
        for &id in &pend.fresh {
            if !self.label.contains_key(&id) {
                continue;
            }
            for i in 0..self.adj.get(&id).map_or(0, |v| v.len()) {
                let y = self.adj[&id][i];
                self.union(id, y);
            }
        }
        for (a, b) in pend.edges {
            self.union(a, b);
        }
        let touched = std::mem::take(&mut self.pend.touched);
        self.pend = Pending::default();
        for &net in &touched {
            let v: Vec<ObjId> = match self.net_comps.get(&net) {
                Some(ks) => {
                    let mut v: Vec<ObjId> = ks
                        .iter()
                        .filter_map(|k| {
                            self.comps
                                .get(k)
                                .and_then(|c| c.nets.get(&net))
                                .and_then(|m| m.first().copied())
                        })
                        .collect();
                    v.sort_unstable();
                    v
                }
                None => Vec::new(),
            };
            if v.is_empty() {
                self.pieces.remove(&net);
                self.net_comps.remove(&net);
            } else {
                self.pieces.insert(net, v);
            }
        }
        if let Some(lg) = self.log.as_mut() {
            lg.1.extend(touched.iter().copied());
        }
        touched.into_iter().collect()
    }

    /// Nets in more than one piece, with the count (sorted by net) – equal to
    /// [`Connectivity::opens`].
    pub fn opens(&self) -> Vec<(NetId, usize)> {
        self.pieces
            .iter()
            .filter(|(_, c)| c.len() > 1)
            .map(|(n, c)| (*n, c.len()))
            .collect()
    }

    /// Open nets with the smallest object of each of their pieces
    /// (ascending), sorted by net.
    pub fn open_islands(&self) -> impl Iterator<Item = (NetId, &[ObjId])> + '_ {
        self.pieces
            .iter()
            .filter(|(_, c)| c.len() > 1)
            .map(|(n, c)| (*n, c.as_slice()))
    }

    /// Touching different-net pairs as `(layer, a, b)`, sorted like
    /// [`Connectivity::build_with_shorts`].
    pub fn short_pairs(&self) -> Vec<(LayerId, ObjId, ObjId)> {
        self.short_pairs
            .iter()
            .map(|(a, b, l)| (*l, *a, *b))
            .collect()
    }

    /// Start recording touched short keys and re-counted nets (for change
    /// deltas); [`OnlineConn::take_log`] drains them.
    pub fn enable_log(&mut self) {
        self.log.get_or_insert_with(Default::default);
    }

    /// `(short keys as (layer, a, b), nets)` touched since the last call,
    /// sorted, each once. Empty when logging is off.
    pub fn take_log(&mut self) -> (Vec<(LayerId, ObjId, ObjId)>, Vec<NetId>) {
        let (s, n) = self.log.as_mut().map(std::mem::take).unwrap_or_default();
        let mut s: Vec<(LayerId, ObjId, ObjId)> =
            s.into_iter().map(|(a, b, l)| (l, a, b)).collect();
        s.sort_unstable();
        s.dedup();
        let mut n = n;
        n.sort_unstable();
        n.dedup();
        (s, n)
    }

    /// Is `(a, b)` (a < b) a touching different-net pair on `layer`?
    pub fn is_short(&self, layer: LayerId, a: ObjId, b: ObjId) -> bool {
        self.short_pairs.contains(&(a, b, layer))
    }

    /// Smallest object of each piece of `net` (ascending), if it has copper.
    pub fn islands(&self, net: NetId) -> Option<&[ObjId]> {
        self.pieces.get(&net).map(|v| v.as_slice())
    }

    /// Nets that have copper, ascending.
    pub fn nets(&self) -> impl Iterator<Item = NetId> + '_ {
        self.pieces.keys().copied()
    }

    /// The copper objects of `net`, ascending (empty for an unknown net).
    pub fn members(&self, net: NetId) -> impl Iterator<Item = ObjId> + '_ {
        self.members
            .get(&net)
            .into_iter()
            .flat_map(|m| m.iter().copied())
    }

    /// Label of the connected copper piece `id` belongs to (pieces cross
    /// shorts): two objects are connected exactly when their labels are
    /// equal. Labels are only stable until the next update.
    pub fn piece_of(&self, id: ObjId) -> Option<u32> {
        self.label.get(&id).copied()
    }

    /// Objects touching `id` (sorted).
    pub fn neighbours(&self, id: ObjId) -> &[ObjId] {
        self.adj.get(&id).map(|v| v.as_slice()).unwrap_or(&[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{Kind, Obj};
    use crate::index::LayerMask;
    use crate::shape::*;

    fn trk(id: ObjId, l: LayerId, a: (i64, i64), b: (i64, i64), net: u64) -> Obj {
        Obj::single(
            id,
            Kind::Track,
            LayerMask::single(l),
            Some(NetId(net)),
            Shape::Capsule {
                a: Pt::new(a.0 * MM, a.1 * MM),
                b: Pt::new(b.0 * MM, b.1 * MM),
                hw: 100 * UM,
            },
        )
    }

    #[test]
    fn components_shorts_opens() {
        let via = Obj::single(
            10,
            Kind::Via,
            LayerMask::all(2),
            Some(NetId(1)),
            Shape::Circle {
                c: Pt::new(10 * MM, 0),
                r: 300 * UM,
            },
        );
        let objs = vec![
            // net 1: track L0 -> via -> track L1 (one component)
            trk(1, 0, (0, 0), (10, 0), 1),
            via,
            trk(2, 1, (10, 0), (20, 0), 1),
            // net 1 piece apart (open)
            trk(3, 0, (0, 10), (5, 10), 1),
            // net 2 track crossing net 1 track on L1 (short)
            trk(4, 1, (15, -5), (15, 5), 2),
            // net 3 on L0 crossing track 2's position but on the other layer: no contact
            trk(5, 0, (18, -5), (18, 5), 3),
            // net 3 close to track 5 (0.1 mm gap): not touching
            trk(6, 0, (18, 5), (25, 5), 3),
            trk(7, 0, (18, 5), (18, 9), 4),
        ];
        let mut g = GeomBoard::new(
            2,
            BBox {
                min: Pt::new(-MM, -10 * MM),
                max: Pt::new(30 * MM, 20 * MM),
            },
            objs,
        );
        let c = Connectivity::build(&g);
        assert_eq!(c.component_of(1), c.component_of(2));
        assert_eq!(c.component_of(1), c.component_of(10));
        assert_ne!(c.component_of(1), c.component_of(3));
        assert_eq!(
            c.component_of(4),
            c.component_of(2),
            "crossing tracks on L1 touch"
        );
        assert_ne!(c.component_of(5), c.component_of(2), "different layers");
        let shorts = c.shorts();
        assert_eq!(shorts.len(), 2, "{shorts:?}"); // nets 1+2, nets 3+4
        assert_eq!(shorts[0].nets, vec![NetId(1), NetId(2)]);
        assert_eq!(c.opens(), vec![(NetId(1), 2)]);
        assert_eq!(touching(&g, 10), vec![1, 2]);
        // move track 6 away by 0.1 mm gap: 5 and 6 no longer touch
        g.set_shape(
            6,
            Shape::Capsule {
                a: Pt::new(18 * MM + 300 * UM, 5 * MM),
                b: Pt::new(25 * MM, 5 * MM),
                hw: 100 * UM,
            },
        );
        let c = Connectivity::build(&g);
        assert_ne!(c.component_of(5), c.component_of(6));
        assert_eq!(c.opens(), vec![(NetId(1), 2), (NetId(3), 2)]);
    }
}
