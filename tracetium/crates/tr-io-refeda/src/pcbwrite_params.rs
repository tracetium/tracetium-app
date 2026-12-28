//! PcbDoc writer: a component's own parameter list (`PrimitiveParameters`) – QUEUE Q-054 phase 6 (Update PCB
//! Document › Change Component Parameters, and the list of a component the update adds).
//!
//! Stream facts (5 corpus boards, 557 components, counts and key names only):
//! * `u32 len | |K=V|…|K=V` + NUL text records in GROUPS: a head record `PRIMITIVEID=<Components6 UNIQUEID>|
//!   ID=Component#<index>|[APPURTENANCE=…|]VARIANTGUID=…|COUNT=k` followed by k records; `Header` = number of groups.
//! * every component has three groups in this order: `APPURTENANCE=Footprint` (always empty), `APPURTENANCE=System`
//!   (three records that name the component in the workspace) and the component's own list – no `APPURTENANCE`, an
//!   empty `VARIANTGUID`. Only the last one is written here.
//! * a record of the own list is `NAME=…|VALUE=…|ISIMPORTED=TRUE` (9877 of 9877 plain records); with a character
//!   outside ASCII in the name or the value it is `UNICODE=EXISTS|NAME=…|VALUE=…|ISIMPORTED=TRUE|[UNICODE__NAME=…|]
//!   [UNICODE__VALUE=…|]UNICODE=EXISTS` – the `UNICODE__` keys hold decimal UTF-16 codes (comma list), NAME / VALUE
//!   the Windows-1252 bytes (865 of 865; a character Windows-1252 cannot hold is `?` or a look-alike letter there –
//!   `?` is written here).
//!
//! A changed list keeps the bytes of every record whose name and value stay; other records are built as above. A
//! component placed from a library footprint has no group in the file: it gets its own list only (no Footprint /
//! System group – we do not know its workspace ids); a board file without the stream (a blank board of this
//! application) gets the stream with the first such component. What the reference tool makes of such groups is UNVERIFIED (no
//! oracle lane); this crate's reader reads them back exactly (the writer's self-check).
//!
//! Licence: MIT OR Apache-2.0.

use crate::pcbwrite_nets::{build_record, get, parse_kv, records, set};
use crate::records::cp1252_encode;
use std::collections::BTreeMap;
use tr_model::sch::Props;

fn err(m: impl Into<String>) -> crate::Error {
    crate::Error::Format(m.into())
}

/// The text of a list with codes beyond 16 bits, as earlier versions of this writer stored a character outside the
/// basic plane; [`crate::unicode_keys`] reads the others.
fn code_points(v: &str) -> String {
    v.split(',')
        .filter_map(|n| n.trim().parse::<u32>().ok())
        .filter_map(char::from_u32)
        .collect()
}

/// (name, value) of a parameter record as the file means it: the `UNICODE__` form wins over the Windows-1252 bytes.
pub(crate) fn parameter_of(p: &Props) -> (String, String) {
    let field = |key: &str, uni: &str| match p.get(uni) {
        Some(u) => code_points(u),
        None => p.get(key).unwrap_or("").to_string(),
    };
    (
        field("NAME", "UNICODE__NAME"),
        field("VALUE", "UNICODE__VALUE"),
    )
}

/// Can the list be stored? A `|` ends a value in a text record and a NUL ends the record.
pub(crate) fn check(designator: &str, list: &[(String, String)]) -> crate::Result<()> {
    for (name, value) in list {
        if name.is_empty() {
            return Err(err(format!(
                "component {designator}: a parameter without a name cannot be stored in the board file"
            )));
        }
        for s in [name, value] {
            if s.contains(['|', '\0']) {
                return Err(err(format!(
                    "component {designator}: parameter {name} holds the character '|', which a board file cannot store"
                )));
            }
        }
    }
    Ok(())
}

/// One record of a component's own list.
fn parameter_record(name: &str, value: &str) -> Vec<u8> {
    let bytes = |s: &str| -> Vec<u8> {
        s.chars()
            .map(|c| cp1252_encode(c).unwrap_or(b'?'))
            .collect()
    };
    let codes = |s: &str| -> String {
        s.encode_utf16()
            .map(|unit| unit.to_string())
            .collect::<Vec<_>>()
            .join(",")
    };
    let unicode = !name.is_ascii() || !value.is_ascii();
    let mut body: Vec<u8> = Vec::new();
    if unicode {
        body.extend(b"|UNICODE=EXISTS");
    }
    body.extend(b"|NAME=");
    body.extend(bytes(name));
    body.extend(b"|VALUE=");
    body.extend(bytes(value));
    body.extend(b"|ISIMPORTED=TRUE");
    if !name.is_ascii() {
        body.extend(b"|UNICODE__NAME=");
        body.extend(codes(name).bytes());
    }
    if !value.is_ascii() {
        body.extend(b"|UNICODE__VALUE=");
        body.extend(codes(value).bytes());
    }
    if unicode {
        body.extend(b"|UNICODE=EXISTS");
    }
    body.push(0);
    let mut out = (body.len() as u32).to_le_bytes().to_vec();
    out.extend(body);
    out
}

fn framed(body: &[u8]) -> Vec<u8> {
    let mut out = (body.len() as u32).to_le_bytes().to_vec();
    out.extend_from_slice(body);
    out
}

/// The list a component gets: `uid` = its `Components6` UNIQUEID when the file may have no group for it yet (a
/// component the writer adds) – then a group is appended; `None` = a component of the file, whose group must exist.
pub(crate) struct Wanted<'a> {
    pub uid: Option<&'a str>,
    pub designator: &'a str,
    pub list: &'a [(String, String)],
}

/// Rewrite the own parameter group of the components in `want` (`Components6` index → list). Returns the number of
/// groups rewritten or added (0: the stream is untouched).
pub(crate) fn write_parameters(
    streams: &mut Vec<(String, Vec<u8>)>,
    want: &BTreeMap<usize, Wanted>,
) -> crate::Result<usize> {
    if want.is_empty() {
        return Ok(0);
    }
    for w in want.values() {
        check(w.designator, w.list)?;
    }
    let si = match streams
        .iter()
        .position(|(n, _)| n.trim_start_matches('/') == "PrimitiveParameters/Data")
    {
        Some(si) => si,
        // a board without the stream (a blank board of this application): it is begun with the lists of the
        // components the writer adds; a component of the file cannot get a list there
        None => {
            if let Some(w) = want.values().find(|w| w.uid.is_none()) {
                return Err(err(format!(
                    "component {}: this board file keeps no component parameters (no PrimitiveParameters stream) – a parameter list cannot be saved",
                    w.designator
                )));
            }
            streams.push(("/PrimitiveParameters/Data".into(), Vec::new()));
            streams.len() - 1
        }
    };
    let data = streams[si].1.clone();
    let recs = records(&data);
    let mut out: Vec<u8> = Vec::with_capacity(data.len());
    let mut done: std::collections::BTreeSet<usize> = Default::default();
    let mut changed = 0usize;
    let mut groups = 0usize;
    let mut head_template: Option<Vec<(String, String)>> = None;
    let mut i = 0usize;
    while i < recs.len() {
        let head = parse_kv(recs[i]);
        if get(&head, "PRIMITIVEID").is_none() {
            // a record outside every group: kept as it is
            out.extend(framed(recs[i]));
            i += 1;
            continue;
        }
        groups += 1;
        let count = get(&head, "COUNT")
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(0)
            .min(recs.len() - i - 1);
        let own = get(&head, "APPURTENANCE").is_none()
            && get(&head, "VARIANTGUID").is_none_or(|v| v.is_empty());
        let index = get(&head, "ID")
            .and_then(|v| v.strip_prefix("Component#"))
            .and_then(|v| v.parse::<usize>().ok());
        let body = &recs[i + 1..i + 1 + count];
        if own && head_template.is_none() {
            head_template = Some(head.clone());
        }
        let w = index
            .filter(|ix| own && !done.contains(ix))
            .and_then(|ix| want.get(&ix).map(|w| (ix, w)));
        let Some((ix, w)) = w else {
            out.extend(framed(recs[i]));
            for r in body {
                out.extend(framed(r));
            }
            i += 1 + count;
            continue;
        };
        done.insert(ix);
        let have: Vec<(String, String)> = body
            .iter()
            .map(|r| parameter_of(&crate::unicode_keys::props(r)))
            .collect();
        if have == w.list {
            out.extend(framed(recs[i]));
            for r in body {
                out.extend(framed(r));
            }
        } else {
            let mut h = head.clone();
            set(&mut h, "COUNT", &w.list.len().to_string());
            out.extend(build_record(&h)?);
            let mut used = vec![false; body.len()];
            for (name, value) in w.list {
                let kept = (0..body.len())
                    .find(|&k| !used[k] && have[k].0 == *name && have[k].1 == *value);
                match kept {
                    Some(k) => {
                        used[k] = true;
                        out.extend(framed(body[k]));
                    }
                    None => out.extend(parameter_record(name, value)),
                }
            }
            changed += 1;
        }
        i += 1 + count;
    }
    // components without a group in the file
    for (ix, w) in want {
        if done.contains(ix) {
            continue;
        }
        let Some(uid) = w.uid else {
            return Err(err(format!(
                "component {}: the board file has no parameter group for it",
                w.designator
            )));
        };
        let mut h = head_template.clone().unwrap_or_else(|| {
            ["PRIMITIVEID", "ID", "VARIANTGUID", "COUNT"]
                .iter()
                .map(|k| (k.to_string(), String::new()))
                .collect()
        });
        set(&mut h, "PRIMITIVEID", uid);
        set(&mut h, "ID", &format!("Component#{ix}"));
        set(&mut h, "COUNT", &w.list.len().to_string());
        out.extend(build_record(&h)?);
        for (name, value) in w.list {
            out.extend(parameter_record(name, value));
        }
        groups += 1;
        changed += 1;
    }
    if changed == 0 {
        return Ok(0);
    }
    streams[si].1 = out;
    let n = (groups as u32).to_le_bytes();
    match streams
        .iter_mut()
        .find(|(n, _)| n.trim_start_matches('/') == "PrimitiveParameters/Header")
    {
        Some((_, h)) if h.len() >= 4 => h[0..4].copy_from_slice(&n),
        Some((_, h)) => *h = n.to_vec(),
        None => streams.push(("/PrimitiveParameters/Header".into(), n.to_vec())),
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Vec<u8> {
        let mut b = s.as_bytes().to_vec();
        b.push(0);
        framed(&b)
    }

    fn stream() -> Vec<(String, Vec<u8>)> {
        let data = [
            text("|PRIMITIVEID=AAAAAAAA|ID=Component#0|APPURTENANCE=Footprint|VARIANTGUID=Footprint|COUNT=0"),
            text("|PRIMITIVEID=AAAAAAAA|ID=Component#0|APPURTENANCE=System|VARIANTGUID=System|COUNT=1"),
            text("|NAME=Component.ItemGUID|VALUE=1"),
            text("|PRIMITIVEID=AAAAAAAA|ID=Component#0|VARIANTGUID=|COUNT=2"),
            text("|NAME=Value|VALUE=10k|ISIMPORTED=TRUE"),
            text("|NAME=Tolerance|VALUE=1%|ISIMPORTED=TRUE"),
            text("|PRIMITIVEID=BBBBBBBB|ID=Component#1|VARIANTGUID=|COUNT=1"),
            text("|NAME=Value|VALUE=100n|ISIMPORTED=TRUE"),
        ]
        .concat();
        vec![
            (
                "/PrimitiveParameters/Header".into(),
                4u32.to_le_bytes().to_vec(),
            ),
            ("/PrimitiveParameters/Data".into(), data),
        ]
    }

    fn l(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    /// (head text, own list) of every own group, as the reader reads the stream.
    fn own(streams: &[(String, Vec<u8>)]) -> Vec<(String, Vec<(String, String)>)> {
        let data = &streams[1].1;
        let recs = records(data);
        let mut out: Vec<(String, Vec<(String, String)>)> = Vec::new();
        let mut take = 0usize;
        let mut keep = false;
        for r in recs {
            let p = crate::unicode_keys::props(r);
            if p.get("PRIMITIVEID").is_some() {
                take = p.get("COUNT").unwrap().parse().unwrap();
                keep = p.get("APPURTENANCE").is_none();
                if keep {
                    out.push((String::from_utf8_lossy(r).into_owned(), Vec::new()));
                }
            } else if take > 0 {
                take -= 1;
                if keep {
                    out.last_mut().unwrap().1.push(parameter_of(&p));
                }
            }
        }
        out
    }

    #[test]
    fn an_equal_list_leaves_the_stream_alone() {
        let mut s = stream();
        let before = s.clone();
        let list = l(&[("Value", "10k"), ("Tolerance", "1%")]);
        let want = BTreeMap::from([(
            0,
            Wanted {
                uid: None,
                designator: "R1",
                list: &list,
            },
        )]);
        assert_eq!(write_parameters(&mut s, &want).unwrap(), 0);
        assert_eq!(s, before);
    }

    #[test]
    fn a_changed_list_rewrites_one_group_and_keeps_the_others_byte_for_byte() {
        let mut s = stream();
        let before = s[1].1.clone();
        let list = l(&[
            ("Value", "4k7"),
            ("Tolerance", "1%"),
            ("Rating", "0,1 W ±5 Ω"),
        ]);
        let want = BTreeMap::from([(
            0,
            Wanted {
                uid: None,
                designator: "R1",
                list: &list,
            },
        )]);
        assert_eq!(write_parameters(&mut s, &want).unwrap(), 1);
        let groups = own(&s);
        assert_eq!(groups.len(), 2);
        assert!(groups[0].0.contains("|COUNT=3"));
        assert_eq!(groups[0].1, list);
        assert_eq!(groups[1].1, l(&[("Value", "100n")]));
        assert_eq!(s[0].1, 4u32.to_le_bytes());
        let data = &s[1].1;
        // the groups before and after are the same bytes; the kept record too
        let head = text("|PRIMITIVEID=AAAAAAAA|ID=Component#0|VARIANTGUID=|COUNT=2");
        let at = before.windows(head.len()).position(|w| w == head).unwrap();
        assert_eq!(data[..at], before[..at]);
        let tail = text("|PRIMITIVEID=BBBBBBBB|ID=Component#1|VARIANTGUID=|COUNT=1");
        let t0 = before.windows(tail.len()).position(|w| w == tail).unwrap();
        assert!(data.ends_with(&before[t0..]));
        let kept = text("|NAME=Tolerance|VALUE=1%|ISIMPORTED=TRUE");
        assert!(data.windows(kept.len()).any(|w| w == kept));
        // the text outside ASCII: Windows-1252 bytes (`?` for the ohm sign) plus its codes
        let mut uni = b"|UNICODE=EXISTS|NAME=Rating|VALUE=0,1 W \xb15 ?|ISIMPORTED=TRUE|UNICODE__VALUE=48,44,49,32,87,32,177,53,32,937|UNICODE=EXISTS".to_vec();
        uni.push(0);
        let uni = framed(&uni);
        assert!(data.windows(uni.len()).any(|w| w == uni));
    }

    #[test]
    fn a_component_without_a_group_gets_its_own_list_at_the_end() {
        let mut s = stream();
        let list = l(&[("Value", "22p")]);
        let want = BTreeMap::from([(
            2,
            Wanted {
                uid: Some("CCCCCCCC"),
                designator: "C1",
                list: &list,
            },
        )]);
        assert_eq!(write_parameters(&mut s, &want).unwrap(), 1);
        let groups = own(&s);
        assert_eq!(groups.len(), 3);
        assert!(groups[2]
            .0
            .starts_with("|PRIMITIVEID=CCCCCCCC|ID=Component#2|VARIANTGUID=|COUNT=1"));
        assert_eq!(groups[2].1, list);
        assert_eq!(s[0].1, 5u32.to_le_bytes());
        // a component of the file must have its group
        let want = BTreeMap::from([(
            7,
            Wanted {
                uid: None,
                designator: "X1",
                list: &list,
            },
        )]);
        assert!(write_parameters(&mut stream(), &want).is_err());
    }

    /// A character outside the basic plane is two codes, as for every other text of the board. A record nobody changed
    /// keeps its bytes, also one with the single large code an earlier version wrote.
    #[test]
    fn a_character_of_two_codes_is_written_as_two_and_kept_when_a_neighbour_changes() {
        let kept = [
            text("|UNICODE=EXISTS|NAME=?|VALUE=?|ISIMPORTED=TRUE|UNICODE__NAME=55357,56833|UNICODE__VALUE=55357,56832|UNICODE=EXISTS"),
            text("|UNICODE=EXISTS|NAME=Old|VALUE=?|ISIMPORTED=TRUE|UNICODE__VALUE=128512|UNICODE=EXISTS"),
        ];
        let mut data = text("|PRIMITIVEID=AAAAAAAA|ID=Component#0|VARIANTGUID=|COUNT=3");
        data.extend(kept.concat());
        data.extend(text("|NAME=Tolerance|VALUE=1%|ISIMPORTED=TRUE"));
        let mut s = vec![
            ("/PrimitiveParameters/Header".into(), vec![1, 0, 0, 0]),
            ("/PrimitiveParameters/Data".into(), data),
        ];
        let list = l(&[
            ("\u{1f601}", "\u{1f600}"),
            ("Old", "\u{1f600}"),
            ("Tolerance", "2%"),
            ("New\u{1f601}", "a\u{1f600}Ω"),
        ]);
        let want = BTreeMap::from([(
            0,
            Wanted {
                uid: None,
                designator: "R1",
                list: &list,
            },
        )]);
        assert_eq!(write_parameters(&mut s, &want).unwrap(), 1);
        assert_eq!(own(&s)[0].1, list);
        let has = |r: &[u8]| s[1].1.windows(r.len()).any(|w| w == r);
        assert!(kept.iter().all(|r| has(r)));
        assert!(has(
            b"|UNICODE__NAME=78,101,119,55357,56833|UNICODE__VALUE=97,55357,56832,937|"
        ));
    }

    #[test]
    fn a_bar_in_a_text_is_refused_by_name() {
        let list = l(&[("Note", "a|b")]);
        let want = BTreeMap::from([(
            0,
            Wanted {
                uid: None,
                designator: "R1",
                list: &list,
            },
        )]);
        let e = write_parameters(&mut stream(), &want).unwrap_err();
        assert!(e.to_string().contains("R1") && e.to_string().contains("Note"));
    }

    #[test]
    fn a_file_without_the_stream_gets_it_with_the_first_added_component() {
        let mut s: Vec<(String, Vec<u8>)> = Vec::new();
        let list = l(&[("Value", "22p")]);
        let want = BTreeMap::from([(
            0,
            Wanted {
                uid: Some("CCCCCCCC"),
                designator: "C1",
                list: &list,
            },
        )]);
        assert_eq!(write_parameters(&mut s, &want).unwrap(), 1);
        let data = &s
            .iter()
            .find(|(n, _)| n == "/PrimitiveParameters/Data")
            .unwrap()
            .1;
        let mut head = b"|PRIMITIVEID=CCCCCCCC|ID=Component#0|VARIANTGUID=|COUNT=1".to_vec();
        head.push(0);
        assert!(data.starts_with(&framed(&head)));
        let header = &s
            .iter()
            .find(|(n, _)| n == "/PrimitiveParameters/Header")
            .unwrap()
            .1;
        assert_eq!(header, &1u32.to_le_bytes());
        // a component of the file cannot get a list in such a file
        let want = BTreeMap::from([(
            0,
            Wanted {
                uid: None,
                designator: "R1",
                list: &list,
            },
        )]);
        let e = write_parameters(&mut Vec::new(), &want).unwrap_err();
        assert!(e.to_string().contains("R1"), "{e}");
    }
}
