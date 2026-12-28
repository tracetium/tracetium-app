//! Pads deleted one by one from a file that lists them by record number (Q-518): GUIDs, unique ids, library links and
//! the drill table lose the entries of the pads that go, and the entries of all others name the same pads as before.
use crate::pad_via_mask_records::{read, streams, with_stream, Tmp};
use std::collections::{BTreeMap, BTreeSet};
use tr_io_refeda::pcbwrite::removal_refusal;
use tr_io_refeda::sample_pads::with_pad_lists;
use tr_model::{mil, Board, BoardBuilder, Contour, Layer, PadId, Point, Rect, RegionKind, Shape};

fn word(d: &[u8], at: usize) -> usize {
    u32::from_le_bytes(d[at..at + 4].try_into().unwrap()) as usize
}

fn texts(d: &[u8]) -> Vec<String> {
    let (mut out, mut at) = (Vec::new(), 0);
    while at < d.len() {
        let n = word(d, at);
        out.push(String::from_utf8_lossy(&d[at + 4..at + 4 + n]).into_owned());
        at += 4 + n;
    }
    out
}

/// What the lists of a file say about each of its pads, by name and place of the pad. Reads the streams on its own.
pub fn entries(file: &[u8]) -> BTreeMap<String, Vec<String>> {
    let s = streams(file);
    let b = read(file);
    let names: Vec<String> = b
        .pads()
        .iter()
        .map(|p| format!("{} {:?}", p.name, p.position))
        .collect();
    let mut out: BTreeMap<String, Vec<String>> =
        names.iter().map(|n| (n.clone(), Vec::new())).collect();
    let mut add = |ix: usize, what: String| out.get_mut(&names[ix]).unwrap().push(what);
    let guids = &s["/PrimitiveGuids/Data"];
    assert_eq!(word(&s["/PrimitiveGuids/Header"], 0), guids.len() / 24);
    for g in guids.chunks(24).filter(|g| word(g, 0) == 0x0E02) {
        add(word(g, 4), format!("guid {:?}", &g[8..]));
    }
    let ids = texts(&s["/UniqueIDPrimitiveInformation/Data"]);
    let count = word(&s["/UniqueIDPrimitiveInformation/Header"], 0);
    assert_eq!(count, ids.len());
    for t in ids {
        let rest = t.strip_prefix("|PRIMITIVEINDEX=").unwrap();
        let (ix, rest) = rest.split_once('|').unwrap();
        add(ix.parse().unwrap(), format!("id {rest}"));
    }
    let links = &s["/PadViaCacheLibraryLinksSection/Data"];
    let count = word(&s["/PadViaCacheLibraryLinksSection/Header"], 0);
    assert_eq!(count, links.len() / 10);
    for l in links.chunks(10).filter(|l| l[5] == 2) {
        add(word(l, 1), format!("link {}", word(l, 6)));
    }
    let drills = &s["/DrillManager/Data"];
    for n in 0..word(drills, 14) {
        add(word(drills, 18 + 4 * n), "drill T1".into());
    }
    out
}

fn without(b: &Board, gone: &[PadId]) -> Board {
    let mut e = BoardBuilder::from_board(b.clone());
    for id in gone {
        e.remove(*id);
    }
    e.build()
}

pub fn listed(t: &Tmp) -> Vec<u8> {
    with_pad_lists(&t.sample()).unwrap()
}

#[test]
fn the_entries_of_the_other_pads_name_the_same_pads() {
    let t = Tmp::new("delete_pads");
    let file = listed(&t);
    let b = read(&file);
    let all: Vec<PadId> = b.pads().iter().map(|p| p.id).collect();
    let before = entries(&file);
    assert!(before.values().all(|e| e.len() >= 3), "{before:?}");
    let n = all.len();
    // 0 and 1 are the pads of R1
    let each = (0..n).map(|i| vec![i]);
    let more = [vec![0, 1], vec![2, n - 1], vec![1, 3, 4], (0..n).collect()];
    for gone in each.chain(more) {
        let ids: Vec<PadId> = gone.iter().map(|i| all[*i]).collect();
        let edited = without(&b, &ids);
        let saved = t.save(&edited, &file).unwrap();
        let after = entries(&saved);
        assert_eq!(after.len(), n - gone.len(), "{gone:?}");
        for (pad, lists) in &after {
            assert_eq!(lists, &before[pad], "{gone:?}");
        }
        let (old, new) = (streams(&file), streams(&saved));
        let changed: BTreeSet<&str> = old
            .iter()
            .filter(|(k, v)| new[*k] != **v)
            .map(|(k, _)| k.split('/').nth(1).unwrap())
            .collect();
        let lists = [
            "DrillManager",
            "PadViaCacheLibraryLinksSection",
            "Pads6",
            "PrimitiveGuids",
            "UniqueIDPrimitiveInformation",
        ];
        let expected = lists
            .into_iter()
            .filter(|l| *l != "DrillManager" || gone.iter().any(|g| *g <= 2));
        assert_eq!(changed, expected.collect::<BTreeSet<_>>(), "{gone:?}");
        assert_eq!(word(&new["/Pads6/Header"], 0), n - gone.len());
        // the vias keep theirs, and a second save changes nothing
        let vias = |s: &BTreeMap<String, Vec<u8>>| {
            let g = s["/PrimitiveGuids/Data"].chunks(24);
            g.filter(|g| word(g, 0) == 0x0F03)
                .map(<[u8]>::to_vec)
                .collect::<Vec<_>>()
        };
        assert_eq!(vias(&old), vias(&new));
        assert_eq!(streams(&t.save(&read(&saved), &saved).unwrap()), new);
    }
}

#[test]
fn a_pad_that_was_cut_and_pasted_is_saved_like_it_was() {
    let t = Tmp::new("cut_paste_pad");
    let file = listed(&t);
    // P2, pad 5, turned by 30 degrees
    let file = with_stream(&file, "/Pads6/Data", |d| {
        let (mut at, mut record) = (0, 0);
        loop {
            at += 1;
            for block in 0..6 {
                if (record, block) == (5, 4) {
                    d[at + 4 + 52..at + 4 + 60].copy_from_slice(&30.0f64.to_le_bytes());
                    return;
                }
                at += 4 + word(d, at);
            }
            record += 1;
        }
    });
    // the file has no other pad like it, and a new record is not made for a turned pad
    let b = read(&file);
    let like = b.pads().iter().find(|p| p.name == "P2").unwrap().clone();
    let mut e = BoardBuilder::from_board(b);
    e.remove(like.id);
    let at = like.position + Point::new(mil(-100.0), mil(50.0));
    let new = e.add_pad_like(&like, at, "P9");
    let net = e.net("NEW");
    e.pad_mut(new).unwrap().net = Some(net);
    let saved = t.save(&e.build(), &file).unwrap();
    let back = read(&saved);
    let pad = back.pads().iter().find(|p| p.name == "P9").unwrap();
    assert_eq!((pad.position, pad.rotation), (at, 30.0));
    assert_eq!(
        (&pad.stack, back.net_name(pad.net)),
        (&like.stack, Some("NEW"))
    );
    let after = entries(&saved);
    assert_eq!(after.len(), back.pads().len());
    let new = &after[&format!("P9 {at:?}")];
    let kinds: Vec<_> = new.iter().map(|e| e.split(' ').next().unwrap()).collect();
    assert_eq!(kinds, ["guid", "id"]);
}

/// The sample board whose first track and via belong to R1.
fn owned(file: &[u8]) -> Vec<u8> {
    let own = |d: &mut Vec<u8>| d[12..14].copy_from_slice(&0u16.to_le_bytes());
    let file = with_stream(file, "/Tracks6/Data", own);
    with_stream(&file, "/Vias6/Data", own)
}

#[test]
fn parts_of_a_component_go_without_it() {
    let t = Tmp::new("delete_parts");
    let file = owned(&listed(&t));
    let b = read(&file);
    let r1 = b
        .components()
        .iter()
        .find(|c| c.designator == "R1")
        .unwrap()
        .id;
    let parts = b.component_parts(r1);
    let (track, via) = (parts.tracks[0].id, parts.vias[0].id);
    let mut e = BoardBuilder::from_board(b.clone());
    e.remove(track);
    e.remove(via);
    let saved = t.save(&e.build(), &file).unwrap();
    let back = read(&saved);
    let parts = back.component_parts(back.components().iter().next().unwrap().id);
    assert_eq!(
        (parts.pads.len(), parts.tracks.len(), parts.vias.len()),
        (2, 0, 0)
    );
    assert_eq!(back.tracks().len(), b.tracks().len() - 1);
    assert_eq!(entries(&saved), entries(&file));
    // its designator stays its designator
    let text = b
        .texts()
        .iter()
        .find(|x| x.component == Some(r1))
        .unwrap()
        .id;
    let mut e = BoardBuilder::from_board(b);
    e.remove(text);
    let refused = t.save(&e.build(), &file).unwrap_err();
    assert!(refused.contains("designator / comment"), "{refused}");
}

#[test]
fn the_regions_of_a_custom_pad_shape_go_with_the_pad() {
    let t = Tmp::new("delete_custom_pad");
    let mut e = BoardBuilder::from_board(read(&listed(&t)));
    let ring = |x: f64| {
        Shape::new(Contour::rect(Rect::new(
            Point::mil(x, 900.0),
            Point::mil(x + 40.0, 950.0),
        )))
    };
    for x in [500.0, 700.0] {
        e.add_region(Layer::Copper(0), ring(x), RegionKind::Copper, None);
    }
    let mut file = t.save(&e.build(), &listed(&t)).unwrap();
    // the first one becomes the shape of pad 3, the second one of pad 5
    for name in ["/Regions6/Data", "/ShapeBasedRegions6/Data"] {
        file = with_stream(&file, name, |d| {
            let key = b"|SUBPOLYINDEX=-1";
            for new in [b"|PADINDEX=000004", b"|PADINDEX=000006"] {
                let at = d.windows(16).rposition(|w| w == key);
                let first = d.windows(16).position(|w| w == key);
                let at = if new[15] == b'4' && first != at {
                    first
                } else {
                    at
                };
                d[at.unwrap()..][..16].copy_from_slice(new);
            }
        });
    }
    let b = read(&file);
    let shapes = |b: &Board| {
        let regions = b.regions().iter();
        let of = regions.filter_map(|r| b.pad(r.pad?).map(|p| p.name.clone()));
        of.collect::<Vec<_>>()
    };
    let names: Vec<String> = b.pads().iter().map(|p| p.name.clone()).collect();
    assert_eq!(shapes(&b), [names[3].as_str(), names[5].as_str()]);
    let pad = b.pads().iter().nth(3).unwrap().id;
    let edited = without(&b, &[pad]);
    assert_eq!(edited.regions().len(), b.regions().len() - 1);
    let saved = t.save(&edited, &file).unwrap();
    assert_eq!(shapes(&read(&saved)), [names[5].as_str()]);
}

#[test]
fn damaged_lists_refuse_the_deletion() {
    let t = Tmp::new("delete_pads_bad");
    let file = listed(&t);
    let huge = |at: usize| move |d: &mut Vec<u8>| d[at..at + 4].fill(0xff);
    let bad = [
        with_stream(&file, "/PrimitiveGuids/Data", |d| d.truncate(50)),
        with_stream(&file, "/UniqueIDPrimitiveInformation/Data", |d| {
            d.truncate(50)
        }),
        with_stream(&file, "/PadViaCacheLibraryLinksSection/Data", |d| {
            d.truncate(15)
        }),
        with_stream(&file, "/DrillManager/Data", |d| d.truncate(16)),
        with_stream(&file, "/DrillManager/Data", huge(4)),
        with_stream(&file, "/DrillManager/Data", huge(8)),
        with_stream(&file, "/DrillManager/Data", huge(14)),
        with_stream(&file, "/UniqueIDPrimitiveInformation/Data", huge(0)),
        // kinds of objects this version does not know
        with_stream(&file, "/PadViaCacheLibraryLinksSection/Data", |d| d[5] = 9),
        with_stream(&file, "/UniqueIDPrimitiveInformation/Data", |d| {
            let at = d.windows(4).position(|w| w == b"=Pad").unwrap();
            d[at + 1..at + 4].copy_from_slice(b"Zap");
        }),
    ];
    assert_eq!(removal_refusal(&file), None);
    for (n, file) in bad.iter().enumerate() {
        let b = read(file);
        let pad = b.pads().iter().next().unwrap().id;
        let e = t.save(&without(&b, &[pad]), file);
        assert!(e.is_err(), "{n}");
        // the window knows it before anything is deleted
        let why = removal_refusal(file).unwrap_or_else(|| panic!("{n}"));
        assert!(e.unwrap_err().contains(&why), "{n}: {why}");
    }
}

/// An entry that names a pad or a component by a record number that is not a number refuses the deletion before
/// anything goes (PR 272 r2-1): the pass would keep the entry while the object it names is gone. `kind` = the kind the
/// entry names; deleting pad record 2 is refused with the same reason the window gives, and the file stays as it was.
fn refused_for_an_unreadable_record_number(t: &Tmp, file: &[u8], kind: &str) {
    let why = removal_refusal(file).unwrap_or_else(|| panic!("{kind}: not refused"));
    assert!(
        why.contains("UniqueIDPrimitiveInformation")
            && why.contains("PRIMITIVEINDEX=Z")
            && why.contains(kind),
        "{why}"
    );
    let b = read(file);
    let pad = b.pads().iter().nth(2).unwrap().id;
    // a refused save leaves the file as it was (Tmp::save checks it)
    let refused = t.save(&without(&b, &[pad]), file).unwrap_err();
    assert!(refused.contains(&why), "{kind}: {refused}");
}

#[test]
fn a_pad_entry_with_an_unreadable_record_number_refuses_the_deletion() {
    let t = Tmp::new("delete_pads_index");
    let file = with_stream(&listed(&t), "/UniqueIDPrimitiveInformation/Data", |d| {
        let at = d
            .windows(17)
            .position(|w| w == b"PRIMITIVEINDEX=2|")
            .unwrap();
        d[at + 15] = b'Z';
    });
    refused_for_an_unreadable_record_number(&t, &file, "Pad");
}

#[test]
fn a_component_entry_with_an_unreadable_record_number_refuses_the_deletion() {
    let t = Tmp::new("delete_pads_comp_index");
    let file = with_stream(&listed(&t), "/UniqueIDPrimitiveInformation/Data", |d| {
        let text = b"|PRIMITIVEINDEX=Z|PRIMITIVEOBJECTID=Component|UNIQUEID=ZZZZZZZZ\0";
        d.extend((text.len() as u32).to_le_bytes());
        d.extend(text);
    });
    let file = with_stream(&file, "/UniqueIDPrimitiveInformation/Header", |d| {
        let n = word(d, 0) as u32 + 1;
        d[0..4].copy_from_slice(&n.to_le_bytes());
    });
    refused_for_an_unreadable_record_number(&t, &file, "Component");
}

/// Every kind of dimension reference to a pad: the deleted pad leaves a free point, the later pad stays measured
/// under its new record number.
#[test]
fn a_dimension_lets_go_of_a_deleted_pad_and_keeps_the_other() {
    let t = Tmp::new("delete_measured_pad");
    let path = t.0.join("dimensions.PcbDoc");
    tr_io_refeda::sample::write_dimensions_pcbdoc(&path).unwrap();
    let file = std::fs::read(&path).unwrap();
    let b = read(&file);
    let pad = |b: &Board, name: &str| b.pads().iter().find(|p| p.name == name).map(|p| p.id);
    let users = |b: &Board, name: &str| {
        let id = pad(b, name).map(tr_model::ObjectId::from);
        let dims = b.dimensions().iter();
        dims.filter(|d| id.is_some() && d.measured.contains(&id))
            .count()
    };
    let (a1, a2) = (users(&b, "A1"), users(&b, "A2"));
    assert!(a1 > 0 && a2 > 0);
    let saved = t
        .save(&without(&b, &[pad(&b, "A1").unwrap()]), &file)
        .unwrap();
    let back = read(&saved);
    assert_eq!(back.dimensions().len(), b.dimensions().len());
    assert_eq!((pad(&back, "A1"), users(&back, "A2")), (None, a2));
    let dims = String::from_utf8_lossy(&streams(&saved)["/Dimensions6/Data"]).into_owned();
    assert!(dims.contains("PRIM=-1|"), "{dims}");
    assert_eq!(
        streams(&t.save(&back, &saved).unwrap()),
        streams(&saved),
        "a second save changes nothing"
    );
}
