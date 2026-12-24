//! `Connections6`: the connection lines between the lands of a net that copper does not join yet (Q-438). A record of
//! 47 bytes has a net, two points and their layers, and names no pad. The reference tool 26.10.1 shows on opening
//! exactly the lines of the stream and computes them anew only on demand (measured), so a removed component must take
//! its lines along, or they end in an empty place, and the lands it joined get a line between them, or an open
//! connection is not seen.
use crate::pcbdoc::SourceMap;
use crate::pcbwrite_remove::{find, find_mut, set_header, shift, text_frames, Removal};
use std::collections::{BTreeMap, HashSet};
use tr_model::units::to_refeda;
use tr_model::{Board, ComponentId, NetId, Point};

pub(crate) const STREAM: &str = "Connections6";

// offsets in a record, after its length
const NET: usize = 3;
/// Two points (x, y as i32), then per point its layer byte, and after one more field its long layer code.
const POINTS: [usize; 2] = [13, 21];
const LAYERS: [usize; 2] = [29, 30];
const LONG_LAYERS: [usize; 2] = [35, 39];
const LEN: usize = 43;
const NO_NET: u16 = 0xffff;

/// A point of a net (its index in the file) in units of the file.
pub(crate) type NetPoint = (usize, [i32; 2]);

/// One end of a line, with its layers.
#[derive(Clone, Copy)]
struct End {
    at: [i32; 2],
    layer: u8,
    long_layer: [u8; 4],
}

fn i32_at(b: &[u8], at: usize) -> i32 {
    i32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// `body` has at least [`LEN`] bytes.
fn end(body: &[u8], k: usize) -> End {
    let (p, l) = (POINTS[k], LONG_LAYERS[k]);
    End {
        at: [i32_at(body, p), i32_at(body, p + 4)],
        layer: body[LAYERS[k]],
        long_layer: [body[l], body[l + 1], body[l + 2], body[l + 3]],
    }
}

fn set_end(body: &mut [u8], k: usize, e: End) {
    let (p, l) = (POINTS[k], LONG_LAYERS[k]);
    body[p..p + 4].copy_from_slice(&e.at[0].to_le_bytes());
    body[p + 4..p + 8].copy_from_slice(&e.at[1].to_le_bytes());
    body[LAYERS[k]] = e.layer;
    body[l..l + 4].copy_from_slice(&e.long_layer);
}

fn bodies(data: &[u8]) -> Option<Vec<&[u8]>> {
    let frames = text_frames(data, STREAM).ok()?;
    let bodies: Vec<&[u8]> = frames.iter().map(|&(s, e)| &data[s + 4..e]).collect();
    bodies.iter().all(|b| b.len() >= LEN).then_some(bodies)
}

pub(crate) fn readable(data: &[u8]) -> bool {
    bodies(data).is_some()
}

/// Where lines may end on the lands of the components `gone`, except where something else of the same net is too.
pub(crate) fn ends_of(b: &Board, map: &SourceMap, gone: &[ComponentId]) -> HashSet<NetPoint> {
    let nets: BTreeMap<NetId, usize> = (map.nets.iter().enumerate())
        .map(|(ix, n)| (*n, ix))
        .collect();
    let pads = (b.pads().iter()).map(|p| (p.component, p.net, vec![p.position]));
    let vias = (b.vias().iter()).map(|v| (v.component, v.net, vec![v.position]));
    let tracks = (b.tracks().iter()).map(|t| (t.component, t.net, vec![t.start, t.end]));
    let (mut going, mut staying) = (HashSet::new(), HashSet::new());
    for (component, net, points) in pads.chain(vias).chain(tracks) {
        let Some(net) = net.and_then(|n| nets.get(&n)) else {
            continue;
        };
        let goes = component.is_some_and(|c| gone.contains(&c));
        let set = if goes { &mut going } else { &mut staying };
        set.extend(points.iter().filter_map(|p| Some((*net, in_file(*p)?))));
    }
    going.difference(&staying).copied().collect()
}

fn in_file(p: Point) -> Option<[i32; 2]> {
    let of = |v| i32::try_from(to_refeda(v)).ok();
    Some([of(p.x)?, of(p.y)?])
}

/// Drop the lines of the removed nets and components, join what the removed lands joined, and renumber the nets.
pub(crate) fn remove(streams: &mut [(String, Vec<u8>)], rm: &Removal) -> crate::Result<()> {
    let key = format!("{STREAM}/Data");
    let Some(data) = find(streams, &key) else {
        return Ok(());
    };
    let bodies = bodies(data)
        .ok_or_else(|| crate::Error::Format(format!("{STREAM}: a record cannot be read")))?;
    let mut kept: Vec<Vec<u8>> = Vec::new();
    let mut islands = Islands::default();
    for body in bodies {
        let old = u16::from_le_bytes([body[NET], body[NET + 1]]);
        let mut body = body.to_vec();
        let net = usize::from(old);
        if old != NO_NET {
            let Some(new) = shift(&rm.nets, net) else {
                continue;
            };
            body[NET..NET + 2].copy_from_slice(&(new as u16).to_le_bytes());
        }
        let ends = [end(&body, 0), end(&body, 1)];
        match ends.map(|e| rm.line_ends.contains(&(net, e.at))) {
            [false, false] => kept.push(body),
            [true, true] => islands.join((net, ends[0].at), (net, ends[1].at)),
            [gone, _] => {
                let (gone, stays) = if gone { (0, 1) } else { (1, 0) };
                islands.add((net, ends[gone].at), ends[stays], body);
            }
        }
    }
    kept.extend(islands.lines());
    let mut out = Vec::with_capacity(kept.len() * (LEN + 4));
    for body in &kept {
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
    }
    if let Some(d) = find_mut(streams, &key) {
        *d = out;
    }
    set_header(streams, STREAM, kept.len());
    Ok(())
}

/// The removed lands that lines joined with each other, and the ends of the lines from them to lands that stay. The
/// lines of a net are a tree, so without the removed lands nothing joins these ends.
#[derive(Default)]
struct Islands {
    /// Removed land → its island.
    of: BTreeMap<NetPoint, usize>,
    /// Per island the ends that stay, and a record of its net.
    ends: Vec<(Vec<End>, Vec<u8>)>,
}

impl Islands {
    fn island(&mut self, land: NetPoint) -> usize {
        let next = self.ends.len();
        let k = *self.of.entry(land).or_insert(next);
        if k == next {
            self.ends.push(Default::default());
        }
        k
    }

    fn join(&mut self, a: NetPoint, b: NetPoint) {
        let (a, b) = (self.island(a), self.island(b));
        if a == b {
            return;
        }
        let (ends, record) = std::mem::take(&mut self.ends[b]);
        self.ends[a].0.extend(ends);
        if self.ends[a].1.is_empty() {
            self.ends[a].1 = record;
        }
        self.of
            .values_mut()
            .filter(|k| **k == b)
            .for_each(|k| *k = a);
    }

    fn add(&mut self, land: NetPoint, end: End, record: Vec<u8>) {
        let k = self.island(land);
        let island = &mut self.ends[k];
        if island.0.iter().all(|e| e.at != end.at) {
            island.0.push(end);
        }
        island.1 = record;
    }

    /// The shortest lines that join the ends of each island.
    fn lines(self) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for (mut open, record) in self.ends {
            let Some(first) = open.pop() else { continue };
            // the nearest joined end of every open one
            let mut near: Vec<(End, End)> = open.into_iter().map(|e| (e, first)).collect();
            let dist = |a: End, b: End| {
                let d = |k: usize| (i128::from(a.at[k]) - i128::from(b.at[k])).pow(2);
                d(0) + d(1)
            };
            while let Some(k) = (0..near.len()).min_by_key(|&k| dist(near[k].0, near[k].1)) {
                let (e, joined) = near.swap_remove(k);
                let mut body = record.clone();
                set_end(&mut body, 0, joined);
                set_end(&mut body, 1, e);
                out.push(body);
                for (o, n) in &mut near {
                    if dist(*o, e) < dist(*o, *n) {
                        *n = e;
                    }
                }
            }
        }
        out
    }
}
