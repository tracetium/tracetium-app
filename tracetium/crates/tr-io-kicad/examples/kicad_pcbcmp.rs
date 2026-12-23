//! Board reading against the other program's own exports (black box):
//! `kicad_pcbcmp <board.kicad_pcb> <pos.csv> [<drill.drl>…]` where the references were written by
//! `kicad-cli pcb export pos --format csv --units mm --side both` and
//! `kicad-cli pcb export drill --excellon-separate-th` (file names ending in `-NPTH.drl` hold the unplated holes).
//!
//! Compared: every footprint of the position file (reference, x, y, rotation, side) with the model's component of
//! that reference – positions within 1 µm, rotation within 0.001°; every drill hit (x, y, diameter, plated; slots
//! by their two ends) with the model's pad holes and vias, one to one, within 1 µm per coordinate (the drill file
//! prints 3 decimals of mm). Prints one line of numbers; exit code 1 when anything differs.

use std::collections::BTreeMap;
use tr_model::{HoleKind, Side};

fn csv_fields(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for ch in line.chars() {
        match ch {
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    out
}

/// µm, rounded: the key both sides are compared by.
fn um(mm: f64) -> i64 {
    (mm * 1000.0).round() as i64
}

type Hit = (i64, i64, i64, i64, i64, bool);

fn drill_file(path: &str, plated: bool, hits: &mut BTreeMap<Hit, i64>) {
    let text = std::fs::read_to_string(path).expect("read drill file");
    let mut tools: BTreeMap<String, f64> = BTreeMap::new();
    let mut dia = 0.0;
    let xy = |s: &str| -> Option<(f64, f64)> {
        let s = s.strip_prefix('X')?;
        let (x, y) = s.split_once('Y')?;
        Some((x.parse().ok()?, y.parse().ok()?))
    };
    for l in text.lines() {
        let l = l.trim();
        if let Some(rest) = l.strip_prefix('T') {
            if let Some((t, d)) = rest.split_once('C') {
                tools.insert(t.to_string(), d.parse().unwrap_or(0.0));
            } else if let Some(d) = tools.get(rest) {
                dia = *d;
            }
        } else if l.starts_with('X') {
            let (a, b) = match l.split_once("G85") {
                Some((a, b)) => (xy(a), xy(b)),
                None => (xy(l), xy(l)),
            };
            if let (Some(a), Some(b)) = (a, b) {
                // a slot's ends in a fixed order
                let (p, q) = if (um(a.0), um(a.1)) <= (um(b.0), um(b.1)) {
                    (a, b)
                } else {
                    (b, a)
                };
                *hits
                    .entry((um(p.0), um(p.1), um(q.0), um(q.1), um(dia), plated))
                    .or_default() += 1;
            }
        }
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 3 {
        eprintln!("usage: kicad_pcbcmp <board.kicad_pcb> <pos.csv> [<drill.drl>…]");
        std::process::exit(2);
    }
    let bytes = std::fs::read(&a[1]).expect("read board");
    let f = match tr_io_kicad::pcb_read::read_pcb_bytes("board", bytes) {
        Ok(f) => f,
        Err(e) => {
            println!("problems=1 read: {e}");
            std::process::exit(1);
        }
    };
    let b = &f.board;
    let verbose = a.iter().any(|x| x == "-v");
    let mm = tr_model::units::to_mm;
    let mut problems = 0usize;

    // footprints
    let pos = std::fs::read_to_string(&a[2]).expect("read position file");
    let (mut fp_ref, mut fp_ok) = (0usize, 0usize);
    for line in pos.lines().skip(1) {
        let c = csv_fields(line);
        if c.len() < 7 {
            continue;
        }
        fp_ref += 1;
        let (x, y, rot): (f64, f64, f64) = (
            c[3].parse().unwrap_or(f64::NAN),
            c[4].parse().unwrap_or(f64::NAN),
            c[5].parse().unwrap_or(f64::NAN),
        );
        let side = if c[6].trim() == "bottom" {
            Side::Bottom
        } else {
            Side::Top
        };
        // several footprints may share a reference: any of them may be the row's
        let hit = b.components().iter().any(|k| {
            let dr = (k.rotation - rot).rem_euclid(360.0);
            k.designator == c[0]
                && k.side == side
                && (mm(k.position.x) - x).abs() < 0.001
                && (mm(k.position.y) - y).abs() < 0.001
                && !(0.001..=359.999).contains(&dr)
                && k.comment == c[1]
                && k.footprint == c[2]
        });
        if hit {
            fp_ok += 1;
        } else {
            problems += 1;
            if verbose {
                let ours: Vec<String> = b
                    .components()
                    .iter()
                    .filter(|k| k.designator == c[0])
                    .map(|k| {
                        format!(
                            "({:.4}, {:.4}) rot {} {:?} {:?} {:?}",
                            mm(k.position.x),
                            mm(k.position.y),
                            k.rotation,
                            k.side,
                            k.comment,
                            k.footprint
                        )
                    })
                    .collect();
                println!("FOOTPRINT {line} :: ours {ours:?}");
            }
        }
    }

    // holes
    let mut want: BTreeMap<Hit, i64> = BTreeMap::new();
    for d in a.iter().skip(3).filter(|x| x.ends_with(".drl")) {
        drill_file(d, !d.ends_with("-NPTH.drl"), &mut want);
    }
    let mut have: BTreeMap<Hit, i64> = BTreeMap::new();
    for v in b.vias().iter() {
        let (x, y) = (um(mm(v.position.x)), um(mm(v.position.y)));
        *have.entry((x, y, x, y, um(mm(v.hole)), true)).or_default() += 1;
    }
    for p in b.pads().iter() {
        let Some(h) = &p.hole else { continue };
        if h.diameter <= 0 {
            continue;
        }
        let (cx, cy) = (mm(p.position.x), mm(p.position.y));
        let (p0, p1) = match h.kind {
            HoleKind::Slot { length, rotation } => {
                let half = mm(length - h.diameter) / 2.0;
                let (s, c) = (p.rotation + rotation).to_radians().sin_cos();
                (
                    (cx - half * c, cy - half * s),
                    (cx + half * c, cy + half * s),
                )
            }
            _ => ((cx, cy), (cx, cy)),
        };
        let (p0, p1) = if (um(p0.0), um(p0.1)) <= (um(p1.0), um(p1.1)) {
            (p0, p1)
        } else {
            (p1, p0)
        };
        *have
            .entry((
                um(p0.0),
                um(p0.1),
                um(p1.0),
                um(p1.1),
                um(mm(h.diameter)),
                h.plated,
            ))
            .or_default() += 1;
    }
    let total_want: i64 = want.values().sum();
    let total_have: i64 = have.values().sum();
    // the drill file prints 3 decimals of mm: a hit matches a hole of ours within 1 µm per coordinate
    let mut hole_ok = 0i64;
    let mut hole_bad = 0i64;
    let mut left = have.clone();
    for (k, n) in &want {
        for _ in 0..*n {
            let found = left
                .iter()
                .find(|(h, m)| {
                    **m > 0
                        && h.4 == k.4
                        && h.5 == k.5
                        && (h.0 - k.0).abs() <= 1
                        && (h.1 - k.1).abs() <= 1
                        && (h.2 - k.2).abs() <= 1
                        && (h.3 - k.3).abs() <= 1
                })
                .map(|(h, _)| *h);
            match found {
                Some(h) => {
                    *left.get_mut(&h).expect("found") -= 1;
                    hole_ok += 1;
                }
                None => {
                    hole_bad += 1;
                    if verbose {
                        println!("HOLE reference only {k:?}");
                    }
                }
            }
        }
    }
    for (k, m) in left.iter().filter(|(_, m)| **m > 0) {
        hole_bad += m;
        if verbose {
            println!("HOLE ours only {m} × {k:?}");
        }
    }
    if a.iter().skip(3).any(|x| x.ends_with(".drl")) && hole_bad > 0 {
        problems += hole_bad as usize;
    }
    // pad records of the IPC-D-356 netlist
    let (mut pad_ref, mut pad_ok) = (0usize, 0usize);
    if let Some(path) = a.iter().skip(3).find(|x| x.ends_with(".d356")) {
        let text = std::fs::read_to_string(path).expect("read ipcd356");
        // unit = 0.0001 inch
        let unit = |c: tr_model::Coord| mm(c) / 0.00254;
        let mut shift: Option<(f64, f64)> = None;
        let mut theirs_of: BTreeMap<String, String> = BTreeMap::new();
        let mut ours_of: BTreeMap<String, String> = BTreeMap::new();
        for line in text.lines() {
            let ch: Vec<char> = line.chars().collect();
            if ch.len() < 40 || !(line.starts_with("317") || line.starts_with("327")) {
                continue;
            }
            let cut = |a: usize, b: usize| ch[a..b.min(ch.len())].iter().collect::<String>();
            let (net, refdes, pin) = (cut(3, 17), cut(20, 26), cut(27, 31));
            let (net, refdes, pin) = (net.trim(), refdes.trim(), pin.trim());
            if refdes == "VIA" || ch[26] != '-' {
                continue;
            }
            // the fields after the pin: letter + digits
            let rest = cut(31, ch.len());
            let field = |tag: &str, from: usize| -> Option<(f64, usize)> {
                let i = rest[from..].find(tag)? + from + tag.len();
                let end = rest[i..]
                    .find(|c: char| !(c.is_ascii_digit() || c == '+' || c == '-'))
                    .map(|e| e + i)
                    .unwrap_or(rest.len());
                Some((rest[i..end].parse().ok()?, end))
            };
            let Some((_, a_end)) = field("A", 0) else {
                continue;
            };
            let Some((x, x_end)) = field("X", a_end) else {
                continue;
            };
            let Some((y, y_end)) = field("Y", x_end) else {
                continue;
            };
            let (sx, sx_end) = field("X", y_end).unwrap_or((0.0, y_end));
            let (sy, _) = field("Y", sx_end).unwrap_or((0.0, sx_end));
            pad_ref += 1;
            let size_of = |p: &tr_model::Pad| -> bool {
                // copper size as the file prints it: X = width, Y = height (0 = round)
                let index = match &p.stack {
                    tr_model::PadStack::Smd {
                        layer: tr_model::Layer::Copper(i),
                        ..
                    } => *i,
                    _ => 0,
                };
                match p.shape_on(index, b.copper_count()) {
                    Some(tr_model::PadShape::Simple { size_x, size_y, .. }) => {
                        let (ux, uy) = (unit(*size_x), unit(*size_y));
                        (ux - sx).abs() <= 1.01 && (sy == 0.0 || (uy - sy).abs() <= 1.01)
                    }
                    _ => true,
                }
            };
            // several pads of one footprint may carry the same number, also on one spot: the one of this size
            let mut same: Vec<&tr_model::Pad> = b
                .pads()
                .iter()
                .filter(|p| {
                    let Some(c) = p.component.and_then(|c| b.component(c)) else {
                        return false;
                    };
                    // the file cuts a reference to 6 and a pin name to 4 characters, in capitals
                    let short =
                        |t: &str, n: usize| t.chars().take(n).collect::<String>().to_uppercase();
                    if short(&c.designator, 6) != refdes.to_uppercase()
                        || short(&p.name, 4) != pin.to_uppercase()
                    {
                        return false;
                    }
                    let (px, py) = (unit(p.position.x), unit(p.position.y));
                    match shift {
                        Some((dx, dy)) => {
                            (px + dx - x).abs() <= 1.01 && (py + dy - y).abs() <= 1.01
                        }
                        None => true,
                    }
                })
                .collect();
            same.sort_by_key(|p| !size_of(p));
            let Some(p) = same.first().copied() else {
                problems += 1;
                if verbose {
                    println!("PAD reference only: {line}");
                }
                continue;
            };
            if shift.is_none() {
                shift = Some((x - unit(p.position.x), y - unit(p.position.y)));
            }
            let size_ok = size_of(p);
            let ours_net = b.net_name(p.net).unwrap_or("").to_string();
            let pair_ok = theirs_of
                .entry(ours_net.clone())
                .or_insert_with(|| net.to_string())
                == net
                && (net == "N/C"
                    || ours_of
                        .entry(net.to_string())
                        .or_insert_with(|| ours_net.clone())
                        == &ours_net);
            if size_ok && pair_ok {
                pad_ok += 1;
            } else {
                problems += 1;
                if verbose {
                    println!(
                        "PAD {refdes}.{pin} size_ok={size_ok} net_ok={pair_ok} ours net {ours_net:?} :: {line}"
                    );
                }
            }
        }
    }
    let count = |k: tr_model::ObjKind| {
        f.links
            .iter()
            .filter(|(id, _)| b.kind_of(*id) == Some(k))
            .count()
    };
    println!(
        "problems={problems} version={} footprints={fp_ok}/{fp_ref} (file {}) holes={hole_ok}/{total_want} (ours {total_have}) pads356={pad_ok}/{pad_ref} copper={} nets={} tracks={} arcs={} vias={} pads={} zones={} texts={} outline={} approximated={:?} kept={:?}",
        f.version,
        b.components().len(),
        b.copper_count(),
        b.nets().len(),
        count(tr_model::ObjKind::Track),
        count(tr_model::ObjKind::Arc),
        count(tr_model::ObjKind::Via),
        count(tr_model::ObjKind::Pad),
        count(tr_model::ObjKind::Polygon),
        count(tr_model::ObjKind::Text),
        b.outline().len(),
        f.approximated,
        f.kept,
    );
    std::process::exit(if problems == 0 { 0 } else { 1 });
}
