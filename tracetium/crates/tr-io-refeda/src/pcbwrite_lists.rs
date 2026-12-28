//! The lists of a board file that name pads, vias and other parts by the number of their record: unions
//! (`SharedUnion`), stored violations (`T…Violation`), library links (`PadViaCacheLibraryLinksSection`) and the drill
//! table (`DrillManager`). The removal pass (`pcbwrite_remove`) and the writer renumber them the same way (Q-518).
//!
//! Licence: MIT OR Apache-2.0.

use crate::pcbwrite_remove::{
    err, find, find_mut, is_violation, set_header, stem, text_side_stream, u32_le, Moved,
};
use std::collections::BTreeSet;

/// The streams of a board file by name.
type Streams = [(String, Vec<u8>)];

/// The lists in the file.
pub(crate) fn names(streams: &Streams) -> BTreeSet<String> {
    let known = |s: &&str| {
        matches!(
            *s,
            "SharedUnion" | "PadViaCacheLibraryLinksSection" | "DrillManager"
        ) || is_violation(s)
    };
    let stems = streams.iter().map(|(n, _)| stem(n));
    stems.filter(known).map(str::to_string).collect()
}

/// Gives the entries of one list their new numbers; the ones of records that are gone go. Nothing is changed when the
/// list cannot be read. `strict`: see [`text_side_stream`].
pub(crate) fn renumber(
    streams: &mut Streams,
    list: &str,
    moved: Moved,
    strict: bool,
) -> crate::Result<()> {
    match list {
        "PadViaCacheLibraryLinksSection" => library_links(streams, moved),
        "DrillManager" => drill_table(streams, moved),
        "SharedUnion" => text_side_stream(
            streams,
            list,
            moved,
            &|k| {
                if k == "PRIMITIVEINDEX" {
                    return Some("OBJECTID".to_string());
                }
                let n = k.strip_prefix("REF")?.strip_suffix("INDEX")?;
                (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                    .then(|| format!("REF{n}OBJID"))
            },
            None,
            strict,
        ),
        name => text_side_stream(
            streams,
            name,
            moved,
            &|k| {
                let n = k.strip_prefix("PRIM")?.strip_suffix("INDEX")?;
                Some(format!("PRIM{n}ID"))
            },
            None,
            strict,
        ),
    }
}

/// Renumbers all lists after the writer deleted records. A list this version cannot read stays as it is: it was not
/// understood before the deletion either, and the board must not become impossible to save by it. Returns the names of
/// the changed streams.
pub(crate) fn renumber_all(streams: &mut Streams, moved: Moved) -> Vec<String> {
    let mut changed = Vec::new();
    for list in names(streams) {
        let own = |n: &str| stem(n) == list;
        let mut work: Vec<_> = streams.iter().filter(|(n, _)| own(n)).cloned().collect();
        let data = format!("{list}/Data");
        if renumber(&mut work, &list, moved, false).is_err()
            || find(&work, &data) == find(streams, &data)
        {
            continue;
        }
        for (name, new) in work {
            if let Some(old) = find_mut(streams, name.trim_start_matches('/')) {
                *old = new;
            }
        }
        changed.push(data);
    }
    changed
}

fn library_links(streams: &mut Streams, moved: Moved) -> crate::Result<()> {
    if let Some(data) = find(streams, "PadViaCacheLibraryLinksSection/Data").cloned() {
        let st = "PadViaCacheLibraryLinksSection";
        if data.len() % 10 != 0 {
            return Err(err(format!(
                "the board file's stream {st} cannot be read – nothing can be removed from this file yet"
            )));
        }
        let mut out = Vec::with_capacity(data.len());
        let mut n = 0usize;
        for c in data.chunks(10) {
            let ix = u32_le(c, 1).unwrap_or(0);
            let nix = match c[5] {
                2 => moved(st, b"Pad", ix)?,
                3 => moved(st, b"Via", ix)?,
                k => {
                    return Err(err(format!(
                    "the board file's stream {st} names an object kind this version does not know ({k}) – nothing can be removed from this file yet"
                )))
                }
            };
            let Some(nix) = nix else { continue };
            out.push(c[0]);
            out.extend_from_slice(&(nix as u32).to_le_bytes());
            out.extend_from_slice(&c[5..10]);
            n += 1;
        }
        if let Some(dst) = find_mut(streams, "PadViaCacheLibraryLinksSection/Data") {
            *dst = out;
        }
        set_header(streams, st, n);
    }
    Ok(())
}

/// The pads and vias of each tool.
fn drill_table(streams: &mut Streams, moved: Moved) -> crate::Result<()> {
    if let Some(data) = find(streams, "DrillManager/Data").cloned() {
        if !data.is_empty() {
            let bad = || {
                err("the board file's stream DrillManager cannot be read – nothing can be removed from this file yet")
            };
            let tools = u32_le(&data, 4).ok_or_else(bad)?;
            let mut out = data[..8].to_vec();
            let mut o = 8usize;
            for _ in 0..tools {
                let ln = u32_le(&data, o).ok_or_else(bad)?;
                let name_end = o + 4 + ln;
                out.extend_from_slice(data.get(o..name_end).ok_or_else(bad)?);
                o = name_end;
                let np = u32_le(&data, o).ok_or_else(bad)?;
                let mut pads = Vec::new();
                for k in 0..np {
                    let p = u32_le(&data, o + 4 + 4 * k).ok_or_else(bad)?;
                    if let Some(x) = moved("DrillManager", b"Pad", p)? {
                        pads.push(x as u32);
                    }
                }
                o += 4 + 4 * np;
                out.extend_from_slice(&(pads.len() as u32).to_le_bytes());
                for p in pads {
                    out.extend_from_slice(&p.to_le_bytes());
                }
                let nv = u32_le(&data, o).ok_or_else(bad)?;
                let mut vias = Vec::new();
                for k in 0..nv {
                    let v = u32_le(&data, o + 4 + 4 * k).ok_or_else(bad)?;
                    if let Some(x) = moved("DrillManager", b"Via", v)? {
                        vias.push(x as u32);
                    }
                }
                o += 4 + 4 * nv;
                out.extend_from_slice(&(vias.len() as u32).to_le_bytes());
                for v in vias {
                    out.extend_from_slice(&v.to_le_bytes());
                }
            }
            out.extend_from_slice(data.get(o..).ok_or_else(bad)?);
            if let Some(dst) = find_mut(streams, "DrillManager/Data") {
                *dst = out;
            }
        }
    }
    Ok(())
}
