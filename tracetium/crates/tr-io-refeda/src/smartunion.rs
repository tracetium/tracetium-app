//! RefEDA SmartUnions (`SmartUnions/Data`, `UnionNames/Data`) – read, and the writer rule that keeps a parametric
//! rectangle (union type 9) consistent with its member tracks / arcs. Format note: `docs/smartunion.md`.
//!
//! Clean room: derived only from our own files and RefEDA round-trip results (R20261106T2009_RT1c).

use std::collections::{HashMap, HashSet};
use tr_model::units::Coord;
use tr_model::{Board, SmartUnion};

/// Body offset (after `type u8 | u32 len`) of the u32 union index in a `Tracks6` record.
pub const TRACK_UNION_OFFSET: usize = 36;
/// Body offset of the u32 union index in an `Arcs6` record.
pub const ARC_UNION_OFFSET: usize = 48;

/// Union index stored in a record body (0 when the record is too short).
pub fn union_index_at(body: &[u8], offset: usize) -> u32 {
    body.get(offset..offset + 4)
        .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
        .unwrap_or(0)
}

/// Every `KEY=VALUE` pair of a `|K=V|…` text body in file order (keys may repeat – a type-9 record carries `X1` / `Y1`
/// twice).
pub fn raw_pairs(body: &[u8]) -> Vec<(String, String)> {
    let text: String = body
        .iter()
        .take_while(|b| **b != 0)
        .map(|b| *b as char)
        .collect();
    text.split('|')
        .filter_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            Some((k.to_string(), v.to_string()))
        })
        .collect()
}

fn write_pairs(pairs: &[(String, String)]) -> Vec<u8> {
    let mut t = Vec::new();
    for (k, v) in pairs {
        t.push(b'|');
        t.extend(k.bytes());
        t.push(b'=');
        t.extend(v.chars().map(|c| c as u32 as u8));
    }
    t.push(0);
    t
}

/// `UnionNames/Data`: `u32 count`, then per entry `u32 union index | u32 byte length | UTF-16LE name incl. NUL`.
pub fn union_names(data: &[u8]) -> HashMap<u32, String> {
    let mut out = HashMap::new();
    let u = |i: usize| {
        data.get(i..i + 4)
            .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
    };
    let Some(n) = u(0) else { return out };
    let mut i = 4;
    for _ in 0..n {
        let (Some(ix), Some(len)) = (u(i), u(i + 4)) else {
            break;
        };
        let s = i + 8;
        let e = (s + len as usize).min(data.len());
        let w: Vec<u16> = data[s..e]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|c| *c != 0)
            .collect();
        out.insert(ix, String::from_utf16_lossy(&w));
        i = e;
    }
    out
}

/// `SmartUnions/Data`: repeated `u32 len | |K=V| text` records (count in `SmartUnions/Header`).
pub fn parse_unions(data: &[u8], names: &HashMap<u32, String>) -> Vec<SmartUnion> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= data.len() {
        let n = u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
        let end = (i + 4 + n).min(data.len());
        let params = raw_pairs(&data[i + 4..end]);
        i = end;
        let num = |k: &str| {
            params
                .iter()
                .find(|(q, _)| q == k)
                .and_then(|(_, v)| v.trim().parse::<u32>().ok())
                .unwrap_or(0)
        };
        let index = num("UNIONINDEX");
        out.push(SmartUnion {
            index,
            kind: num("UNIONTYPE"),
            name: names.get(&index).cloned().unwrap_or_default(),
            params,
        });
    }
    out
}

/// What the length tuning patterns among `unions` hold that is not read – at most one sentence per pattern, for the
/// Messages of the board. The records themselves are kept as they are.
pub fn tuning_problems(unions: &[SmartUnion]) -> Vec<String> {
    let patterns = unions.iter().filter_map(SmartUnion::tuning);
    patterns
        .filter_map(|p| {
            let first = p.problems.first()?;
            let more = match p.problems.len() - 1 {
                0 => String::new(),
                n => format!(" and {n} more"),
            };
            Some(format!(
                "length tuning pattern read in part ({first}{more})"
            ))
        })
        .collect()
}

/// What the writer does with one union.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnionFix {
    /// Every member moved by the same vector: the union's `X1 / Y1 / X2 / Y2` move by it too.
    Translate(Coord, Coord),
    /// Members edited otherwise (or deleted): every member record gets union index 0 and the union record is dropped.
    Detach,
}

// The lock flag alone does not change what RefEDA regenerates: a lock toggle keeps the union (UNVERIFIED by RefEDA).
fn unlocked_t(t: &tr_model::Track) -> tr_model::Track {
    let mut t = t.clone();
    t.flags.locked = false;
    t
}
fn unlocked_a(a: &tr_model::Arc) -> tr_model::Arc {
    let mut a = a.clone();
    a.flags.locked = false;
    a
}

/// Expected re-read of `edited` after the fixes: members of detached unions carry union index 0.
pub fn with_detached_members(edited: &Board, fixes: &HashMap<u32, UnionFix>) -> Board {
    let gone: HashSet<u32> = fixes
        .iter()
        .filter(|(_, f)| **f == UnionFix::Detach)
        .map(|(i, _)| *i)
        .collect();
    let mut b = tr_model::BoardBuilder::from_board(edited.clone());
    let tids: Vec<_> = edited.tracks().iter().map(|t| t.id).collect();
    for id in tids {
        if let Some(t) = b.track_mut(id) {
            if gone.contains(&t.union_index) {
                t.union_index = 0;
            }
        }
    }
    let aids: Vec<_> = edited.arcs().iter().map(|a| a.id).collect();
    for id in aids {
        if let Some(a) = b.arc_mut(id) {
            if gone.contains(&a.union_index) {
                a.union_index = 0;
            }
        }
    }
    b.build()
}

/// Writer rule for parametric rectangles (type 9): compare the members of each union in `orig` with `edited`.
/// Untouched unions are absent from the result.
pub fn plan_union_fixes(orig: &Board, edited: &Board) -> HashMap<u32, UnionFix> {
    let mut out = HashMap::new();
    for u in orig.smart_unions() {
        if u.kind != SmartUnion::RECTANGLE || u.index == 0 {
            continue;
        }
        let tracks: Vec<_> = orig
            .tracks()
            .iter()
            .filter(|t| t.union_index == u.index)
            .collect();
        let arcs: Vec<_> = orig
            .arcs()
            .iter()
            .filter(|a| a.union_index == u.index)
            .collect();
        let changed = tracks
            .iter()
            .any(|t| edited.tracks().get(t.id).map(unlocked_t) != Some(unlocked_t(t)))
            || arcs
                .iter()
                .any(|a| edited.arcs().get(a.id).map(unlocked_a) != Some(unlocked_a(a)));
        if !changed {
            continue;
        }
        // common translation of all members (everything else equal)
        let mut d: Option<(Coord, Coord)> = None;
        let mut same = |dx: Coord, dy: Coord| match d {
            None => {
                d = Some((dx, dy));
                true
            }
            Some(v) => v == (dx, dy),
        };
        let mut pure = true;
        for t in &tracks {
            let Some(e) = edited.tracks().get(t.id) else {
                pure = false;
                break;
            };
            let (dx, dy) = (e.start.x - t.start.x, e.start.y - t.start.y);
            let mut moved = (*t).clone();
            moved.start.x += dx;
            moved.start.y += dy;
            moved.end.x += dx;
            moved.end.y += dy;
            if &moved != e || !same(dx, dy) {
                pure = false;
                break;
            }
        }
        if pure {
            for a in &arcs {
                let Some(e) = edited.arcs().get(a.id) else {
                    pure = false;
                    break;
                };
                let (dx, dy) = (e.center.x - a.center.x, e.center.y - a.center.y);
                let mut moved = (*a).clone();
                moved.center.x += dx;
                moved.center.y += dy;
                if &moved != e || !same(dx, dy) {
                    pure = false;
                    break;
                }
            }
        }
        let fix = match d {
            Some((dx, dy)) if pure && (dx, dy) != (0, 0) => UnionFix::Translate(dx, dy),
            _ => UnionFix::Detach,
        };
        out.insert(u.index, fix);
    }
    out
}

/// Keys of a type-9 record that hold rectangle corners (every occurrence is moved).
const X_KEYS: [&str; 2] = ["X1", "X2"];
const Y_KEYS: [&str; 2] = ["Y1", "Y2"];

/// The union list after the fixes (what a re-read of the written file must show).
pub fn fixed_unions(unions: &[SmartUnion], fixes: &HashMap<u32, UnionFix>) -> Vec<SmartUnion> {
    unions
        .iter()
        .filter_map(|u| match fixes.get(&u.index) {
            None => Some(u.clone()),
            Some(UnionFix::Detach) => None,
            Some(UnionFix::Translate(dx, dy)) => {
                let mut u = u.clone();
                for (k, v) in u.params.iter_mut() {
                    let d = if X_KEYS.contains(&k.as_str()) {
                        *dx
                    } else if Y_KEYS.contains(&k.as_str()) {
                        *dy
                    } else {
                        continue;
                    };
                    *v = crate::pcbwrite::mil_text(crate::pcbdoc::length(v) + d);
                }
                Some(u)
            }
        })
        .collect()
}

/// Rewrite `SmartUnions/Data` (+ `/Header` count) for the fixes. Returns the new data and record count.
pub fn rewrite_unions_stream(data: &[u8], fixes: &HashMap<u32, UnionFix>) -> (Vec<u8>, u32) {
    let mut out = Vec::with_capacity(data.len());
    let mut n_out = 0u32;
    let mut i = 0;
    while i + 4 <= data.len() {
        let n = u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
        let end = (i + 4 + n).min(data.len());
        let rec = &data[i..end];
        i = end;
        let pairs = raw_pairs(&rec[4..]);
        let index = pairs
            .iter()
            .find(|(k, _)| k == "UNIONINDEX")
            .and_then(|(_, v)| v.trim().parse::<u32>().ok())
            .unwrap_or(0);
        match fixes.get(&index) {
            None => out.extend_from_slice(rec),
            Some(UnionFix::Detach) => continue,
            Some(fix @ UnionFix::Translate(..)) => {
                let u = SmartUnion {
                    index,
                    kind: 0,
                    name: String::new(),
                    params: pairs,
                };
                let f = HashMap::from([(index, *fix)]);
                let moved = fixed_unions(std::slice::from_ref(&u), &f);
                let body = write_pairs(&moved[0].params);
                out.extend_from_slice(&(body.len() as u32).to_le_bytes());
                out.extend_from_slice(&body);
            }
        }
        n_out += 1;
    }
    out.extend_from_slice(&data[i.min(data.len())..]);
    (out, n_out)
}

/// Set the union index of every binary record (`type u8 | u32 len | body`) whose index is in `detached` to 0.
pub fn zero_union_indices(data: &mut [u8], body_offset: usize, detached: &HashSet<u32>) -> usize {
    let mut n = 0;
    let mut i = 0;
    while i + 5 <= data.len() {
        let len = u32::from_le_bytes([data[i + 1], data[i + 2], data[i + 3], data[i + 4]]) as usize;
        let body = i + 5;
        let end = (body + len).min(data.len());
        let o = body + body_offset;
        if o + 4 <= end {
            let v = u32::from_le_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]);
            if v != 0 && detached.contains(&v) {
                data[o..o + 4].copy_from_slice(&0u32.to_le_bytes());
                n += 1;
            }
        }
        i = end;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(text: &str) -> Vec<u8> {
        let mut b = text.as_bytes().to_vec();
        b.push(0);
        let mut r = (b.len() as u32).to_le_bytes().to_vec();
        r.extend(b);
        r
    }

    #[test]
    fn translate_moves_every_corner_key_and_keeps_the_rest() {
        let d = rec("|UNIONINDEX=3|X1=100mil|Y1=200mil|X2=300mil|Y2=400mil|UNIONTYPE=9|X1=100mil|Y1=200mil|PLACEHOLDERX=0mil|LINEWIDTH=393701");
        let fixes = HashMap::from([(
            3,
            UnionFix::Translate(tr_model::mil(5.0), tr_model::mil(-1.5)),
        )]);
        let (out, n) = rewrite_unions_stream(&d, &fixes);
        assert_eq!(n, 1);
        let u = parse_unions(&out, &HashMap::new());
        let p: Vec<String> = u[0]
            .params
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        assert_eq!(
            p.join("|"),
            "UNIONINDEX=3|X1=105mil|Y1=198.5mil|X2=305mil|Y2=398.5mil|UNIONTYPE=9|X1=105mil|Y1=198.5mil|PLACEHOLDERX=0mil|LINEWIDTH=393701"
        );
    }

    #[test]
    fn detach_drops_the_record_only() {
        let mut d = rec("|UNIONINDEX=1|UNIONTYPE=2");
        d.extend(rec("|UNIONINDEX=2|UNIONTYPE=9|X1=1mil"));
        let (out, n) = rewrite_unions_stream(&d, &HashMap::from([(2, UnionFix::Detach)]));
        assert_eq!(n, 1);
        assert_eq!(out, rec("|UNIONINDEX=1|UNIONTYPE=2"));
    }

    #[test]
    fn union_names_parse() {
        let mut d = 1u32.to_le_bytes().to_vec();
        d.extend(2u32.to_le_bytes());
        let w: Vec<u8> = "Rect\0"
            .encode_utf16()
            .flat_map(|c| c.to_le_bytes())
            .collect();
        d.extend((w.len() as u32).to_le_bytes());
        d.extend(w);
        assert_eq!(union_names(&d).get(&2).map(|s| s.as_str()), Some("Rect"));
    }
}
