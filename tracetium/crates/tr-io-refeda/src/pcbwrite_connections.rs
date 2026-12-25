//! `Connections6`: the connection lines between the lands of a net that copper does not join yet (Q-438). A record of
//! 47 bytes has a net, two points and their layers, and names no pad. The reference tool 26.10.1 shows on opening
//! exactly the lines of the stream and computes them anew only for a net that is edited there (measured). So a save
//! computes the lines of every net whose copper changed, or old lines end in empty places and an open connection is
//! not seen; the records of the other nets stay as they are.
use crate::pcbdoc::{layer_id, SourceMap};
use crate::pcbwrite_remove::{find, find_mut, set_header, shift, text_frames, Removal};
use std::collections::{BTreeSet, HashMap};
use tr_geom::board::{GeomBoard, Obj};
use tr_geom::conn::OnlineConn;
use tr_geom::ratsnest::{self, Line};
use tr_model::units::to_refeda;
use tr_model::{Board, Layer, NetId, ObjectId, PadStack, Point, PrimFlags};

pub(crate) const STREAM: &str = "Connections6";

/// Offset of the net in a record, after its length.
const NET: usize = 3;
const LEN: usize = 43;
const NO_NET: u16 = 0xffff;

fn bodies(data: &[u8]) -> Option<Vec<&[u8]>> {
    let frames = text_frames(data, STREAM).ok()?;
    let bodies: Vec<&[u8]> = frames.iter().map(|&(s, e)| &data[s + 4..e]).collect();
    bodies.iter().all(|b| b.len() >= LEN).then_some(bodies)
}

pub(crate) fn readable(data: &[u8]) -> bool {
    bodies(data).is_some()
}

fn net_of(body: &[u8]) -> u16 {
    u16::from_le_bytes([body[NET], body[NET + 1]])
}

fn unreadable() -> crate::Error {
    crate::Error::Format(format!("{STREAM}: a record cannot be read"))
}

fn store(streams: &mut [(String, Vec<u8>)], records: &[Vec<u8>]) {
    let mut out = Vec::with_capacity(records.len() * (LEN + 4));
    for body in records {
        out.extend((body.len() as u32).to_le_bytes());
        out.extend(body);
    }
    if let Some(d) = find_mut(streams, &format!("{STREAM}/Data")) {
        *d = out;
    }
    set_header(streams, STREAM, records.len());
}

/// Drop the lines of the removed nets and renumber the nets of the others.
pub(crate) fn remove(streams: &mut [(String, Vec<u8>)], rm: &Removal) -> crate::Result<()> {
    let Some(data) = find(streams, &format!("{STREAM}/Data")) else {
        return Ok(());
    };
    let mut kept: Vec<Vec<u8>> = Vec::new();
    for body in bodies(data).ok_or_else(unreadable)? {
        let mut body = body.to_vec();
        let net = net_of(&body);
        if net != NO_NET {
            let Some(new) = shift(&rm.nets, usize::from(net)) else {
                continue;
            };
            body[NET..NET + 2].copy_from_slice(&(new as u16).to_le_bytes());
        }
        kept.push(body);
    }
    store(streams, &kept);
    Ok(())
}

/// Replace the lines of the nets whose copper differs between `before` (the board as read) and `now`. `map` has the
/// numbers of the nets as the file will have them. Returns whether the stream changed; one that cannot be read stays.
pub(crate) fn recount(
    streams: &mut [(String, Vec<u8>)],
    before: &Board,
    now: &Board,
    map: &SourceMap,
) -> bool {
    let Some(old) = find(streams, &format!("{STREAM}/Data")).and_then(|d| bodies(d)) else {
        return false;
    };
    let changed = changed_nets(before, now);
    if changed.is_empty() {
        return false;
    }
    let number = |n: NetId| {
        let ix = map.nets.iter().position(|m| *m == n)?;
        u16::try_from(ix).ok().filter(|n| *n != NO_NET)
    };
    let numbers: BTreeSet<u16> = changed.iter().filter_map(|n| number(*n)).collect();
    let stays = |b: &&[u8]| !numbers.contains(&net_of(b));
    let mut records: Vec<Vec<u8>> = old.into_iter().filter(stays).map(<[u8]>::to_vec).collect();
    // each net alone: copper of another net that touches two lands does not join them
    let geom = tr_geom::model::from_model(now);
    let mut copper: HashMap<NetId, Vec<Obj>> = HashMap::new();
    for o in geom.iter() {
        if let Some(net) = o.net.filter(|n| changed.contains(n)) {
            copper.entry(net).or_default().push(o.clone());
        }
    }
    for net in changed {
        let (Some(number), Some(own)) = (number(net), copper.remove(&net)) else {
            continue;
        };
        let own = GeomBoard::new(geom.n_layers, geom.outline, own);
        let lines = ratsnest::net_lines(&own, &OnlineConn::full(&own), net);
        records.extend(lines.iter().filter_map(|l| record(l, number, now, map)));
    }
    let old = find(streams, &format!("{STREAM}/Data")).cloned();
    store(streams, &records);
    old.as_ref() != find(streams, &format!("{STREAM}/Data"))
}

/// The nets with copper that is new, gone, or has another shape, place, layer or net.
fn changed_nets(before: &Board, now: &Board) -> BTreeSet<NetId> {
    let mut out = BTreeSet::new();
    macro_rules! compare {
        ($store:ident, $copper:expr) => {{
            // what is not copper does not count
            let old: HashMap<_, _> = before.$store().iter().map(|o| (o.id, o)).collect();
            for o in now.$store().iter() {
                match old.get(&o.id) {
                    Some(p) if *p == o || $copper(p) == $copper(o) => {}
                    p => out.extend(p.and_then(|p| p.net).into_iter().chain(o.net)),
                }
            }
            let kept: std::collections::HashSet<_> = now.$store().iter().map(|o| o.id).collect();
            out.extend((old.values().filter(|o| !kept.contains(&o.id))).filter_map(|o| o.net));
        }};
    }
    compare!(pads, |p: &tr_model::Pad| (
        p.net,
        p.position,
        p.rotation,
        p.stack.clone(),
        p.hole
    ));
    compare!(vias, |v: &tr_model::Via| (
        (v.net, v.position, v.diameter, v.hole),
        (v.from, v.to, v.per_layer.clone())
    ));
    compare!(tracks, |t: &tr_model::Track| (
        t.net, t.layer, t.start, t.end, t.width
    ));
    compare!(arcs, |a: &tr_model::Arc| (
        (a.net, a.layer, a.center, a.radius),
        (a.start_angle, a.end_angle, a.width)
    ));
    compare!(fills, |f: &tr_model::Fill| (
        f.net, f.layer, f.corner1, f.corner2, f.rotation
    ));
    compare!(regions, |r: &tr_model::Region| tr_model::Region {
        flags: PrimFlags::default(),
        component: None,
        ..r.clone()
    });
    compare!(polygons, |p: &tr_model::Polygon| (
        p.net,
        p.layer,
        p.fill.clone()
    ));
    out
}

/// A line as the reference tool writes it.
fn record(line: &Line, net: u16, b: &Board, map: &SourceMap) -> Option<Vec<u8>> {
    let ends = [(line.obj_a, line.a), (line.obj_b, line.b)].map(|(obj, at)| {
        let pad = b.pad(tr_model::PadId(obj));
        // the tool draws to the hole of a pad with a copper offset
        (layer_of(b, ObjectId(obj)), pad.map_or(at, |p| p.position))
    });
    // a land on every layer takes the layer of the other end, or the top one
    let any = ends[0].0.or(ends[1].0).unwrap_or(Layer::Copper(0));
    let layers = ends.map(|e| layer_id(e.0.unwrap_or(any), &map.copper));
    let layers = [layers[0]?, layers[1]?];
    let mut r = vec![75, 12, 0];
    r.extend(net.to_le_bytes());
    r.extend([0xff; 8]);
    for (_, p) in ends {
        let p: Point = p;
        r.extend(i32::try_from(to_refeda(p.x)).ok()?.to_le_bytes());
        r.extend(i32::try_from(to_refeda(p.y)).ok()?.to_le_bytes());
    }
    r.extend(layers);
    // the long code of the layer Connections (75), then those of the ends
    r.extend(0x0103_0010u32.to_le_bytes());
    for l in layers {
        r.extend(crate::pcbwrite::v7_code(l)?.to_le_bytes());
    }
    debug_assert_eq!(r.len(), LEN);
    Some(r)
}

/// The one copper layer of an object; `None` = it is on several.
fn layer_of(b: &Board, id: ObjectId) -> Option<Layer> {
    let k = id.0;
    if let Some(p) = b.pad(tr_model::PadId(k)) {
        return match p.stack {
            PadStack::Smd { layer, .. } => Some(layer),
            PadStack::Through { .. } => None,
        };
    }
    (b.track(tr_model::TrackId(k)).map(|t| t.layer))
        .or_else(|| b.arc(tr_model::ArcId(k)).map(|a| a.layer))
        .or_else(|| b.fill(tr_model::FillId(k)).map(|f| f.layer))
        .or_else(|| b.region(tr_model::RegionId(k)).map(|r| r.layer))
        .filter(|l| l.is_copper())
}
