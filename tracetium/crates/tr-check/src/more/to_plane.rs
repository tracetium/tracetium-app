//! **SMD To Plane** (measured in RefEDA 26.10.1): the tracks from an SMD pad to its plane.

use super::*;

/// How a track goes on in the next one.
enum Joint {
    /// Outside every pad.
    Free,
    /// Only in these pads: it counts for the way from one of them alone.
    In(Vec<PadId>),
}

/// What the ways of the pads of one net on one layer have in common, found when a way first comes there.
#[derive(Default)]
struct Walk {
    next: HashMap<usize, Vec<(usize, Joint)>>,
    down: HashMap<usize, Vec<(u64, Pt)>>,
    /// Is there a way down anywhere on the tracks joined with this one, whatever the pads between them?
    leads: HashMap<usize, bool>,
}

impl Walk {
    fn look(&mut self, r: &Routed, i: usize, planes: &[u8]) {
        self.next.entry(i).or_insert_with(|| r.joints_of(i));
        self.down.entry(i).or_insert_with(|| r.ways_down(i, planes));
    }

    fn leads_down(&mut self, r: &Routed, i: usize, planes: &[u8]) -> bool {
        if let Some(known) = self.leads.get(&i) {
            return *known;
        }
        let (mut seen, mut open) = (HashSet::from([i]), vec![i]);
        let mut down = false;
        while let Some(i) = open.pop() {
            self.look(r, i, planes);
            down |= !self.down[&i].is_empty();
            open.extend(
                self.next[&i]
                    .iter()
                    .map(|n| n.0)
                    .filter(|j| seen.insert(*j)),
            );
        }
        self.leads.extend(seen.into_iter().map(|i| (i, down)));
        down
    }
}

impl Routed<'_> {
    fn is_track(&self, i: usize) -> bool {
        let q = &self.prims[i];
        q.arc.is_none() && !q.fill
    }

    /// The tracks whose copper touches `pad`.
    fn tracks_on_pad(&self, pad: &Pad, net: NetId, layer: u8) -> Vec<usize> {
        let Some(shape) = self.pad_shape(pad, layer) else {
            return Vec::new();
        };
        let near = self.near(net, layer, pad.bbox()).into_iter();
        near.map(|i| i as usize)
            .filter(|i| self.is_track(*i) && intersects(&shape, &self.copper_of(*i)))
            .collect()
    }

    fn copper_of(&self, i: usize) -> Shape {
        let q = &self.prims[i];
        Shape::Capsule {
            a: q.a,
            b: q.b,
            hw: q.hw + TOL,
        }
    }

    /// Two tracks are joined where one ends on the other or their centre lines cross; a joint in another SMD pad than
    /// the one the way starts from does not count.
    fn joint(&self, i: usize, j: usize) -> Option<Joint> {
        let (q, o) = (&self.prims[i], &self.prims[j]);
        let reach = (q.hw + o.hw + TOL) as f64;
        let ends = [
            (q.a, q.hw, o),
            (q.b, q.hw, o),
            (o.a, o.hw, q),
            (o.b, o.hw, q),
        ];
        let mut ends = ends.iter().filter(|(p, _, other)| other.d(*p) <= reach);
        let mut end = ends.next();
        if end.is_none() {
            return tr_geom::dist::segs_intersect(q.a, q.b, o.a, o.b).then_some(Joint::Free);
        }
        let mut alone = Vec::new();
        while let Some((p, hw, _)) = end {
            let mut pads = self.pads_at(q.net, q.layer, *p, *hw);
            match (pads.next(), pads.next()) {
                (None, _) => return Some(Joint::Free),
                (Some(pad), None) => alone.push(pad.id),
                // in two pads: one of them is always another
                (Some(_), Some(_)) => {}
            }
            end = ends.next();
        }
        (!alone.is_empty()).then_some(Joint::In(alone))
    }

    /// The tracks joined with track `i`.
    fn joints_of(&self, i: usize) -> Vec<(usize, Joint)> {
        let q = &self.prims[i];
        let bb = Rect::new(q.a, q.b).inflate(q.hw + TOL);
        let near = self.near(q.net, q.layer, bb).into_iter();
        near.map(|j| j as usize)
            .filter(|j| *j != i && self.is_track(*j))
            .filter_map(|j| Some((j, self.joint(i, j)?)))
            .collect()
    }

    /// The vias and through-hole pads on track `i` that reach a plane of the net: id and position.
    fn ways_down(&self, i: usize, planes: &[u8]) -> Vec<(u64, Pt)> {
        let q = &self.prims[i];
        let bb = Rect::new(q.a, q.b).inflate(q.hw + TOL);
        let vias = self.vias_near(q.net, bb).filter(|v| {
            let land = v.diameter_on(q.layer).map(|d| d.max(v.hole) / 2);
            planes.iter().any(|l| v.spans(*l))
                && land.is_some_and(|r| q.d(v.position) <= (r + q.hw + TOL) as f64)
        });
        let track = self.copper_of(i);
        let pads = self.pads_near(q.net, bb).filter(|p| {
            !p.is_smd()
                && p.hole.as_ref().is_none_or(|h| h.plated)
                && p.bbox().intersects(&bb)
                && (self.pad_shape(p, q.layer)).is_some_and(|s| intersects(&s, &track))
        });
        vias.map(|v| (v.id.0, v.position))
            .chain(pads.map(|p| (p.id.0, p.position)))
            .collect()
    }

    /// The shortest way along whole tracks from `pad` to copper that reaches one of `planes`: length and its object.
    fn way_to_plane(
        &self,
        pad: &Pad,
        net: NetId,
        layer: u8,
        planes: &[u8],
        walk: &mut Walk,
    ) -> Option<(Coord, u64)> {
        let shape = self.pad_shape(pad, layer);
        let mut vias = self.vias_near(net, pad.bbox().inflate(TOL));
        let on_pad = vias.find(|v| {
            let land = v.diameter_on(layer).map(|d| Shape::Circle {
                c: v.position,
                r: d.max(v.hole) / 2 + TOL,
            });
            planes.iter().any(|l| v.spans(*l))
                && (shape.as_ref().zip(land)).is_some_and(|(pad, via)| intersects(pad, &via))
        });
        if let Some(v) = on_pad {
            return Some((0, v.id.0));
        }
        let ends = self.ends_in_pad(pad, net, layer);
        let mut best: Option<(Coord, u64)> = None;
        let mut heap: BinaryHeap<std::cmp::Reverse<(Coord, usize, bool)>> = BinaryHeap::new();
        let mut leads = false;
        for i in self.tracks_on_pad(pad, net, layer) {
            leads |= walk.leads_down(self, i, planes);
            heap.push(std::cmp::Reverse((
                self.prims[i].len.round() as Coord,
                i,
                true,
            )));
        }
        if !leads {
            return None;
        }
        let mut done: HashSet<usize> = HashSet::new();
        while let Some(std::cmp::Reverse((cost, i, first))) = heap.pop() {
            if !done.insert(i) {
                continue;
            }
            let q = &self.prims[i];
            walk.look(self, i, planes);
            for (id, at) in walk.down[&i].iter().copied() {
                // a via on the first track counts where it is, from the end of the track in the pad
                let part = ends
                    .iter()
                    .filter(|(e, _)| first && *e == i)
                    .map(|(_, a)| dist(if *a { q.a } else { q.b }, at).round() as Coord)
                    .min();
                let len = part.map_or(cost, |p| p.min(cost));
                if best.is_none_or(|b| len < b.0) {
                    best = Some((len, id));
                }
            }
            // nothing beyond this track is shorter; a via on another first track still may be
            if best.is_some_and(|b| b.0 <= cost) {
                continue;
            }
            for (j, joint) in &walk.next[&i] {
                let joined = match joint {
                    Joint::Free => true,
                    Joint::In(pads) => pads.contains(&pad.id),
                };
                if joined && !done.contains(j) {
                    let more = self.prims[*j].len.round() as Coord;
                    heap.push(std::cmp::Reverse((cost.saturating_add(more), *j, false)));
                }
            }
        }
        best
    }
}

/// For every SMD pad whose net has a plane layer in the stack-up, the length of the shortest way along the tracks of
/// its layer to a via or through-hole pad of the net that reaches a plane layer of the net. Violation when longer than
/// the rule's distance, or when there is no such way.
///
/// The length is the sum of the whole tracks on the way, also where the next one branches off the middle; only a via on
/// the first track counts from the end of that track in the pad (on a later track: UNVERIFIED). A track that passes
/// over the pad is on the way too, tracks that cross are joined, a joint in another SMD pad is none, and an arc or a
/// fill does not count. A via in the pad or touching it always passes.
pub(crate) fn smd_to_plane(c: &Ctx, r: &Routed) -> Vec<Violation> {
    let mut out = Vec::new();
    if r.planes.is_empty() {
        return out;
    }
    let mut walks: HashMap<(NetId, u8), Walk> = HashMap::new();
    for pad in r.board.pads().iter() {
        let (
            Some(net),
            PadStack::Smd {
                layer: Layer::Copper(layer),
                ..
            },
        ) = (pad.net, &pad.stack)
        else {
            continue;
        };
        let layer = *layer;
        let Some(planes) = r.planes.get(&net) else {
            continue;
        };
        let Some(rule) = model_rule(c, &RuleType::SmdToPlane, pad.id.0) else {
            continue;
        };
        let RuleKind::SmdToPlane { distance } = rule.kind else {
            continue;
        };
        let walk = walks.entry((net, layer)).or_default();
        let best = r.way_to_plane(pad, net, layer, planes, walk);
        let on = c.layer_text(Some(Layer::Copper(layer)));
        let v = match best {
            Some((len, _)) if len <= distance + TOL => continue,
            Some((len, via)) => {
                let (len_s, dist_s) = mm_pair(len, distance);
                make(
                    c,
                    RuleType::SmdToPlane,
                    ViolationKind::SmdToPlane,
                    rule,
                    layer,
                    &[pad.id.0, via],
                    Some(len),
                    Some(distance),
                    pad.position,
                    Some(net),
                    format!(
                        "SMD To Plane: {len_s} > {dist_s} of track from {} to {}, which reaches the plane{on}",
                        c.text(pad.id.0),
                        c.text(via)
                    ),
                )
            }
            None => make(
                c,
                RuleType::SmdToPlane,
                ViolationKind::SmdToPlane,
                rule,
                layer,
                &[pad.id.0],
                None,
                Some(distance),
                pad.position,
                Some(net),
                format!(
                    "SMD To Plane: {} has no track to a via that reaches the plane of its net (arcs, fills and other SMD pads do not count){on}",
                    c.text(pad.id.0)
                ),
            ),
        };
        out.push(v);
    }
    out
}
