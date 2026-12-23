//! Connection lines ("ratsnest"): for every net that is still in several
//! copper pieces, the shortest set of straight lines that would join the
//! pieces – what is left to route.
//!
//! Built on the touch model of [`crate::conn`] (the same pieces the
//! "Un-Routed Net" check counts): a net in `N` pieces gets exactly `N − 1`
//! lines, the minimum spanning tree over its pieces where the distance of two
//! pieces is the shortest distance between a node of one and a node of the
//! other (routing topology "Shortest").
//!
//! Nodes are the points a line may end on: the centre of a pad or via and
//! both ends of a track or arc. Area copper (fill, region, pour) has no node
//! of its own; a piece made of fills / regions only is represented by one
//! point of its outline. A piece that is nothing but pour copper (an island
//! of a pour that reaches no pad, via or track – dead copper) gets no line:
//! it is not something to route to, a repour removes or connects it. Such a
//! net has fewer lines than the piece count of the un-routed check says.

use crate::board::{GeomBoard, Kind, Obj};
use crate::conn::OnlineConn;
use crate::index::ObjId;
use crate::shape::{Pt, Shape};
use std::collections::BTreeMap;
use tr_model::NetId;

/// A point a connection line may end on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Node {
    pub at: Pt,
    pub obj: ObjId,
}

/// One connection line of a net: from node `a` (object `obj_a`) to node `b`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub net: NetId,
    pub a: Pt,
    pub b: Pt,
    pub obj_a: ObjId,
    pub obj_b: ObjId,
}

impl Line {
    /// Squared length (exact).
    pub fn len2(&self) -> i128 {
        dist2(self.a, self.b)
    }
    /// Length in internal units.
    pub fn len(&self) -> f64 {
        (self.len2() as f64).sqrt()
    }
}

#[inline]
fn dist2(a: Pt, b: Pt) -> i128 {
    let (dx, dy) = ((a.x - b.x) as i128, (a.y - b.y) as i128);
    dx * dx + dy * dy
}

fn centre(s: &Shape) -> Pt {
    match s {
        Shape::Circle { c, .. }
        | Shape::Rect { c, .. }
        | Shape::Octagon { c, .. }
        | Shape::Arc { c, .. } => *c,
        Shape::Capsule { a, b, .. } => Pt::new((a.x + b.x) / 2, (a.y + b.y) / 2),
        Shape::Polygon(_) => {
            let b = s.bbox();
            Pt::new((b.min.x + b.max.x) / 2, (b.min.y + b.max.y) / 2)
        }
    }
}

/// End points of an arc centre line.
fn arc_ends(c: Pt, radius: i64, start_deg: f64, sweep_deg: f64) -> [Pt; 2] {
    let at = |deg: f64| {
        let (s, co) = deg.to_radians().sin_cos();
        Pt::new(
            c.x + (radius as f64 * co).round() as i64,
            c.y + (radius as f64 * s).round() as i64,
        )
    };
    [at(start_deg), at(start_deg + sweep_deg)]
}

/// The nodes of one object (see the module text); empty for area copper.
pub fn nodes_of(o: &Obj, out: &mut Vec<Node>) {
    // the land of a pad / via; a drill-only object still has its centre
    let part = o.parts.iter().find(|p| !p.hole).or(o.parts.first());
    let Some(part) = part else { return };
    let mut push = |at: Pt| out.push(Node { at, obj: o.id });
    match (o.kind, &part.shape) {
        (Kind::Pad | Kind::Via, s) => push(centre(s)),
        (Kind::Track | Kind::Arc, Shape::Capsule { a, b, .. }) => {
            push(*a);
            push(*b);
        }
        (
            Kind::Track | Kind::Arc,
            Shape::Arc {
                c,
                radius,
                start_deg,
                sweep_deg,
                ..
            },
        ) => {
            let [a, b] = arc_ends(*c, *radius, *start_deg, *sweep_deg);
            push(a);
            push(b);
        }
        (Kind::Track | Kind::Arc, s) => push(centre(s)),
        (Kind::Fill | Kind::Region | Kind::Pour | Kind::Text, _) => {}
    }
}

/// The point standing for area copper when its piece has no node: the first
/// outline vertex of a polygon, the centre of anything else.
fn area_point(o: &Obj) -> Option<Node> {
    let part = o.parts.iter().find(|p| !p.hole).or(o.parts.first())?;
    let at = match &part.shape {
        Shape::Polygon(p) => p
            .outer
            .first()
            .copied()
            .unwrap_or_else(|| centre(&part.shape)),
        s => centre(s),
    };
    Some(Node { at, obj: o.id })
}

/// The pieces of `net` as node lists: one entry per connected copper piece
/// holding a member of the net (pieces cross shorts, exactly like
/// [`OnlineConn::islands`]) – except pieces of pour copper alone –, ordered
/// by the smallest member of the piece; nodes sorted, each point once per
/// piece.
pub fn net_pieces(g: &GeomBoard, conn: &OnlineConn, net: NetId) -> Vec<Vec<Node>> {
    // piece label -> (smallest member, nodes, first fill / region member)
    let mut by: BTreeMap<u32, (ObjId, Vec<Node>, Option<ObjId>)> = BTreeMap::new();
    for id in conn.members(net) {
        let Some(label) = conn.piece_of(id) else {
            continue;
        };
        let e = by.entry(label).or_insert((id, Vec::new(), None));
        e.0 = e.0.min(id);
        let Some(o) = g.get(id) else { continue };
        let before = e.1.len();
        nodes_of(o, &mut e.1);
        // pour copper never stands for a piece (see the module text)
        if e.1.len() == before && o.kind != Kind::Pour && e.2.is_none_or(|a| id < a) {
            e.2 = Some(id);
        }
    }
    let mut pieces: Vec<(ObjId, Vec<Node>)> = by
        .into_values()
        .filter_map(|(first, mut nodes, area)| {
            if nodes.is_empty() {
                nodes.extend(area.and_then(|a| g.get(a)).and_then(area_point));
            }
            nodes.sort_unstable();
            nodes.dedup_by_key(|n| n.at);
            (!nodes.is_empty()).then_some((first, nodes))
        })
        .collect();
    pieces.sort_unstable_by_key(|p| p.0);
    pieces.into_iter().map(|p| p.1).collect()
}

/// Minimum spanning tree over `pieces` (node lists): `pieces.len() − 1`
/// lines, each the shortest node-to-node link between the tree built so far
/// and a piece outside it (Prim; equal distances resolve to the earlier
/// piece / node, so the result is deterministic). O(n²) in the node count.
pub fn mst(net: NetId, pieces: &[Vec<Node>]) -> Vec<Line> {
    if pieces.len() < 2 {
        return Vec::new();
    }
    // flat node table
    let mut nodes: Vec<Node> = Vec::new();
    let mut piece_of: Vec<u32> = Vec::new();
    let mut span: Vec<(usize, usize)> = Vec::with_capacity(pieces.len());
    for (k, p) in pieces.iter().enumerate() {
        span.push((nodes.len(), nodes.len() + p.len()));
        nodes.extend_from_slice(p);
        piece_of.extend(std::iter::repeat_n(k as u32, p.len()));
    }
    let n = nodes.len();
    let mut in_tree = vec![false; pieces.len()];
    // per outside node: (squared distance to the tree, tree node)
    let mut best: Vec<(i128, u32)> = vec![(i128::MAX, 0); n];
    let mut lines = Vec::with_capacity(pieces.len() - 1);
    let absorb = |k: usize, in_tree: &mut [bool], best: &mut [(i128, u32)]| {
        in_tree[k] = true;
        for t in span[k].0..span[k].1 {
            let at = nodes[t].at;
            for u in 0..n {
                if in_tree[piece_of[u] as usize] {
                    continue;
                }
                let d = dist2(at, nodes[u].at);
                if d < best[u].0 {
                    best[u] = (d, t as u32);
                }
            }
        }
    };
    absorb(0, &mut in_tree, &mut best);
    for _ in 1..pieces.len() {
        let mut pick: Option<usize> = None;
        for u in 0..n {
            if !in_tree[piece_of[u] as usize] && pick.is_none_or(|p| best[u].0 < best[p].0) {
                pick = Some(u);
            }
        }
        let Some(u) = pick else { break };
        let t = best[u].1 as usize;
        lines.push(Line {
            net,
            a: nodes[t].at,
            b: nodes[u].at,
            obj_a: nodes[t].obj,
            obj_b: nodes[u].obj,
        });
        absorb(piece_of[u] as usize, &mut in_tree, &mut best);
    }
    lines
}

/// The connection lines of `net` (empty when it is in one piece or has no copper).
pub fn net_lines(g: &GeomBoard, conn: &OnlineConn, net: NetId) -> Vec<Line> {
    if conn.islands(net).is_none_or(|p| p.len() < 2) {
        return Vec::new();
    }
    let pieces = net_pieces(g, conn, net);
    mst(net, &pieces)
}

/// The connection lines of every net, by net.
pub fn all_lines(g: &GeomBoard, conn: &OnlineConn) -> BTreeMap<NetId, Vec<Line>> {
    conn.open_islands()
        .map(|(n, _)| n)
        .collect::<Vec<_>>()
        .into_iter()
        .map(|n| (n, net_lines(g, conn, n)))
        .filter(|(_, l)| !l.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::LayerMask;
    use crate::shape::*;

    fn pad(id: ObjId, l: u8, at: (i64, i64), net: u64) -> Obj {
        Obj::single(
            id,
            Kind::Pad,
            LayerMask::single(l),
            Some(NetId(net)),
            Shape::Circle {
                c: Pt::new(at.0 * MM, at.1 * MM),
                r: 400 * UM,
            },
        )
    }
    fn trk(id: ObjId, l: u8, a: (i64, i64), b: (i64, i64), net: u64) -> Obj {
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
    fn board(objs: Vec<Obj>) -> (GeomBoard, OnlineConn) {
        let g = GeomBoard::new(
            2,
            BBox {
                min: Pt::new(-10 * MM, -10 * MM),
                max: Pt::new(100 * MM, 100 * MM),
            },
            objs,
        );
        let c = OnlineConn::full(&g);
        (g, c)
    }
    fn p(x: i64, y: i64) -> Pt {
        Pt::new(x * MM, y * MM)
    }

    #[test]
    fn two_pads_one_line_three_pads_two_shortest() {
        let (g, c) = board(vec![
            pad(1, 0, (0, 0), 1),
            pad(2, 0, (10, 0), 1),
            pad(3, 0, (13, 0), 1),
            pad(4, 0, (0, 5), 2),
            pad(5, 0, (0, 9), 2),
        ]);
        let l = net_lines(&g, &c, NetId(1));
        assert_eq!(l.len(), 2);
        // Prim from the piece of pad 1: 1 -> 2 (10 mm), then 2 -> 3 (3 mm); never 1 -> 3
        assert_eq!(
            (l[0].a, l[0].b, l[0].obj_a, l[0].obj_b),
            (p(0, 0), p(10, 0), 1, 2)
        );
        assert_eq!((l[1].a, l[1].b), (p(10, 0), p(13, 0)));
        let all = all_lines(&g, &c);
        assert_eq!(all.len(), 2);
        assert_eq!(all[&NetId(2)].len(), 1);
    }

    #[test]
    fn routed_net_has_no_line_and_a_gap_ends_on_the_track_end() {
        // pad 1 --track-- (8,0)   gap   pad 2 at (10,0)
        let (mut g, mut c) = board(vec![
            pad(1, 0, (0, 0), 1),
            trk(3, 0, (0, 0), (8, 0), 1),
            pad(2, 0, (10, 0), 1),
        ]);
        let l = net_lines(&g, &c, NetId(1));
        assert_eq!(l.len(), 1);
        assert_eq!(
            (l[0].a, l[0].b, l[0].obj_a, l[0].obj_b),
            (p(8, 0), p(10, 0), 3, 2)
        );
        // close the gap
        g.upsert(trk(4, 0, (8, 0), (10, 0), 1));
        let touched = c.update(&g, &[4]);
        assert_eq!(touched, vec![NetId(1)]);
        assert!(net_lines(&g, &c, NetId(1)).is_empty());
        // remove it again
        g.remove(4);
        c.update(&g, &[4]);
        assert_eq!(net_lines(&g, &c, NetId(1)).len(), 1);
    }

    #[test]
    fn a_via_joins_the_layers_and_other_layers_do_not_touch() {
        let via = Obj::single(
            9,
            Kind::Via,
            LayerMask::all(2),
            Some(NetId(1)),
            Shape::Circle {
                c: p(5, 0),
                r: 300 * UM,
            },
        );
        let objs = vec![
            pad(1, 0, (0, 0), 1),
            trk(3, 0, (0, 0), (5, 0), 1),
            trk(4, 1, (5, 0), (10, 0), 1),
            pad(2, 1, (10, 0), 1),
        ];
        let (g, c) = board(objs.clone());
        // without the via: top piece and bottom piece
        let l = net_lines(&g, &c, NetId(1));
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].len2(), 0, "the two track ends coincide in plan view");
        let mut with = objs;
        with.push(via);
        let (g, c) = board(with);
        assert!(net_lines(&g, &c, NetId(1)).is_empty());
    }

    #[test]
    fn area_copper_joins_pads_and_has_no_node_of_its_own() {
        let sq = |x0: i64, y0: i64, x1: i64, y1: i64| Poly {
            outer: vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)],
            holes: vec![],
        };
        let pour = Obj::single(
            7,
            Kind::Pour,
            LayerMask::single(0),
            Some(NetId(1)),
            Shape::Polygon(sq(-1, -1, 11, 1)),
        );
        let (g, c) = board(vec![
            pad(1, 0, (0, 0), 1),
            pad(2, 0, (10, 0), 1),
            pour.clone(),
            pad(3, 0, (30, 0), 1),
        ]);
        let l = net_lines(&g, &c, NetId(1));
        assert_eq!(l.len(), 1, "pads 1 and 2 sit on the pour");
        assert_eq!((l[0].a, l[0].b), (p(10, 0), p(30, 0)));
        // a region alone is a piece: the line ends on a point of its outline
        let lone = Obj::single(
            8,
            Kind::Region,
            LayerMask::single(0),
            Some(NetId(1)),
            Shape::Polygon(sq(40, 40, 50, 50)),
        );
        let (g, c) = board(vec![pad(1, 0, (0, 0), 1), lone.clone()]);
        let l = net_lines(&g, &c, NetId(1));
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].a, l[0].b, l[0].obj_b), (p(0, 0), p(40, 40), 8));
        // an island of pour copper that reaches nothing is dead copper, not a target: no line although the
        // net is in two pieces for the un-routed check
        let dead = Obj {
            kind: Kind::Pour,
            ..lone
        };
        let (g, c) = board(vec![pad(1, 0, (0, 0), 1), dead]);
        assert_eq!(c.opens(), vec![(NetId(1), 2)]);
        assert!(net_lines(&g, &c, NetId(1)).is_empty());
    }

    #[test]
    fn a_short_is_one_piece_for_both_nets_like_the_unrouted_check() {
        // net 1: pad 1 and pad 2 joined only through a track of net 2 (a short): the pieces cross shorts, so
        // net 1 is "in one piece" for the un-routed check and gets no line – the short is reported instead
        let (g, c) = board(vec![
            pad(1, 0, (0, 0), 1),
            pad(2, 0, (10, 0), 1),
            trk(3, 0, (0, 0), (10, 0), 2),
        ]);
        assert!(c.opens().is_empty());
        assert!(net_lines(&g, &c, NetId(1)).is_empty());
        assert_eq!(c.short_pairs().len(), 2);
    }

    /// Brute-force MST length over pieces (Kruskal on all node pairs).
    fn brute(pieces: &[Vec<Node>]) -> f64 {
        let mut edges: Vec<(i128, usize, usize)> = Vec::new();
        for i in 0..pieces.len() {
            for j in i + 1..pieces.len() {
                let d = pieces[i]
                    .iter()
                    .flat_map(|a| pieces[j].iter().map(move |b| dist2(a.at, b.at)))
                    .min()
                    .unwrap();
                edges.push((d, i, j));
            }
        }
        edges.sort_unstable();
        let mut dsu: Vec<usize> = (0..pieces.len()).collect();
        fn find(d: &mut [usize], mut x: usize) -> usize {
            while d[x] != x {
                d[x] = d[d[x]];
                x = d[x];
            }
            x
        }
        let mut total = 0.0;
        for (d, i, j) in edges {
            let (a, b) = (find(&mut dsu, i), find(&mut dsu, j));
            if a != b {
                dsu[a] = b;
                total += (d as f64).sqrt();
            }
        }
        total
    }

    #[test]
    fn random_boards_lines_are_a_minimum_spanning_tree_over_the_pieces() {
        use crate::synth::{generate, GenSpec};
        for seed in [3u64, 11, 29] {
            let s = generate(&GenSpec {
                n_layers: 2,
                size: 40 * MM,
                pads: 300,
                tracks: 500,
                vias: 40,
                nets: 40,
                seed,
            });
            let g = crate::model::from_model(&s.board);
            let c = OnlineConn::full(&g);
            let mut seen = 0;
            for net in s.board.nets().iter().map(|n| n.id) {
                let pieces = net_pieces(&g, &c, net);
                let want = c.islands(net).map_or(0, |p| p.len());
                assert_eq!(pieces.len(), want, "seed {seed} net {net:?}: pieces");
                let lines = net_lines(&g, &c, net);
                assert_eq!(
                    lines.len(),
                    want.saturating_sub(1),
                    "seed {seed} net {net:?}: lines = pieces - 1"
                );
                // every line joins two different pieces, and together they join all of them
                let piece_at = |obj: ObjId, at: Pt| {
                    pieces
                        .iter()
                        .position(|p| p.iter().any(|n| n.obj == obj && n.at == at))
                        .unwrap()
                };
                let mut dsu: Vec<usize> = (0..pieces.len()).collect();
                for l in &lines {
                    let (a, b) = (piece_at(l.obj_a, l.a), piece_at(l.obj_b, l.b));
                    assert_ne!(a, b);
                    let (mut ra, mut rb) = (a, b);
                    while dsu[ra] != ra {
                        ra = dsu[ra];
                    }
                    while dsu[rb] != rb {
                        rb = dsu[rb];
                    }
                    assert_ne!(ra, rb, "seed {seed} net {net:?}: a line closes a loop");
                    dsu[ra] = rb;
                }
                let total: f64 = lines.iter().map(|l| l.len()).sum();
                let want_len = brute(&pieces);
                assert!(
                    (total - want_len).abs() <= 1e-6 * want_len.max(1.0),
                    "seed {seed} net {net:?}: {total} vs {want_len}"
                );
                seen += lines.len();
            }
            assert!(
                seen > 20,
                "seed {seed}: the board must have open nets ({seen})"
            );
        }
    }
}
