//! Geometric connectivity: which copper objects touch, connected copper
//! components, shorts (a component carrying more than one net) and opens (a
//! net split over more than one component). The primitive under tr-conn /
//! ratsnest / "un-routed net" and "short-circuit" checks.
//!
//! Two objects are connected when they share a copper layer and their copper
//! touches or overlaps there (edge-to-edge distance 0, exact predicates).
//! Objects on several layers (vias, through pads) connect their layers by
//! being one object. Same-net objects that merely come close do not connect.
//!
//! A pour is one object but may be several pieces of copper: every piece is
//! connected on its own (`conn_pieces`), so a pad cut off from the
//! rest of its pour is an open. A piece that reaches nothing but pour copper
//! is dead copper, no part of the net left to route: it does not count, except
//! that a pour with no other piece counts once.

use crate::board::{GeomBoard, ShortKey};
use crate::conn_pieces::{contacts, pour_part, Pieces, Sub};
use crate::dist::core_dist_below;
use crate::index::{LayerId, ObjId};
use crate::shape::BBox;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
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
    /// Member objects, sorted. A pour is a member of every component that
    /// one of its pieces is in.
    pub objs: Vec<ObjId>,
    /// Nets of the members (sorted, no-net objects excluded).
    pub nets: Vec<NetId>,
}

/// Connectivity of a whole board.
#[derive(Clone, Debug)]
pub struct Connectivity {
    /// Components ordered by their smallest object id.
    pub components: Vec<Component>,
    /// Component index of each object id (the first one of a pour).
    comp_of: HashMap<ObjId, u32>,
}

/// Components of pour copper alone, `lonely` (the pours of each, sorted), as
/// they count: pours that are `placed` in a component with other copper are
/// left out, and what is left of one pour is one component.
fn lonely_pours(lonely: Vec<Vec<ObjId>>, placed: impl Fn(ObjId) -> bool) -> Vec<Vec<ObjId>> {
    let mut out: Vec<Vec<ObjId>> = Vec::new();
    for mut objs in lonely {
        objs.retain(|id| !placed(*id));
        if objs.is_empty() {
            continue;
        }
        out.retain_mut(|o| {
            let shared = o.iter().any(|id| objs.binary_search(id).is_ok());
            if shared {
                objs.append(o);
                objs.sort_unstable();
                objs.dedup();
            }
            !shared
        });
        out.push(objs);
    }
    out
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
        let dense: HashMap<ObjId, u32> = ids
            .iter()
            .enumerate()
            .map(|(i, id)| (*id, i as u32))
            .collect();
        // nodes: the objects, then the pieces of the pours (numbered through
        // over all pours, so piece `s` is node `ids.len() + s - 1`); the node
        // of a pour itself stays alone
        let mut next: Sub = 1;
        let mut node_obj = ids.clone();
        let mut pours: HashMap<ObjId, Pieces> = HashMap::new();
        for o in g.iter() {
            if let Some((l, part)) = pour_part(o).and_then(|p| Some((p.layers.iter().next()?, p))) {
                let (p, ..) = Pieces::new(l, part, None, &mut next);
                node_obj.resize(ids.len() + next as usize - 1, o.id);
                pours.insert(o.id, p);
            }
        }
        let node = |i: u32, s: Sub| if s == 0 { i } else { ids.len() as u32 + s - 1 };
        let keys: Vec<ShortKey> = g.iter().map(ShortKey::of).collect();
        let want_shorts = shorts.is_some();
        // Layers on worker threads, each with its own union-find (so the
        // "already connected" shortcut still skips most exact tests); each
        // returns only the unions it made (a spanning forest of its layer)
        // and its short pairs. The merge below is order-independent:
        // components are sorted by their smallest id.
        let per_layer = crate::tiled::par_map(g.n_layers as usize, |l| {
            let l = l as LayerId;
            let mut dsu = Dsu((0..node_obj.len() as u32).collect());
            let (mut edges, mut sv) = (Vec::new(), Vec::new());
            let mut join = |dsu: &mut Dsu, a: u32, b: u32| {
                if dsu.find(a) != dsu.find(b) {
                    dsu.union(a, b);
                    edges.push((a, b));
                }
            };
            g.index.candidate_pairs(l, 0, |a, b| {
                let (da, db) = (dense[&a], dense[&b]);
                let short = want_shorts && keys[da as usize].shorts(&keys[db as usize]);
                let (pa, pb) = (pours.get(&a), pours.get(&b));
                if pa.is_some() || pb.is_some() {
                    let c = contacts(g, l, (a, pa), (b, pb));
                    if short && !c.is_empty() {
                        sv.push((l, a.min(b), a.max(b)));
                    }
                    for (x, y) in c {
                        join(&mut dsu, node(da, x), node(db, y));
                    }
                } else if (short || dsu.find(da) != dsu.find(db)) && touch_on(g, l, a, b) {
                    if short {
                        sv.push((l, a.min(b), a.max(b)));
                    }
                    join(&mut dsu, da, db);
                }
            });
            for (id, p) in pours.iter().filter(|(_, p)| p.layer == l) {
                let all: Vec<usize> = (0..p.len()).collect();
                for (x, y) in p.joints(g.core(*id, l), &all) {
                    join(&mut dsu, node(0, x), node(0, y));
                }
            }
            (edges, sv)
        });
        let mut dsu = Dsu((0..node_obj.len() as u32).collect());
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
        let mut groups: BTreeMap<u32, Vec<ObjId>> = Default::default();
        for (i, id) in node_obj.iter().enumerate() {
            if i >= ids.len() || !pours.contains_key(id) {
                let r = dsu.find(i as u32);
                groups.entry(r).or_default().push(*id);
            }
        }
        // copper of pours alone is dead unless the pour has no other
        let (mut found, mut lonely) = (Vec::new(), Vec::new());
        for mut objs in groups.into_values() {
            objs.sort_unstable();
            objs.dedup();
            if objs.iter().all(|id| pours.contains_key(id)) {
                lonely.push(objs);
            } else {
                found.push(objs);
            }
        }
        let placed: HashSet<ObjId> = found.iter().flatten().copied().collect();
        found.extend(lonely_pours(lonely, |id| placed.contains(&id)));
        let mut components: Vec<Component> = found
            .into_iter()
            .map(|objs| {
                let mut nets: Vec<NetId> = objs
                    .iter()
                    .filter_map(|id| g.get(*id).and_then(|o| o.net))
                    .collect();
                nets.sort_unstable();
                nets.dedup();
                Component { objs, nets }
            })
            .collect();
        components.sort_by(|a, b| a.objs.cmp(&b.objs));
        let mut comp_of = HashMap::new();
        for (k, c) in components.iter().enumerate() {
            for id in &c.objs {
                comp_of.entry(*id).or_insert(k as u32);
            }
        }
        Connectivity {
            components,
            comp_of,
        }
    }

    /// The object standing for `net` in component `k`: the smallest member of
    /// the net, a pour only when it has no other there.
    pub fn first_of(&self, g: &GeomBoard, k: usize, net: NetId) -> Option<ObjId> {
        let of_net = |id: &&ObjId| g.get(**id).and_then(|o| o.net) == Some(net);
        let objs = &self.components[k].objs;
        let whole = |id: &&ObjId| g.get(**id).and_then(pour_part).is_none();
        let first = objs.iter().filter(of_net).find(whole);
        first.or_else(|| objs.iter().find(of_net)).copied()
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
    pub fn islands_per_net(&self) -> BTreeMap<NetId, Vec<usize>> {
        let mut m: BTreeMap<NetId, Vec<usize>> = Default::default();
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
    adj: HashMap<Node, Vec<Node>>,
    net_of: HashMap<Node, Option<NetId>>,
    members: HashMap<NetId, BTreeSet<ObjId>>,
    /// the pieces of every pour, and the number of the last one made
    pours: HashMap<ObjId, Pieces>,
    last_piece: Sub,
    /// (a, b, layer), a < b: touching copper of different nets
    short_pairs: BTreeSet<(ObjId, ObjId, LayerId)>,
    /// per net: the object standing for each piece, ascending (len = pieces)
    pieces: BTreeMap<NetId, Vec<ObjId>>,
    /// short keys touched and nets re-counted since the last
    /// [`OnlineConn::take_log`] (only while logging is on)
    log: Option<ConnLog>,
    /// component label of every node (components cross shorts)
    label: HashMap<Node, u32>,
    comps: HashMap<u32, Comp>,
    /// per net: the components holding a member of it
    net_comps: HashMap<NetId, BTreeSet<u32>>,
    next_comp: u32,
    /// work collected by the running update
    pend: Pending,
}

/// A node of the online graph: `(0, object)`, or `(piece, pour)` for every
/// piece of a pour. Whole objects sort first.
type Node = (Sub, ObjId);

/// One connected component of the online graph.
#[derive(Clone, Debug, Default)]
struct Comp {
    objs: HashSet<Node>,
    /// nodes that are whole objects, not pieces of a pour
    whole: usize,
    /// members per net (for the smallest member of the net in this component)
    nets: BTreeMap<NetId, BTreeSet<Node>>,
}

/// Component work of one update: components that lost a member or an edge
/// (with the nodes next to the loss as split seeds), nodes to (re-)insert,
/// edges that appeared between existing nodes, nets whose pieces changed.
#[derive(Clone, Debug, Default)]
struct Pending {
    seeds: BTreeMap<u32, Vec<Node>>,
    fresh: Vec<Node>,
    edges: Vec<(Node, Node)>,
    touched: BTreeSet<NetId>,
}

/// Touched short keys `(a, b, layer)` and re-counted nets.
type ConnLog = (Vec<(ObjId, ObjId, LayerId)>, Vec<NetId>);

/// Links found for a node: the node at the other end and the layer.
type Links = Vec<(Node, LayerId)>;

impl OnlineConn {
    /// Build from scratch (every object is "changed").
    pub fn full(g: &GeomBoard) -> Self {
        // one index self-join per layer (like `Connectivity::build`) instead
        // of a box query per object: big pour objects would query the board
        let mut c = OnlineConn::default();
        for o in g.iter() {
            c.renew_pour(g, o.id);
            let subs: Vec<Sub> = match c.pours.get(&o.id) {
                Some(p) => p.subs().collect(),
                None => vec![0],
            };
            for s in subs {
                c.net_of.insert((s, o.id), o.net);
                c.adj.insert((s, o.id), Vec::new());
            }
            if let Some(n) = o.net {
                c.members.entry(n).or_default().insert(o.id);
            }
        }
        let mut pairs: Vec<(Node, Node)> = Vec::new();
        for l in 0..g.n_layers {
            g.index.candidate_pairs(l, 0, |a, b| {
                let (a, b) = (a.min(b), a.max(b));
                let found = contacts(g, l, (a, c.pours.get(&a)), (b, c.pours.get(&b)));
                if !found.is_empty()
                    && crate::board::obj_shorts(g.get(a).unwrap(), g.get(b).unwrap())
                {
                    c.short_pairs.insert((a, b, l));
                }
                pairs.extend(found.into_iter().map(|(x, y)| ((x, a), (y, b))));
            });
        }
        for (id, p) in &c.pours {
            let all: Vec<usize> = (0..p.len()).collect();
            let joints = p.joints(g.core(*id, p.layer), &all);
            pairs.extend(joints.into_iter().map(|(x, y)| ((x, *id), (y, *id))));
        }
        pairs.sort_unstable();
        pairs.dedup();
        for (a, b) in pairs {
            c.adj.get_mut(&a).expect("node").push(b);
            c.adj.get_mut(&b).expect("node").push(a);
        }
        for v in c.adj.values_mut() {
            v.sort_unstable();
        }
        let mut ids: Vec<Node> = c.adj.keys().copied().collect();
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

    /// Read the pieces of `id` from `g`, when it is a pour: the chunks with
    /// new pieces and the numbers of the pieces that are gone.
    fn renew_pour(&mut self, g: &GeomBoard, id: ObjId) -> (Vec<usize>, Vec<Sub>) {
        let old = self.pours.remove(&id);
        let part = g.get(id).and_then(pour_part);
        let Some((l, part)) = part.and_then(|p| Some((p.layers.iter().next()?, p))) else {
            let gone = old.map(|p| p.subs().collect()).unwrap_or_default();
            return (Vec::new(), gone);
        };
        // copper of another net has other shorts: every piece is new
        let node = |p: &Pieces| p.subs().next().map(|s| (s, id));
        let net = old
            .as_ref()
            .and_then(node)
            .and_then(|n| self.net_of.get(&n));
        let keep = net == g.get(id).map(|o| &o.net);
        let mut next = self.last_piece + 1;
        let (p, fresh, mut gone) = Pieces::new(l, part, old.as_ref().filter(|_| keep), &mut next);
        self.last_piece = next - 1;
        if let Some(o) = old {
            let now: HashSet<Sub> = p.subs().collect();
            gone = o.subs().filter(|s| !now.contains(s)).collect();
        }
        self.pours.insert(id, p);
        (fresh, gone)
    }

    /// Links of the pieces of pour `id` in the chunks `fresh`.
    fn pour_links(&self, g: &GeomBoard, id: ObjId, fresh: &[usize]) -> HashMap<Node, Links> {
        let mut out: HashMap<Node, Links> = HashMap::new();
        let Some(p) = self.pours.get(&id) else {
            return out;
        };
        let l = p.layer;
        for s in fresh.iter().flat_map(|k| p.subs_of(*k)) {
            out.insert((s, id), Links::new());
        }
        let mut near: BTreeSet<ObjId> = BTreeSet::new();
        if l < g.n_layers {
            for bb in fresh.iter().filter_map(|k| p.bbox_of(*k)) {
                near.extend(g.index.query_box(l, bb).filter(|x| *x != id));
            }
        }
        for other in near {
            for (s, t) in contacts(g, l, (id, Some(p)), (other, self.pours.get(&other))) {
                if let Some(v) = out.get_mut(&(s, id)) {
                    v.push(((t, other), l));
                }
            }
        }
        for (s, t) in p.joints(g.core(id, l), fresh) {
            for (x, y) in [(s, t), (t, s)] {
                if let Some(v) = out.get_mut(&(x, id)) {
                    v.push(((y, id), l));
                }
            }
        }
        for v in out.values_mut() {
            v.sort_unstable();
            v.dedup();
        }
        out
    }

    /// Links of the whole object `id`.
    fn object_links(&self, g: &GeomBoard, id: ObjId) -> Links {
        let mut out = Links::new();
        let Some(o) = g.get(id) else { return out };
        for part in o.parts.iter().filter(|p| !p.npth) {
            let bb = part.core.bbox();
            for l in part.layers.iter().filter(|l| *l < g.n_layers) {
                for other in g.index.query_box(l, bb).filter(|x| *x != id) {
                    let found = contacts(g, l, (id, None), (other, self.pours.get(&other)));
                    out.extend(found.into_iter().map(|(_, t)| ((t, other), l)));
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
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
    /// A pour needs no boxes: its changed tiles are told by their copper.
    /// An object listed in both `changed` and `regions`, or no longer on the
    /// board, takes the full path.
    pub fn update_with_regions(
        &mut self,
        g: &GeomBoard,
        changed: &[ObjId],
        regions: &[(ObjId, Vec<BBox>)],
    ) -> Vec<NetId> {
        let mut ch: Vec<ObjId> = changed.to_vec();
        // objects known as a whole and still on the board with their net are
        // looked at in their boxes only
        let in_boxes = |c: &Self, id: ObjId| {
            let o = g.get(id).filter(|o| pour_part(o).is_none())?;
            (c.net_of.get(&(0, id)) == Some(&o.net)).then_some(o)
        };
        ch.extend(
            regions
                .iter()
                .map(|r| r.0)
                .filter(|id| in_boxes(self, *id).is_none()),
        );
        ch.sort_unstable();
        ch.dedup();
        self.update_edges(g, &ch);
        for (id, boxes) in regions {
            if ch.binary_search(id).is_ok() {
                continue;
            }
            let Some(o) = in_boxes(self, *id) else {
                continue;
            };
            // candidates: objects meeting a dirty box on a layer of the object
            let mut cand: BTreeSet<ObjId> = BTreeSet::new();
            for part in o.parts.iter().filter(|p| !p.npth) {
                for l in part.layers.iter().filter(|l| *l < g.n_layers) {
                    for bx in boxes {
                        cand.extend(g.index.query_box(l, bx.inflate(1)).filter(|x| x != id));
                    }
                }
            }
            let me: Node = (0, *id);
            for other in cand {
                let mut layers: Vec<LayerId> = Vec::new();
                let mut now: BTreeSet<Node> = BTreeSet::new();
                for part in o.parts.iter().filter(|p| !p.npth) {
                    for l in part.layers.iter().filter(|l| *l < g.n_layers) {
                        let c = contacts(g, l, (*id, None), (other, self.pours.get(&other)));
                        if !c.is_empty() {
                            layers.push(l);
                        }
                        now.extend(c.into_iter().map(|(_, t)| (t, other)));
                    }
                }
                let (a, b) = (id.min(&other), id.max(&other));
                let was: BTreeSet<Node> = self
                    .adj
                    .get(&me)
                    .into_iter()
                    .flatten()
                    .filter(|n| n.1 == other)
                    .copied()
                    .collect();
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
                for &n in was.symmetric_difference(&now) {
                    let has = now.contains(&n);
                    for (p, q) in [(me, n), (n, me)] {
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
                        self.pend.edges.push((me, n));
                    } else if let Some(&c) = self.label.get(&me) {
                        self.pend.seeds.entry(c).or_default().extend([me, n]);
                    }
                }
            }
        }
        self.finish()
    }

    /// Steps 1–2 of an update: edges, shorts and memberships of `changed`;
    /// nodes whose net or neighbours changed leave their component (it
    /// becomes a split candidate) and are queued for re-insertion. Of a pour
    /// only the pieces in tiles with new copper are changed.
    fn update_edges(&mut self, g: &GeomBoard, changed: &[ObjId]) {
        let mut objs: Vec<ObjId> = changed.to_vec();
        objs.sort_unstable();
        objs.dedup();
        // the nodes to drop, and those to put in
        let (mut ch, mut add): (Vec<Node>, Vec<Node>) = (Vec::new(), Vec::new());
        let mut tiles: Vec<(ObjId, Vec<usize>)> = Vec::new();
        for &id in &objs {
            if self.net_of.contains_key(&(0, id)) {
                ch.push((0, id));
            }
            let (fresh, gone) = self.renew_pour(g, id);
            ch.extend(gone.into_iter().map(|s| (s, id)));
            if let Some(p) = self.pours.get(&id) {
                add.extend(fresh.iter().flat_map(|k| p.subs_of(*k)).map(|s| (s, id)));
                tiles.push((id, fresh));
            } else if g.get(id).is_some() {
                add.push((0, id));
            }
        }
        ch.sort_unstable();
        add.sort_unstable();
        // 1. drop the old edges, shorts and memberships of the changed nodes.
        // The old neighbour lists are taken before any edge goes: removing a
        // changed node's edges also removes it from its neighbours' lists,
        // and a later changed neighbour must still see it – else a chain of
        // changed objects (pad – no-net fill – pad of a flipped component)
        // leaves with one-neighbour lists, seeds no split and the pieces on
        // either side stay joined (run 25, component flips).
        let snap: Vec<Vec<Node>> = ch
            .iter()
            .map(|n| self.adj.get(n).cloned().unwrap_or_default())
            .collect();
        // shorts of the changed objects: a short pair always is an edge (both
        // ends in each other's neighbour list), so the old lists find them all
        // – no sweep over every short on the board (run 33: that sweep was
        // ~80 % of a component flip's connectivity update)
        let mut cut: Vec<(ObjId, ObjId, LayerId)> = Vec::new();
        for (x, full) in ch.iter().zip(&snap) {
            for n in full {
                let (a, b) = (x.1.min(n.1), x.1.max(n.1));
                cut.extend(
                    self.short_pairs
                        .range((a, b, 0)..=(a, b, LayerId::MAX))
                        .copied(),
                );
            }
        }
        cut.sort_unstable();
        cut.dedup();
        for k in &cut {
            self.short_pairs.remove(k);
            if let Some(l) = self.log.as_mut() {
                l.0.push(*k);
            }
        }
        let mut old: HashMap<Node, (Option<NetId>, Vec<Node>)> = HashMap::new();
        for (&x, full) in ch.iter().zip(snap) {
            let nb = self.adj.remove(&x).unwrap_or_default();
            for n in &nb {
                if let Some(v) = self.adj.get_mut(n) {
                    if let Ok(k) = v.binary_search(&x) {
                        v.remove(k);
                    }
                }
            }
            let net = self.net_of.remove(&x).flatten();
            // a pour stays a member while it is on the board with its net
            if let Some(n) = net.filter(|n| g.get(x.1).and_then(|o| o.net) != Some(*n)) {
                if let Some(m) = self.members.get_mut(&n) {
                    m.remove(&x.1);
                }
            }
            old.insert(x, (net, full));
        }
        for &x in ch.iter().filter(|x| add.binary_search(x).is_err()) {
            let (net, nb) = old.remove(&x).unwrap_or_default();
            self.leave(x, net, nb);
        }
        // 2. new edges of the changed nodes still on the board
        let mut links: HashMap<Node, Links> = HashMap::new();
        for (id, fresh) in &tiles {
            links.extend(self.pour_links(g, *id, fresh));
        }
        for &x in &add {
            let id = x.1;
            let (onet, onb) = old.remove(&x).unwrap_or_default();
            let Some(o) = g.get(id) else { continue };
            self.net_of.insert(x, o.net);
            if let Some(n) = o.net {
                self.members.entry(n).or_default().insert(id);
            }
            self.adj.entry(x).or_default();
            let found = match x.0 {
                0 => self.object_links(g, id),
                _ => links.remove(&x).unwrap_or_default(),
            };
            for &(other, l) in &found {
                self.note_short(g, id, other.1, l);
                for (p, q) in [(x, other), (other, x)] {
                    let v = self.adj.entry(p).or_default();
                    if let Err(k) = v.binary_search(&q) {
                        v.insert(k, q);
                    }
                }
            }
            let mut nb: Vec<Node> = found.iter().map(|x| x.0).collect();
            nb.dedup();
            // same net, same neighbours, still labelled: the components stand
            if onet == o.net && onb == nb && self.label.contains_key(&x) {
                continue;
            }
            self.leave(x, onet, onb);
            self.pend.fresh.push(x);
        }
        // a short of a pour stands while any of its other pieces makes it
        for (a, b, l) in cut {
            for (p, q) in [(a, b), (b, a)] {
                let Some(ps) = self.pours.get(&p) else {
                    continue;
                };
                let touches = |s: Sub| self.adj.get(&(s, p)).is_some_and(|v| touches_obj(v, q));
                if ps.subs().any(touches) {
                    self.note_short(g, a, b, l);
                }
            }
        }
    }

    /// Enter the short of `a` and `b`, which touch on `l`, if it is one.
    fn note_short(&mut self, g: &GeomBoard, a: ObjId, b: ObjId, l: LayerId) {
        let (Some(x), Some(y)) = (g.get(a), g.get(b)) else {
            return;
        };
        if a != b && crate::board::obj_shorts(x, y) {
            let k = (a.min(b), a.max(b), l);
            self.short_pairs.insert(k);
            if let Some(lg) = self.log.as_mut() {
                lg.0.push(k);
            }
        }
    }

    fn new_comp(&mut self) -> u32 {
        self.next_comp += 1;
        self.comps.insert(self.next_comp, Comp::default());
        self.next_comp
    }

    /// Put `id` (net from `net_of`) into component `k`.
    fn attach(&mut self, id: Node, k: u32) {
        let net = self.net_of.get(&id).copied().flatten();
        let c = self.comps.get_mut(&k).expect("component");
        c.objs.insert(id);
        if id.0 == 0 {
            c.whole += 1;
            if c.whole == 1 {
                // the first copper that is no pour: the pours here count now
                self.pend.touched.extend(c.nets.keys());
            }
        }
        if let Some(n) = net {
            c.nets.entry(n).or_default().insert(id);
            self.net_comps.entry(n).or_default().insert(k);
            self.pend.touched.insert(n);
        }
        self.label.insert(id, k);
    }

    /// Take `id` (member of net `net`) out of its component, if any.
    fn detach(&mut self, id: Node, net: Option<NetId>) -> Option<u32> {
        let k = self.label.remove(&id)?;
        let c = self.comps.get_mut(&k).expect("component");
        c.objs.remove(&id);
        if id.0 == 0 {
            c.whole -= 1;
            if c.whole == 0 {
                self.pend.touched.extend(c.nets.keys());
            }
        }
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
    fn leave(&mut self, id: Node, net: Option<NetId>, nb: Vec<Node>) {
        if let Some(k) = self.detach(id, net) {
            if self.comps.contains_key(&k) && nb.len() > 1 {
                self.pend.seeds.entry(k).or_default().extend(nb);
            }
        }
    }

    /// Merge the components of `a` and `b` (small into large).
    fn union(&mut self, a: Node, b: Node) {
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
        if (bc.whole == 0) != (sc.whole == 0) {
            self.pend.touched.extend(bc.nets.keys());
        }
        bc.whole += sc.whole;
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
    fn split(&mut self, k: u32, seeds: Vec<Node>) {
        let mut s: Vec<Node> = seeds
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
        let mut queue: Vec<VecDeque<Node>> = s.iter().map(|x| VecDeque::from([*x])).collect();
        let mut nodes: Vec<Vec<Node>> = s.iter().map(|x| vec![*x]).collect();
        let mut owner: HashMap<Node, usize> = s.iter().enumerate().map(|(i, x)| (*x, i)).collect();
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
            let v = self.count_pieces(net);
            if v.is_empty() {
                self.pieces.remove(&net);
            } else {
                self.pieces.insert(net, v);
            }
        }
        if let Some(lg) = self.log.as_mut() {
            lg.1.extend(touched.iter().copied());
        }
        touched.into_iter().collect()
    }

    /// The object standing for each piece of `net`, ascending: its smallest
    /// member in the component, a pour only when there is no other. Pieces
    /// that reach pour copper only count as [`lonely_pours`] says.
    fn count_pieces(&self, net: NetId) -> Vec<ObjId> {
        let (mut out, mut lonely) = (Vec::new(), Vec::new());
        for k in self.net_comps.get(&net).into_iter().flatten() {
            let c = &self.comps[k];
            let Some(m) = c.nets.get(&net) else { continue };
            // whole objects sort first; piece numbers say nothing
            let whole = m.first().filter(|n| n.0 == 0).map(|n| n.1);
            if c.whole > 0 {
                out.extend(whole.or_else(|| m.iter().map(|n| n.1).min()));
            } else {
                let mut v: Vec<ObjId> = m.iter().map(|n| n.1).collect();
                v.sort_unstable();
                v.dedup();
                lonely.push(v);
            }
        }
        if !lonely.is_empty() {
            let mut known: HashMap<ObjId, bool> = HashMap::new();
            for id in lonely.iter().flatten() {
                known.entry(*id).or_insert_with(|| self.placed(*id));
            }
            out.extend(lonely_pours(lonely, |id| known[&id]).iter().map(|v| v[0]));
        }
        out.sort_unstable();
        out
    }

    /// Does a piece of pour `id` reach other copper than pours?
    fn placed(&self, id: ObjId) -> bool {
        let reaches = |s| {
            let k = self.label.get(&(s, id));
            k.and_then(|k| self.comps.get(k))
                .is_some_and(|c| c.whole > 0)
        };
        self.pours.get(&id).is_some_and(|p| p.subs().any(reaches))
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

    /// Open nets with the object standing for each of their pieces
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

    /// The object standing for each piece of `net` (ascending), if it has
    /// copper: the smallest one, a pour only when there is no other.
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

    /// The copper objects of `net` in each connected piece (pieces cross
    /// shorts), each list ascending; a pour is listed in every piece it has
    /// copper in.
    pub fn piece_members(&self, net: NetId) -> impl Iterator<Item = BTreeSet<ObjId>> + '_ {
        let ks = self.net_comps.get(&net).into_iter().flatten();
        ks.filter_map(move |k| self.comps.get(k).and_then(|c| c.nets.get(&net)))
            .map(|m| m.iter().map(|n| n.1).collect())
    }

    /// The nodes of `id`: the object, or the pieces of a pour.
    fn nodes_of(&self, id: ObjId) -> Vec<Node> {
        match self.pours.get(&id) {
            Some(p) => p.subs().map(|s| (s, id)).collect(),
            None => vec![(0, id)],
        }
    }

    /// Everything connected to `id` through touching copper, itself included
    /// (empty for an unknown object). From a pour: what any piece reaches.
    pub fn connected(&self, id: ObjId) -> BTreeSet<ObjId> {
        let nodes = self.nodes_of(id);
        let ks: BTreeSet<u32> = nodes
            .iter()
            .filter_map(|n| self.label.get(n).copied())
            .collect();
        ks.iter()
            .filter_map(|k| self.comps.get(k))
            .flat_map(|c| c.objs.iter().map(|n| n.1))
            .collect()
    }

    /// Objects touching `id` (sorted).
    pub fn neighbours(&self, id: ObjId) -> Vec<ObjId> {
        let nodes = self.nodes_of(id);
        let near = nodes.iter().filter_map(|n| self.adj.get(n)).flatten();
        let mut v: Vec<ObjId> = near.map(|n| n.1).filter(|x| *x != id).collect();
        v.sort_unstable();
        v.dedup();
        v
    }
}

/// Is a node of object `id` among `nodes`?
fn touches_obj(nodes: &[Node], id: ObjId) -> bool {
    nodes.iter().any(|n| n.1 == id)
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
