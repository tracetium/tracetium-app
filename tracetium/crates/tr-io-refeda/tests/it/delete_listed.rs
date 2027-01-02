//! Vias, tracks, fills and other parts deleted from a file whose lists name them by record number: the drill table, the
//! library links, the unions and the stored violations name the same objects afterwards.
use crate::pad_via_mask_records::{read, streams, with_stream, Tmp};
use std::collections::BTreeMap;
use tr_io_refeda::sample_pads::with_pad_lists;
use tr_model::{mil, Board, BoardBuilder, Contour, Layer, ObjectId, Point, RegionKind, Shape};

const VIOLATION: &str = "/TClearanceViolation/Data";
const UNION: &str = "/SharedUnion/Data";
const LINKS: &str = "/PadViaCacheLibraryLinksSection/Data";
const DRILLS: &str = "/DrillManager/Data";

fn word(d: &[u8], at: usize) -> usize {
    u32::from_le_bytes(d[at..at + 4].try_into().unwrap()) as usize
}

/// Each object by its kind and record number, told apart by its place.
fn objects(b: &Board) -> BTreeMap<(&'static str, usize), (ObjectId, String)> {
    let mut out = BTreeMap::new();
    macro_rules! kind {
        ($name:literal, $store:ident, $place:expr) => {
            for (ix, x) in b.$store().iter().enumerate() {
                let place = format!("{} {:?}", $name, $place(x));
                out.insert(($name, ix), (x.id.into(), place));
            }
        };
    }
    kind!("Pad", pads, |p: &tr_model::Pad| p.position);
    kind!("Via", vias, |v: &tr_model::Via| v.position);
    kind!("Track", tracks, |t: &tr_model::Track| (t.start, t.end));
    kind!("Fill", fills, |f: &tr_model::Fill| (f.corner1, f.corner2));
    out
}

fn text(t: &str) -> Vec<u8> {
    let mut out = (t.len() as u32 + 1).to_le_bytes().to_vec();
    out.extend(t.bytes());
    out.push(0);
    out
}

fn texts(d: &[u8]) -> Vec<String> {
    let (mut out, mut at) = (Vec::new(), 0);
    while at < d.len() {
        let n = word(d, at);
        out.push(String::from_utf8_lossy(&d[at + 4..at + 3 + n]).into_owned());
        at += 4 + n;
    }
    out
}

/// What the lists say, with the place of an object instead of its number. Reads the streams on its own.
fn said(file: &[u8]) -> Vec<String> {
    let (s, b) = (streams(file), read(file));
    let all = objects(&b);
    let place = |kind: &'static str, ix: usize| match all.get(&(kind, ix)) {
        Some((_, place)) => place.clone(),
        None => format!("{kind} {ix} IS NOT THERE"),
    };
    let mut out = Vec::new();
    assert_eq!(
        word(&s["/PadViaCacheLibraryLinksSection/Header"], 0),
        s[LINKS].len() / 10
    );
    for l in s[LINKS].chunks(10) {
        let kind = if l[5] == 2 { "Pad" } else { "Via" };
        out.push(format!("link {} {}", word(l, 6), place(kind, word(l, 1))));
    }
    let d = &s[DRILLS];
    let mut at = 14;
    for kind in ["Pad", "Via"] {
        let n = word(d, at);
        out.extend((1..=n).map(|k| format!("drill {}", place(kind, word(d, at + 4 * k)))));
        at += 4 + 4 * n;
    }
    assert_eq!(at, d.len());
    for (name, keys) in [
        (
            VIOLATION,
            ["PRIM1ID", "PRIM1INDEX", "PRIM2ID", "PRIM2INDEX"],
        ),
        (
            UNION,
            ["OBJECTID", "PRIMITIVEINDEX", "REF0OBJID", "REF0INDEX"],
        ),
    ] {
        let records = texts(&s[name]);
        assert_eq!(word(&s[&name.replace("Data", "Header")], 0), records.len());
        for r in records {
            let value = |key: &str| {
                let hit = r
                    .split('|')
                    .find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='));
                hit.unwrap().to_string()
            };
            let of = |id: &str, ix: &str| {
                let kind = ["Pad", "Via", "Track", "Fill"]
                    .into_iter()
                    .find(|k| *k == value(id));
                place(kind.unwrap(), value(ix).parse().unwrap())
            };
            let pair = [of(keys[0], keys[1]), of(keys[2], keys[3])];
            out.push(format!("{name} {} with {}", pair[0], pair[1]));
        }
    }
    out
}

/// The sample board with three more vias and a fill, all its lists, a violation and a union for every pair of
/// neighbours in the list of all objects.
fn listed(t: &Tmp) -> Vec<u8> {
    let file = t.sample();
    let mut b = BoardBuilder::from_board(read(&file));
    for x in [900.0, 1000.0, 1100.0] {
        b.add_via(Point::mil(x, 900.0), mil(30.0), mil(15.0), None);
    }
    for x in [100.0, 1200.0] {
        let end = Point::mil(x, 700.0);
        b.add_track(Layer::Copper(0), Point::mil(x, 600.0), end, mil(8.0), None);
    }
    let file = with_pad_lists(&t.save(&b.build(), &file).unwrap()).unwrap();
    let all: Vec<_> = objects(&read(&file)).into_keys().collect();
    let (mut violations, mut unions) = (Vec::new(), Vec::new());
    for w in all.windows(2) {
        let [(a, i), (b, j)] = [w[0], w[1]];
        violations.extend(text(&format!(
            "|PRIM1ID={a}|PRIM1INDEX={i}|PRIM2ID={b}|PRIM2INDEX={j}|NAME=N"
        )));
        unions.extend(text(&format!(
            "|OBJECTID={a}|PRIMITIVEINDEX={i}|REF0OBJID={b}|REF0INDEX={j}"
        )));
    }
    let count = (all.len() as u32 - 1).to_le_bytes().to_vec();
    let file = with_list(file, VIOLATION, &violations, &count);
    with_list(file, UNION, &unions, &count)
}

fn with_list(file: Vec<u8>, name: &str, data: &[u8], count: &[u8]) -> Vec<u8> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
    c.create_storage(name.trim_end_matches("/Data")).unwrap();
    for (n, d) in [
        (name.to_string(), data),
        (name.replace("Data", "Header"), count),
    ] {
        std::io::Write::write_all(&mut c.create_stream(n).unwrap(), d).unwrap();
    }
    c.flush().unwrap();
    c.into_inner().into_inner()
}

#[test]
fn the_lists_name_the_same_objects_after_a_deletion() {
    let t = Tmp::new("delete_listed");
    let file = listed(&t);
    let b = read(&file);
    let all = objects(&b);
    let before = said(&file);
    assert!(!before.iter().any(|l| l.contains("IS NOT THERE")));
    let free = |k: &&(&str, usize)| match k.0 {
        "Via" => b.vias().iter().nth(k.1).unwrap().component.is_none(),
        "Track" => b.tracks().iter().nth(k.1).unwrap().component.is_none(),
        "Pad" => b.pads().iter().nth(k.1).unwrap().component.is_none(),
        _ => true,
    };
    let keys: Vec<_> = all.keys().filter(free).copied().collect();
    let vias = keys.iter().filter(|k| k.0 == "Via").count();
    let tracks = keys.iter().filter(|k| k.0 == "Track").count();
    assert!(vias >= 4 && tracks >= 3, "{keys:?}");
    let each = keys.iter().map(|k| vec![*k]);
    let several = [vec![("Via", 0), ("Via", 2), ("Track", 1)], keys.clone()];
    for gone in each.chain(several) {
        let mut e = BoardBuilder::from_board(b.clone());
        for k in &gone {
            e.remove(all[k].0);
        }
        let saved = t.save(&e.build(), &file).unwrap();
        let places: Vec<&String> = gone.iter().map(|k| &all[k].1).collect();
        let expected = before
            .iter()
            .filter(|l| !places.iter().any(|p| l.contains(*p)));
        assert_eq!(
            said(&saved),
            expected.cloned().collect::<Vec<_>>(),
            "{gone:?}"
        );
    }
}

/// A pour that gets more pieces than it had moves the free regions behind it in the file.
#[test]
fn a_poured_polygon_moves_the_numbers_of_later_regions() {
    let t = Tmp::new("pour_listed");
    let file = t.sample();
    // clockwise, as the file has its pieces
    let square = |x: f64| {
        let corners = [(x, 720.0), (x + 20.0, 720.0), (x + 20.0, 700.0), (x, 700.0)];
        Shape::new(Contour::from_points(corners.map(|(x, y)| Point::mil(x, y))))
    };
    let mut b = BoardBuilder::from_board(read(&file));
    b.add_region(Layer::Copper(1), square(100.0), RegionKind::Copper, None);
    let file = t.save(&b.build(), &file).unwrap();
    let count = |f: &[u8]| word(&streams(f)["/Regions6/Header"], 0);
    let last = count(&file) - 1;
    let entry = text(&format!(
        "|PRIM1ID=Region|PRIM1INDEX={last}|PRIM2ID=Via|PRIM2INDEX=0"
    ));
    let file = with_list(file, VIOLATION, &entry, &1u32.to_le_bytes());
    let mut b = BoardBuilder::from_board(read(&file));
    let pour = read(&file).polygons().iter().next().unwrap().id;
    b.polygon_mut(pour).unwrap().fill = Some([500.0, 550.0, 600.0].map(square).to_vec());
    let saved = t.save(&b.build(), &file).unwrap();
    assert!(count(&saved) > last + 1, "the pour has more pieces");
    let new = format!("|PRIM1INDEX={}|", count(&saved) - 1);
    let list = texts(&streams(&saved)[VIOLATION]);
    assert!(list[0].contains(&new), "{list:?}");
}

/// A list that cannot be read is left alone; the via is deleted and the other lists are right.
#[test]
fn a_damaged_list_does_not_keep_the_board_from_being_saved() {
    let t = Tmp::new("damaged_listed");
    let file = listed(&t);
    let b = read(&file);
    let mut e = BoardBuilder::from_board(b.clone());
    e.remove(b.vias().iter().next().unwrap().id);
    let e = e.build();
    let whole = streams(&t.save(&e, &file).unwrap());
    for name in [VIOLATION, UNION, LINKS, DRILLS] {
        for cut in [1, 3, 7] {
            let damaged = with_stream(&file, name, |d| d.truncate(d.len() - cut));
            let saved = streams(&t.save(&e, &damaged).unwrap());
            assert_eq!(saved[name], streams(&damaged)[name], "{name} {cut}");
            for other in [VIOLATION, UNION, LINKS, DRILLS] {
                assert!(other == name || saved[other] == whole[other], "{name}");
            }
        }
        // counts and lengths of any size
        for at in [0, 4, 8] {
            let damaged = with_stream(&file, name, |d| d[at..at + 4].fill(0xff));
            t.save(&e, &damaged).unwrap();
        }
    }
}

/// One record number that is not a number: a deleted via is saved, that number stays as it was and all others follow.
/// A deleted pad goes in the removal pass, which refuses such a file.
#[test]
fn one_unreadable_record_number_does_not_stop_the_others() {
    let t = Tmp::new("unreadable_number");
    let file = listed(&t);
    let b = read(&file);
    let without = |id: ObjectId| {
        let mut e = BoardBuilder::from_board(b.clone());
        e.remove(id);
        e.build()
    };
    let via = without(b.vias().iter().next().unwrap().id.into());
    let pad = without(b.pads().iter().next().unwrap().id.into());
    // the first list entry is copied with its first number spoilt
    let key = "PRIMITIVEINDEX=";
    let good = texts(&streams(&file)[UNION])[0].clone();
    let at = good.find(key).unwrap() + key.len();
    let bad = format!("{}Z{}", &good[..at], &good[at + 1..]);
    let damaged = with_stream(&file, UNION, |d| d.extend(text(&bad)));
    let whole = texts(&streams(&t.save(&via, &file).unwrap())[UNION]);
    let saved = texts(&streams(&t.save(&via, &damaged).unwrap())[UNION]);
    assert_ne!(
        whole,
        texts(&streams(&file)[UNION]),
        "the deletion moves numbers"
    );
    assert_eq!(saved[..whole.len()], whole[..]);
    assert!(saved[whole.len()].contains("PRIMITIVEINDEX=Z"));
    let refused = t.save(&pad, &damaged).unwrap_err();
    assert!(refused.contains("not a record number"), "{refused}");
}

/// The board saved over `file`, and what the save says about it.
fn told(t: &Tmp, b: &Board, file: &[u8]) -> (BTreeMap<String, Vec<u8>>, Vec<String>) {
    let target = t.0.join("told.PcbDoc");
    let stats = tr_io_refeda::pcbwrite::write_pcbdoc(b, file, &target).unwrap();
    (streams(&std::fs::read(&target).unwrap()), stats.notes)
}

/// The user reads which list the save could not follow: one number of an entry, or the whole list.
#[test]
fn a_save_says_what_it_could_not_read_in_the_lists() {
    let t = Tmp::new("lists_told");
    let file = listed(&t);
    let b = read(&file);
    let mut e = BoardBuilder::from_board(b.clone());
    e.remove(b.vias().iter().next().unwrap().id);
    let e = e.build();
    assert_eq!(told(&t, &e, &file).1, Vec::<String>::new());

    let spoilt = "|OBJECTID=Via|PRIMITIVEINDEX=Z|REF0OBJID=Via|REF0INDEX=1";
    let one = with_stream(&file, UNION, |d| d.extend(text(spoilt)));
    let (saved, notes) = told(&t, &e, &one);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("SharedUnion") && notes[0].contains("PRIMITIVEINDEX=Z, Via"));
    let last = texts(&saved[UNION]).pop().unwrap();
    assert_eq!(last, spoilt.replace("REF0INDEX=1", "REF0INDEX=0"));
    // nothing moves, nothing to say
    assert!(told(&t, &b, &one).1.is_empty());

    for name in [VIOLATION, UNION, LINKS, DRILLS] {
        let cut = with_stream(&file, name, |d| d.truncate(d.len() - 1));
        let notes = told(&t, &e, &cut).1;
        assert_eq!(notes.len(), 1, "{name}: {notes:?}");
        let list = name.trim_start_matches('/').trim_end_matches("/Data");
        assert!(notes[0].contains(list) && notes[0].contains("cannot be read"));
    }

    let ids = "/UniqueIDPrimitiveInformation/Data";
    let spoilt = "|PRIMITIVEINDEX=Z|PRIMITIVEOBJECTID=Via|UNIQUEID=ZZZZZZZZ";
    let one = with_stream(&file, ids, |d| d.extend(text(spoilt)));
    let (saved, notes) = told(&t, &e, &one);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("UniqueIDPrimitiveInformation"));
    assert!(texts(&saved[ids]).iter().any(|r| r == spoilt));
}

/// An entry of a damaged file names the via behind the last one: a via added in the save that deletes another does
/// not get it.
#[test]
fn a_new_via_does_not_get_the_entry_of_a_number_past_the_end() {
    let t = Tmp::new("past_the_end");
    let file = listed(&t);
    let b = read(&file);
    let n = b.vias().len();
    let entry = format!("|OBJECTID=Via|PRIMITIVEINDEX={n}|REF0OBJID=Via|REF0INDEX=1");
    let file = with_stream(&file, UNION, |d| d.extend(text(&entry)));
    let mut e = BoardBuilder::from_board(b.clone());
    e.remove(b.vias().iter().next().unwrap().id);
    e.add_via(Point::mil(1300.0, 900.0), mil(30.0), mil(15.0), None);
    let (saved, _) = told(&t, &e.build(), &file);
    let last = texts(&saved[UNION]).pop().unwrap();
    assert_eq!(last, entry.replace("REF0INDEX=1", "REF0INDEX=0"));
}

/// One sentence for a list however many of its entries cannot be read, and none for an entry that goes.
#[test]
fn unreadable_entries_of_one_list_are_told_in_one_sentence() {
    let t = Tmp::new("told_once");
    let file = listed(&t);
    let b = read(&file);
    let mut e = BoardBuilder::from_board(b.clone());
    e.remove(b.vias().iter().next().unwrap().id);
    let e = e.build();
    let ids = "/UniqueIDPrimitiveInformation/Data";
    let union = "|OBJECTID=Via|PRIMITIVEINDEX=Z|REF0OBJID=Via|REF0INDEX=Y";
    let id = "|PRIMITIVEINDEX=Z|PRIMITIVEOBJECTID=Via|UNIQUEID=ZZZZZZZZ";
    for (name, spoilt) in [(UNION, union), (ids, id)] {
        let many = with_stream(&file, name, |d| {
            (0..4).for_each(|_| d.extend(text(spoilt)));
        });
        let (saved, notes) = told(&t, &e, &many);
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(
            notes[0].contains("4 entries") && notes[0].contains("PRIMITIVEINDEX=Z, Via"),
            "{notes:?}"
        );
        assert_eq!(notes[0].matches("INDEX=").count(), 1, "{notes:?}");
        let kept = texts(&saved[name]).iter().filter(|r| *r == spoilt).count();
        assert_eq!(kept, 4, "{name}");
    }
    // the entry names the deleted via too: it goes, so nothing was saved as it was
    let gone = "|OBJECTID=Via|PRIMITIVEINDEX=Z|REF0OBJID=Via|REF0INDEX=0";
    let one = with_stream(&file, UNION, |d| d.extend(text(gone)));
    let (saved, notes) = told(&t, &e, &one);
    assert!(!texts(&saved[UNION]).iter().any(|r| r.contains("INDEX=Z")));
    assert!(notes.is_empty(), "{notes:?}");
}

/// The unique id and the GUID of a number behind the last via or pad stay at that number.
#[test]
fn a_new_via_does_not_get_the_ids_of_a_number_past_the_end() {
    let t = Tmp::new("ids_past_the_end");
    let file = listed(&t);
    let b = read(&file);
    let ids = "/UniqueIDPrimitiveInformation/Data";
    let guids = "/PrimitiveGuids/Data";
    let (vias, pads) = (b.vias().len(), b.pads().len());
    let entry = |kind: &str, n: usize| {
        format!("|PRIMITIVEINDEX={n}|PRIMITIVEOBJECTID={kind}|UNIQUEID=PASTEND1")
    };
    let guid = |kind: u32, n: usize| {
        let mut g = [kind.to_le_bytes(), (n as u32).to_le_bytes()].concat();
        g.extend([0xA5; 16]);
        g
    };
    for (kind, code, n) in [("Via", 0x0F03, vias), ("Pad", 0x0E02, pads)] {
        let file = with_stream(&file, ids, |d| d.extend(text(&entry(kind, n))));
        let file = with_stream(&file, guids, |d| d.extend(guid(code, n)));
        let mut e = BoardBuilder::from_board(b.clone());
        if kind == "Via" {
            e.remove(b.vias().iter().next().unwrap().id);
            e.add_via(Point::mil(1300.0, 900.0), mil(30.0), mil(15.0), None);
        } else {
            e.remove(b.pads().iter().next().unwrap().id);
        }
        let (saved, _) = told(&t, &e.build(), &file);
        assert!(texts(&saved[ids]).contains(&entry(kind, n)), "{kind}");
        let (all, _) = saved[guids].as_chunks::<24>();
        assert!(all.iter().any(|g| g[..] == guid(code, n)), "{kind}");
    }
}

/// More vias are added than deleted, so a new one gets the number that damaged entries name: they are left out and
/// the save says so, once for each list. Also when nothing is deleted. An entry farther behind stays.
#[test]
fn new_vias_do_not_inherit_the_entries_of_numbers_past_the_end() {
    let t = Tmp::new("taken_numbers");
    let file = listed(&t);
    let b = read(&file);
    let n = b.vias().len();
    let (ids, guids) = ("/UniqueIDPrimitiveInformation/Data", "/PrimitiveGuids/Data");
    let id = |n: usize| format!("|PRIMITIVEINDEX={n}|PRIMITIVEOBJECTID=Via|UNIQUEID=FOREIGN{n}");
    let guid = |n: usize| {
        let mut g = [0x0F03u32.to_le_bytes(), (n as u32).to_le_bytes()].concat();
        g.extend([0xA5; 16]);
        g
    };
    let union = |n: usize| format!("|OBJECTID=Via|PRIMITIVEINDEX={n}|REF0OBJID=Via|REF0INDEX=1");
    let mut bad = file.clone();
    for n in [n, n + 7] {
        bad = with_stream(&bad, UNION, |d| d.extend(text(&union(n))));
        bad = with_stream(&bad, ids, |d| d.extend(text(&id(n))));
        bad = with_stream(&bad, guids, |d| d.extend(guid(n)));
    }
    let edited = |delete: usize| {
        let mut e = BoardBuilder::from_board(b.clone());
        for v in b.vias().iter().take(delete) {
            e.remove(v.id);
        }
        for k in 0..2 {
            let at = Point::mil(1300.0 + 50.0 * k as f64, 900.0);
            e.add_via(at, mil(30.0), mil(15.0), None);
        }
        e.build()
    };
    for delete in [1, 0] {
        let e = edited(delete);
        let (saved, notes) = told(&t, &e, &bad);
        assert_eq!(e.vias().len(), n + 2 - delete);
        for name in [
            "SharedUnion",
            "UniqueIDPrimitiveInformation",
            "PrimitiveGuids",
        ] {
            let said = notes.iter().filter(|s| s.contains(name));
            assert_eq!(said.count(), 1, "{notes:?}");
        }
        assert_eq!(notes.len(), 3, "{notes:?}");
        // the lists are those of the sound file and the entries far behind
        let sound = told(&t, &e, &file).0;
        let far = union(n + 7).replace("REF0INDEX=1", &format!("REF0INDEX={}", 1 - delete));
        let mut want = texts(&sound[UNION]);
        want.push(far);
        assert_eq!(texts(&saved[UNION]), want);
        let mut want = texts(&sound[ids]);
        want.push(id(n + 7));
        assert_eq!(texts(&saved[ids]), want);
        let (all, _) = saved[guids].as_chunks::<24>();
        let of_via = |ix: usize| {
            let head = guid(ix)[..8].to_vec();
            all.iter().filter(|g| g[..8] == head[..]).count()
        };
        assert!((0..e.vias().len()).all(|ix| of_via(ix) <= 1), "two GUIDs");
        assert!(!all.iter().any(|g| g[..] == guid(n)));
        assert!(all.iter().any(|g| g[..] == guid(n + 7)));
        let header = &saved["/UniqueIDPrimitiveInformation/Header"];
        assert_eq!(word(header, 0), texts(&saved[ids]).len());
        assert_eq!(word(&saved["/PrimitiveGuids/Header"], 0), all.len());
    }
    // a sound file: nothing to say
    assert!(told(&t, &edited(1), &file).1.is_empty());
}

#[test]
fn the_first_arc_does_not_inherit_entries_from_an_absent_stream() {
    let t = Tmp::new("first_arc_lists");
    let file = listed(&t);
    assert!(!streams(&file).contains_key("/Arcs6/Data"));
    let ids = "/UniqueIDPrimitiveInformation/Data";
    let guids = "/PrimitiveGuids/Data";
    let id = "|PRIMITIVEINDEX=0|PRIMITIVEOBJECTID=Arc|UNIQUEID=FOREIGN0";
    let mut guid = [0x0D01u32.to_le_bytes(), 0u32.to_le_bytes()].concat();
    guid.extend([0xA5; 16]);
    let file = with_stream(&file, ids, |d| d.extend(text(id)));
    let file = with_stream(&file, guids, |d| d.extend_from_slice(&guid));
    let union = text("|OBJECTID=Arc|PRIMITIVEINDEX=0");
    let file = with_stream(&file, UNION, |d| d.extend(union));
    let b = read(&file);
    let unchanged = told(&t, &b, &file);
    assert!(unchanged.1.is_empty());
    for name in [ids, guids, UNION] {
        assert_eq!(unchanged.0[name], streams(&file)[name]);
    }
    let mut e = BoardBuilder::from_board(b);
    e.add_arc(
        Layer::Copper(0),
        Point::mil(1000.0, 1000.0),
        mil(50.0),
        0.0,
        90.0,
        mil(10.0),
        None,
    );
    let (saved, notes) = told(&t, &e.build(), &file);
    assert!(!texts(&saved[ids]).iter().any(|r| r == id));
    let arc_guids: Vec<_> = saved[guids]
        .chunks_exact(24)
        .filter(|g| word(g, 0) == 0x0D01 && word(g, 4) == 0)
        .collect();
    assert_eq!(arc_guids.len(), 1);
    assert_ne!(arc_guids[0], guid);
    assert!(!texts(&saved[UNION])
        .iter()
        .any(|r| r.contains("OBJECTID=Arc")));
    for name in [ids, UNION] {
        assert_eq!(
            word(&saved[&name.replace("Data", "Header")], 0),
            texts(&saved[name]).len()
        );
    }
    assert_eq!(
        word(&saved["/PrimitiveGuids/Header"], 0),
        saved[guids].len() / 24
    );
    for name in [
        "UniqueIDPrimitiveInformation",
        "PrimitiveGuids",
        "SharedUnion",
    ] {
        assert_eq!(
            notes.iter().filter(|n| n.contains(name)).count(),
            1,
            "{notes:?}"
        );
    }
    assert_eq!(notes.len(), 3, "{notes:?}");
}

fn parameter_groups(n: usize, appurtenance: &str) -> Vec<u8> {
    let app = if appurtenance.is_empty() {
        String::new()
    } else {
        format!("|APPURTENANCE={appurtenance}")
    };
    [n, n + 7]
        .into_iter()
        .flat_map(|ix| {
            [
                text(&format!(
                    "|PRIMITIVEID=FOREIGN{ix}|ID=Component#{ix}{app}|VARIANTGUID=|COUNT=1"
                )),
                text("|NAME=Value|VALUE=FOREIGN|ISIMPORTED=TRUE"),
            ]
            .concat()
        })
        .collect()
}

fn with_parameters(file: Vec<u8>, data: &[u8]) -> Vec<u8> {
    let name = "/PrimitiveParameters/Data";
    let groups = texts(data)
        .iter()
        .filter(|r| r.contains("|PRIMITIVEID="))
        .count();
    let count = u32::try_from(groups).unwrap().to_le_bytes();
    if streams(&file).contains_key(name) {
        let file = with_stream(&file, name, |d| *d = data.to_vec());
        with_stream(&file, "/PrimitiveParameters/Header", |d| {
            *d = count.to_vec()
        })
    } else {
        with_list(file, name, data, &count)
    }
}

#[test]
fn past_end_component_parameters_keep_their_numbers_after_removal() {
    let t = Tmp::new("past_end_component_removal");
    let file = t.sample();
    let n = read(&file).components().len();
    let data = parameter_groups(n, "System");
    let file = with_parameters(file, &data);
    let b = read(&file);
    let mut e = BoardBuilder::from_board(b.clone());
    e.remove(b.components().iter().nth(1).unwrap().id);
    let (saved, notes) = told(&t, &e.build(), &file);
    assert_eq!(saved["/PrimitiveParameters/Data"], data);
    assert_eq!(word(&saved["/PrimitiveParameters/Header"], 0), 2);
    assert!(notes.is_empty(), "{notes:?}");
}

#[test]
fn new_components_do_not_inherit_past_end_parameter_groups() {
    let t = Tmp::new("past_end_component_addition");
    let file = t.sample();
    let n = read(&file).components().len();
    for app in ["", "System", "Footprint"] {
        let data = parameter_groups(n, app);
        for params in [None, Some(vec![("Value".into(), "REAL".into())])] {
            // A copied component must agree with its donor about whether it has an own parameter list.
            let mut contents = if params.is_some() {
                streams(&file)["/PrimitiveParameters/Data"].clone()
            } else {
                Vec::new()
            };
            contents.extend_from_slice(&data);
            let file = with_parameters(file.clone(), &contents);
            let b = read(&file);
            let unchanged = told(&t, &b, &file);
            assert_eq!(unchanged.0["/PrimitiveParameters/Data"], contents);
            assert!(unchanged.1.is_empty());
            let src = b.components().iter().next().unwrap();
            assert_eq!(src.user_parameters.is_some(), params.is_some());
            for delete in [0, 1] {
                for add in [1, 2] {
                    let mut e = BoardBuilder::from_board(b.clone());
                    if delete == 1 {
                        e.remove(b.components().iter().nth(1).unwrap().id);
                    }
                    for ix in 0..add {
                        let mut copy = src.clone();
                        copy.designator = format!("R{}", 90 + ix);
                        copy.user_parameters = params.clone();
                        let mut parts = b.component_parts(src.id);
                        for tx in &mut parts.texts {
                            if tx.role == tr_model::TextRole::Designator {
                                tx.text = copy.designator.clone();
                            }
                        }
                        let id = e.add_component_copy(&copy, &parts);
                        e.translate(id, Point::mil(50.0 * (ix + 1) as f64, 30.0));
                    }
                    let e = e.build();
                    let (saved, notes) = told(&t, &e, &file);
                    let records = texts(&saved["/PrimitiveParameters/Data"]);
                    let collision = add > delete;
                    let foreign = |ix| {
                        records
                            .iter()
                            .any(|r| r.contains(&format!("PRIMITIVEID=FOREIGN{ix}|")))
                    };
                    assert_eq!(foreign(n), !collision, "{app} {delete} {add} {params:?}");
                    assert!(foreign(n + 7));
                    if !collision {
                        let expected = texts(&data).into_iter().take(2).collect::<Vec<_>>();
                        assert!(records.windows(2).any(|w| w == expected));
                    }
                    let expected_far = texts(&data).into_iter().skip(2).collect::<Vec<_>>();
                    assert!(records.windows(2).any(|w| w == expected_far));
                    let groups = records
                        .iter()
                        .filter(|r| r.contains("|PRIMITIVEID="))
                        .count();
                    assert_eq!(word(&saved["/PrimitiveParameters/Header"], 0), groups);
                    assert_eq!(notes.len(), usize::from(collision), "{notes:?}");
                    if collision {
                        assert!(notes[0].contains("PrimitiveParameters"));
                    }
                }
            }
        }
    }
}
