//! The lists of a board file that name pads, vias and other parts by the number of their record: unions
//! (`SharedUnion`), stored violations (`T…Violation`), library links (`PadViaCacheLibraryLinksSection`) and the drill
//! table (`DrillManager`). The removal pass (`pcbwrite_remove`) and the writer renumber them the same way (Q-518).
//!
//! Licence: MIT OR Apache-2.0.

use crate::pcbwrite::{frames, Framing};
use crate::pcbwrite_dims::dimension_frames;
use crate::pcbwrite_remove::{
    err, find, find_mut, is_violation, set_header, stem, text_side_stream, u32_le, unread_note,
    Moved,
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

/// How many records of each kind the file had before a deletion.
pub(crate) struct Records(Vec<(&'static [u8], usize)>);

impl Records {
    pub fn of(streams: &Streams) -> Records {
        let kinds: [(&'static [u8], &str, Framing); 11] = [
            (b"Pad", "Pads6/Data", Framing::Blocks(6)),
            (b"Via", "Vias6/Data", Framing::Bin),
            (b"Track", "Tracks6/Data", Framing::Bin),
            (b"Arc", "Arcs6/Data", Framing::Bin),
            (b"Fill", "Fills6/Data", Framing::Bin),
            (b"Text", "Texts6/Data", Framing::Blocks(2)),
            (b"Region", "Regions6/Data", Framing::Bin),
            (b"Polygon", "Polygons6/Data", Framing::Text),
            (b"Component", "Components6/Data", Framing::Text),
            (b"Net", "Nets6/Data", Framing::Text),
            (b"Body", "ComponentBodies6/Data", Framing::Bin),
        ];
        let count = |(kind, st, framing)| {
            (
                kind,
                find(streams, st).map_or(0, |d| frames(d, framing).len()),
            )
        };
        let mut all: Vec<_> = kinds.into_iter().map(count).collect();
        let dims = find(streams, "Dimensions6/Data").map_or(0, |d| dimension_frames(d));
        all.push((&b"Dimension"[..], dims));
        Records(all)
    }

    /// `ix` is behind the last record of `kind` the file had.
    pub fn past(&self, kind: &[u8], ix: usize) -> bool {
        self.0.iter().any(|(k, n)| *k == kind && ix >= *n)
    }

    /// [`Records::past`] for a kind number of `PrimitiveGuids`.
    pub fn past_guid(&self, kind: u32, ix: usize) -> bool {
        let name: &[u8] = match kind {
            0x0E02 => b"Pad",
            0x0F03 => b"Via",
            0x1004 => b"Track",
            0x0D01 => b"Arc",
            0x1206 => b"Fill",
            0x1105 => b"Text",
            0x1359 | 0x1459 => b"Region",
            0x040A => b"Polygon",
            0x050B => b"Dimension",
            0x0309 => b"Component",
            0x0208 => b"Net",
            0x155A | 0x165A => b"Body",
            _ => return false,
        };
        self.past(name, ix)
    }

    /// `moved` for the numbers of records the file had. A number past the last one names nothing in a damaged list: it
    /// stays, or a new object could get the entry. Those that new objects have were left out before
    /// ([`leave_out_taken`]).
    pub fn within<'a>(
        &'a self,
        moved: Moved<'a>,
    ) -> impl Fn(&str, &[u8], usize) -> crate::Result<Option<usize>> + 'a {
        move |st, kind, ix| {
            if self.past(kind, ix) {
                return Ok(Some(ix));
            }
            moved(st, kind, ix)
        }
    }
}

/// Leaves out the entries of a damaged file that name a record it does not have but gets in this save: the new object
/// would get the unique id, GUID, union or violation of something else. Must run after the records of the new objects
/// were added and before their own entries. `before`: the records of the file. `notes` gets one sentence for each list;
/// returns the names of the changed streams.
pub(crate) fn leave_out_taken(
    streams: &mut Streams,
    before: &Records,
    notes: &mut Vec<String>,
) -> Vec<String> {
    let after = Records::of(streams);
    let had = |kind: &[u8]| before.0.iter().find(|(k, _)| *k == kind).map(|(_, n)| *n);
    let grown = |(k, n): &(&[u8], usize)| *n > had(k).unwrap_or(0);
    if !after.0.iter().any(grown) {
        return Vec::new();
    }
    let hits = std::cell::Cell::new(0usize);
    let taken = |was: bool, is: bool| {
        let taken = was && !is;
        hits.set(hits.get() + usize::from(taken));
        taken
    };
    let moved = |_: &str, kind: &[u8], ix: usize| {
        let gone = taken(before.past(kind, ix), after.past(kind, ix));
        Ok((!gone).then_some(ix))
    };
    let mut changed = Vec::new();
    let others = [
        "PrimitiveGuids",
        "UniqueIDPrimitiveInformation",
        "PrimitiveParameters",
        "CustomShapes",
        "CustomMaskShapes",
        crate::pcbwrite_remove::CUSTOM_RELIEFS,
    ];
    let lists = names(streams);
    for list in others.into_iter().chain(lists.iter().map(String::as_str)) {
        hits.set(0);
        let own = |n: &str| stem(n) == list;
        let mut work: Vec<_> = streams.iter().filter(|(n, _)| own(n)).cloned().collect();
        let mut unread = Vec::new();
        let kind_of = |k: &str, name: &str| (k == "PRIMITIVEINDEX").then(|| name.to_string());
        let done = match list {
            "PrimitiveGuids" => {
                guids_without(&mut work, |k, ix| {
                    taken(before.past_guid(k, ix), after.past_guid(k, ix))
                });
                Ok(())
            }
            "CustomShapes" | "CustomMaskShapes" => {
                let pad = Some(&b"Pad"[..]);
                text_side_stream(&mut work, list, &moved, &|_| None, pad, Some(&mut unread))
            }
            "UniqueIDPrimitiveInformation" => {
                let kind = |k: &str| kind_of(k, "PRIMITIVEOBJECTID");
                text_side_stream(&mut work, list, &moved, &kind, None, Some(&mut unread))
            }
            "PrimitiveParameters" => {
                crate::pcbwrite_remove::component_parameters(&mut work, &moved)
            }
            crate::pcbwrite_remove::CUSTOM_RELIEFS => {
                let kind = |k: &str| kind_of(k, "OBJECTID");
                text_side_stream(&mut work, list, &moved, &kind, None, Some(&mut unread))
            }
            _ => renumber(&mut work, list, &moved, Some(&mut unread)),
        };
        // what cannot be read is told where the numbers move ([`renumber_all`])
        if done.is_err() || hits.get() == 0 {
            continue;
        }
        for (name, new) in work {
            if let Some(old) = find_mut(streams, name.trim_start_matches('/')) {
                *old = new;
            }
        }
        notes.push(format!(
            "the board file's stream {list} named {} record(s) the file did not have; these entries were left out, or \
             the new objects would have got them",
            hits.get()
        ));
        changed.push(format!("{list}/Data"));
    }
    changed
}

/// Drops the entries of `PrimitiveGuids` whose kind and number `gone` names.
fn guids_without(streams: &mut Streams, gone: impl Fn(u32, usize) -> bool) {
    let Some(data) = find_mut(streams, "PrimitiveGuids/Data") else {
        return;
    };
    let entry = |c: &[u8]| Some((u32_le(c, 0)? as u32, u32_le(c, 4)?));
    let kept = data.chunks(24);
    let kept = kept.filter(|c| c.len() < 24 || !entry(c).is_some_and(|(k, ix)| gone(k, ix)));
    let kept: Vec<u8> = kept.flatten().copied().collect();
    let n = kept.len() / 24;
    *data = kept;
    set_header(streams, "PrimitiveGuids", n);
}

/// Gives the entries of one list their new numbers; the ones of records that are gone go. Nothing is changed when the
/// list cannot be read. `unread`: see [`text_side_stream`].
pub(crate) fn renumber(
    streams: &mut Streams,
    list: &str,
    moved: Moved,
    unread: Option<&mut Vec<String>>,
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
            unread,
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
            unread,
        ),
    }
}

/// Renumbers all lists after the writer deleted records. A list this version cannot read stays as it is: it was not
/// understood before the deletion either, and the board must not become impossible to save by it. `notes` gets one
/// sentence for each list with something in it that cannot be read. Returns the names of the changed streams.
pub(crate) fn renumber_all(
    streams: &mut Streams,
    moved: Moved,
    notes: &mut Vec<String>,
) -> Vec<String> {
    let mut changed = Vec::new();
    for list in names(streams) {
        let own = |n: &str| stem(n) == list;
        let mut work: Vec<_> = streams.iter().filter(|(n, _)| own(n)).cloned().collect();
        let data = format!("{list}/Data");
        let mut unread = Vec::new();
        if renumber(&mut work, &list, moved, Some(&mut unread)).is_err() {
            notes.push(format!(
                "the board file's stream {list} cannot be read; it was saved as it was, and its record numbers may now \
                 name other objects"
            ));
            continue;
        }
        notes.extend(unread_note(&list, &unread));
        if find(&work, &data) == find(streams, &data) {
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
    let Some(data) = find_mut(streams, "DrillManager/Data").filter(|d| !d.is_empty()) else {
        return Ok(());
    };
    let bad = || {
        err("the board file's stream DrillManager cannot be read – nothing can be removed from this file yet")
    };
    let mut rest = &data[..];
    let mut take = |n: usize| -> crate::Result<&[u8]> {
        let (head, tail) = rest.split_at_checked(n).ok_or_else(bad)?;
        rest = tail;
        Ok(head)
    };
    let number = |d: &[u8]| u32_le(d, 0).ok_or_else(bad);
    let mut out = take(4)?.to_vec();
    let tools = take(4)?;
    out.extend_from_slice(tools);
    for _ in 0..number(tools)? {
        let name = take(4)?;
        out.extend_from_slice(name);
        out.extend_from_slice(take(number(name)?)?);
        for kind in [b"Pad", b"Via"] {
            let n = number(take(4)?)?.checked_mul(4).ok_or_else(bad)?;
            let mut kept = Vec::new();
            for record in take(n)?.chunks(4) {
                if let Some(ix) = moved("DrillManager", kind, number(record)?)? {
                    kept.push(ix as u32);
                }
            }
            out.extend((kept.len() as u32).to_le_bytes());
            out.extend(kept.iter().flat_map(|ix| ix.to_le_bytes()));
        }
    }
    out.extend_from_slice(rest);
    *data = out;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_primitive_streams_have_no_record_zero() {
        let records = Records::of(&[]);
        for kind in [
            "Pad",
            "Via",
            "Track",
            "Arc",
            "Fill",
            "Text",
            "Region",
            "Polygon",
            "Component",
            "Net",
            "Body",
            "Dimension",
        ] {
            assert!(records.past(kind.as_bytes(), 0), "{kind}");
            assert!(records.past(kind.as_bytes(), usize::MAX), "{kind}");
        }
        assert!(!records.past(b"Unknown", 0));
        assert!(!records.past_guid(0xffff, 0));
    }
}
