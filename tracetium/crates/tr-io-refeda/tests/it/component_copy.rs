//! UX baseline gap 7b – a pasted component (board Edit › Copy / Paste of a component) is saved by the PcbDoc writer as
//! a copy of the template component's records in every stream: `Components6` (moved, new `UNIQUEID`, schematic link
//! cut), pads / tracks / arcs / fills / regions / texts / 3D bodies with the new component index, the parameter groups
//! (`PrimitiveParameters`), pad unique ids, pad library links and `PrimitiveGuids` entries. Synthetic sample.
use std::io::Read;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, mm, Board, BoardBuilder, ComponentId, Point, TextRole};

fn stream(bytes: &[u8], name: &str) -> Option<Vec<u8>> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).ok()?;
    let mut s = c.open_stream(name).ok()?;
    let mut v = Vec::new();
    s.read_to_end(&mut v).ok()?;
    Some(v)
}

fn header(bytes: &[u8], name: &str) -> Option<u32> {
    stream(bytes, name).and_then(|h| {
        h.get(0..4)
            .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
    })
}

fn text_recs(d: &[u8]) -> Vec<String> {
    let (mut i, mut v) = (0, Vec::new());
    while i + 4 <= d.len() {
        let n = u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize;
        v.push(String::from_utf8_lossy(&d[i + 4..(i + 4 + n).min(d.len())]).to_string());
        i += 4 + n;
    }
    v
}

fn guid_count(bytes: &[u8], kind: u32) -> usize {
    stream(bytes, "/PrimitiveGuids/Data")
        .unwrap_or_default()
        .chunks_exact(24)
        .filter(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]) == kind)
        .count()
}

/// What the editor's paste does (tr-edit `BoardEditor::paste` of a clipboard component): a copy with every part, the
/// designator text following the new designator, moved by `d`.
fn paste_copy(board: &Board, c: ComponentId, des: &str, d: Point) -> (Board, ComponentId) {
    let comp = board.component(c).unwrap().clone();
    let mut parts = board.component_parts(c);
    for t in &mut parts.texts {
        if t.role == TextRole::Designator && t.text == comp.designator {
            t.text = des.to_string();
        }
    }
    for t in &mut parts.tracks {
        t.union_index = 0;
    }
    for a in &mut parts.arcs {
        a.union_index = 0;
    }
    let mut nc = comp.clone();
    nc.designator = des.to_string();
    let mut b = BoardBuilder::from_board(board.clone());
    let id = b.add_component_copy(&nc, &parts);
    b.translate(id, d);
    (b.build(), id)
}

/// Paste a copy of the component with the most parts (pads first) 5 mm right / 3 mm up, save, read back, check.
fn copy_one(name: &str, bytes: &[u8]) -> bool {
    let (board, _) = read_pcbdoc_bytes("t", bytes).unwrap();
    let Some(src) = board
        .components()
        .iter()
        .max_by_key(|c| {
            let p = board.component_parts(c.id);
            (p.pads.len(), p.bodies.len(), p.len())
        })
        .map(|c| c.id)
    else {
        eprintln!("{name}: no component – skipped");
        return false;
    };
    let q = |v| tr_model::units::from_refeda(tr_model::units::to_refeda(v));
    let d = Point::new(q(mm(5.0)), q(mm(3.0)));
    let (edited, nid) = paste_copy(&board, src, "ZZ901", d);
    let dir =
        std::env::temp_dir().join(format!("tr_compcopy_{}_{}", std::process::id(), name.len()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("t.PcbDoc");
    let stats = write_pcbdoc(&edited, bytes, &out).unwrap_or_else(|e| panic!("{name}: {e}"));
    let written = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(stats.added > 0, "{name}: records added");
    let (back, _) = read_pcbdoc_bytes("t", &written).unwrap();
    // the self-check already compared the whole board by value; spot checks of the copy
    let n = edited.components().len();
    assert_eq!(back.components().len(), n, "{name}: components");
    let bc = back.components().iter().last().unwrap();
    let ec = edited.component(nid).unwrap();
    assert_eq!(bc.designator, "ZZ901", "{name}: designator");
    assert_eq!(
        (bc.position, bc.rotation, bc.side),
        (ec.position, ec.rotation, ec.side),
        "{name}: placement"
    );
    let (bp, ep) = (back.component_parts(bc.id), edited.component_parts(nid));
    assert_eq!(
        (
            bp.pads.len(),
            bp.tracks.len(),
            bp.arcs.len(),
            bp.texts.len(),
            bp.bodies.len(),
            bp.regions.len()
        ),
        (
            ep.pads.len(),
            ep.tracks.len(),
            ep.arcs.len(),
            ep.texts.len(),
            ep.bodies.len(),
            ep.regions.len()
        ),
        "{name}: parts"
    );
    for (a, b) in bp.pads.iter().zip(&ep.pads) {
        assert_eq!(
            (a.position, &a.name, a.net),
            (b.position, &b.name, b.net),
            "{name}: pad"
        );
    }
    // structure: headers = records; GUID entries per kind follow the record counts; parameter groups copied
    let comps = text_recs(&stream(&written, "/Components6/Data").unwrap());
    assert_eq!(comps.len(), n, "{name}: Components6 records");
    if let Some(h) = header(&written, "/Components6/Header") {
        assert_eq!(h as usize, n, "{name}: Components6 header");
    }
    let last = comps.last().unwrap();
    assert!(
        last.contains("|SOURCEDESIGNATOR=ZZ901|"),
        "{name}: SOURCEDESIGNATOR"
    );
    let uid = last
        .split('|')
        .find_map(|kv| kv.strip_prefix("UNIQUEID="))
        .unwrap()
        .trim_end_matches('\0')
        .to_string();
    assert_eq!(uid.len(), 8, "{name}: UNIQUEID form");
    assert_eq!(
        comps
            .iter()
            .filter(|c| c.contains(&format!("|UNIQUEID={uid}")))
            .count(),
        1,
        "{name}: UNIQUEID unique"
    );
    let (orig_bytes, out_bytes) = (bytes, &written[..]);
    for (kind, k_orig, what) in [
        (0x0309u32, board.components().len(), "component"),
        (0x0E02, board.pads().len(), "pad"),
        (0x155A, board.bodies().len(), "body"),
        (0x1004, board.tracks().len(), "track"),
        (0x1105, board.texts().len(), "text"),
    ] {
        let g0 = guid_count(orig_bytes, kind);
        if g0 == k_orig && g0 > 0 {
            let k_new = match kind {
                0x0309 => back.components().len(),
                0x0E02 => back.pads().len(),
                0x155A => back.bodies().len(),
                0x1004 => back.tracks().len(),
                _ => back.texts().len(),
            };
            assert_eq!(
                guid_count(out_bytes, kind),
                k_new,
                "{name}: {what} GUID entries"
            );
        }
    }
    if let Some(h) = header(&written, "/PrimitiveGuids/Header") {
        let g = stream(&written, "/PrimitiveGuids/Data").unwrap();
        assert_eq!(h as usize, g.len() / 24, "{name}: PrimitiveGuids header");
    }
    if let Some(u) = stream(&written, "/UniqueIDPrimitiveInformation/Data") {
        let recs = text_recs(&u);
        let pads0 = text_recs(&stream(orig_bytes, "/UniqueIDPrimitiveInformation/Data").unwrap())
            .iter()
            .filter(|r| r.contains("PRIMITIVEOBJECTID=Pad"))
            .count();
        if pads0 == board.pads().len() {
            let pads = recs
                .iter()
                .filter(|r| r.contains("PRIMITIVEOBJECTID=Pad"))
                .count();
            assert_eq!(pads, back.pads().len(), "{name}: pad unique ids");
        }
        if let Some(h) = header(&written, "/UniqueIDPrimitiveInformation/Header") {
            assert_eq!(h as usize, recs.len(), "{name}: UniqueID header");
        }
    }
    if let Some(p) = stream(&written, "/PrimitiveParameters/Data") {
        let heads = text_recs(&p)
            .iter()
            .filter(|r| r.contains("PRIMITIVEID="))
            .count();
        if let Some(h) = header(&written, "/PrimitiveParameters/Header") {
            assert_eq!(h as usize, heads, "{name}: PrimitiveParameters header");
        }
        let mine = text_recs(&p)
            .iter()
            .filter(|r| r.contains(&format!("|ID=Component#{}|", n - 1)))
            .count();
        let tpl_ix = board.components().iter().position(|c| c.id == src).unwrap();
        let theirs = text_recs(&p)
            .iter()
            .filter(|r| r.contains(&format!("|ID=Component#{tpl_ix}|")))
            .count();
        assert_eq!(mine, theirs, "{name}: parameter groups of the copy");
        assert_eq!(
            bc.user_parameters, ec.user_parameters,
            "{name}: user parameters"
        );
    }
    if let Some(v) = stream(&written, "/PadViaCacheLibraryLinksSection/Data") {
        if let Some(h) = header(&written, "/PadViaCacheLibraryLinksSection/Header") {
            assert_eq!(h as usize, v.len() / 10, "{name}: pad/via link header");
        }
    }
    eprintln!(
        "{name}: copy of a component with {} pads / {} bodies / {} parts saved – ok",
        ep.pads.len(),
        ep.bodies.len(),
        ep.len()
    );
    true
}

#[test]
fn pasted_component_round_trip_sample() {
    let dir = std::env::temp_dir().join(format!("tr_compcopy_s_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    tr_io_refeda::sample::write_sample_pcbdoc(&dir.join("Demo.PcbDoc")).unwrap();
    let bytes = std::fs::read(dir.join("Demo.PcbDoc")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(copy_one("sample", &bytes), "the sample has a component");
}

/// A copy that is not a copy of a file component (a part changed after pasting) is refused – nothing is written.
#[test]
fn edited_copy_is_refused() {
    let dir = std::env::temp_dir().join(format!("tr_compcopy_r_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    tr_io_refeda::sample::write_sample_pcbdoc(&dir.join("Demo.PcbDoc")).unwrap();
    let bytes = std::fs::read(dir.join("Demo.PcbDoc")).unwrap();
    let (board, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    let src = board.components().iter().next().unwrap().id;
    let (edited, nid) = paste_copy(&board, src, "R99", Point::new(0, 0));
    let mut b = BoardBuilder::from_board(edited);
    let pad = b.board().component_parts(nid).pads[0].id;
    b.translate(pad, Point::new(mm(1.0), 0));
    let out = dir.join("x.PcbDoc");
    let e = write_pcbdoc(&b.build(), &bytes, &out).unwrap_err();
    assert!(e.to_string().contains("not a copy of a component"), "{e}");
    assert!(!out.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The sample board as a file.
fn sample_bytes() -> Vec<u8> {
    let name = format!(
        "tr_copy_src_{}_{:?}.PcbDoc",
        std::process::id(),
        std::thread::current().id()
    );
    let p = std::env::temp_dir().join(name);
    tr_io_refeda::sample::write_sample_pcbdoc(&p).unwrap();
    let bytes = std::fs::read(&p).unwrap();
    let _ = std::fs::remove_file(p);
    bytes
}

/// The `Components6` records of `bytes` changed by `f`.
fn with_components(bytes: &[u8], f: impl Fn(&str) -> String) -> Vec<u8> {
    crate::pad_via_mask_records::with_stream(bytes, "/Components6/Data", |d| {
        let recs = text_recs(d);
        d.clear();
        for r in recs {
            let r = f(r.trim_end_matches('\0')) + "\0";
            d.extend((r.len() as u32).to_le_bytes());
            d.extend(r.as_bytes());
        }
    })
}

fn key<'a>(rec: &'a str, k: &str) -> Option<&'a str> {
    let kv = rec.trim_end_matches('\0').split('|');
    kv.filter_map(|kv| kv.split_once('='))
        .find_map(|(a, v)| (a == k).then_some(v))
}

/// Writes `edited` over `bytes` and reads it back; a second save of what was read has to work too.
fn saved(edited: &Board, bytes: &[u8], tag: &str) -> (Vec<u8>, Board) {
    let out = std::env::temp_dir().join(format!("tr_copy_{tag}_{}.PcbDoc", std::process::id()));
    let mut last = Vec::new();
    let mut board = edited.clone();
    let mut src = bytes.to_vec();
    for turn in ["first", "second"] {
        write_pcbdoc(&board, &src, &out).unwrap_or_else(|e| panic!("{tag}, {turn} save: {e}"));
        let written = std::fs::read(&out).unwrap();
        board = read_pcbdoc_bytes("t", &written).unwrap().0;
        if turn == "first" {
            last = written.clone();
        }
        src = written;
    }
    let _ = std::fs::remove_file(out);
    (last, board)
}

/// A component placed by hand in RefEDA has no `SOURCE…` key at all, only its designator text. Its copy has none
/// either, and the other records stay as they are.
#[test]
fn a_copy_of_a_component_without_a_schematic_source_is_saved() {
    let sample = sample_bytes();
    let no_source = |r: &str| {
        let keep = r.split('|').filter(|kv| !kv.starts_with("SOURCE"));
        keep.collect::<Vec<_>>().join("|")
    };
    let bytes = with_components(&sample, no_source);
    let (board, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    let r1 = board.component_by_designator("R1").unwrap().clone();
    assert!(r1.source.is_none());
    let d = Point::new(mil(200.0), mil(700.0));
    let (copy, id) = paste_copy(&board, r1.id, "R77", d);
    let mut flipped = BoardBuilder::from_board(copy.clone());
    flipped.flip_component(id, copy.component(id).unwrap().position.x);
    let mut shown = BoardBuilder::from_board(copy.clone());
    shown.component_mut(id).unwrap().comment = "10k".into();
    let comment = |t: &&tr_model::Text| t.component == Some(id) && t.role == TextRole::Comment;
    let text = copy.texts().iter().find(comment).map(|t| t.id);
    if let Some(t) = text {
        shown.text_mut(t).unwrap().text = "10k".into();
    }
    for (tag, edited) in [
        ("plain", copy),
        ("flipped", flipped.build()),
        ("comment", shown.build()),
    ] {
        let (file, back) = saved(&edited, &bytes, tag);
        let c = back.component_by_designator("R77").unwrap();
        assert!(c.source.is_none(), "{tag}");
        assert_eq!(c.comment, edited.component(id).unwrap().comment, "{tag}");
        let recs = text_recs(&stream(&file, "/Components6/Data").unwrap());
        let old = text_recs(&stream(&bytes, "/Components6/Data").unwrap());
        assert_eq!(recs[..old.len()], old[..], "{tag}: records not copied");
        let new = recs.last().unwrap();
        for k in [
            "SOURCEDESIGNATOR",
            "SOURCEUNIQUEID",
            "SOURCEHIERARCHICALPATH",
        ] {
            assert_eq!(key(new, k), None, "{tag}: {new}");
        }
        assert_eq!(key(new, "UNIQUEID").map(str::len), Some(8), "{tag}");
    }
}

/// Two parts of the same footprint on different sheets: the copy of the second keeps the sheet path of the second, not
/// that of the first one its records are alike with.
#[test]
fn a_copy_keeps_the_sheet_path_of_the_component_it_was_copied_from() {
    let bytes = sample_bytes();
    let (board, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    let r1 = board.component_by_designator("R1").unwrap().id;
    let d = |y: f64| Point::new(mil(200.0), mil(y));
    let (two, _) = paste_copy(&board, r1, "R77", d(700.0));
    let (bytes, _) = saved(&two, &bytes, "two");
    let bytes = with_components(&bytes, |r| {
        let sheet = if r.contains("DESIGNATOR=R77|") {
            "TWO"
        } else {
            "ONE"
        };
        format!("{r}|SOURCEHIERARCHICALPATH={sheet}|SOURCECOMPONENTLIBRARY={sheet}.SchLib")
    });
    let (board, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    for (from, sheet) in [("R1", "ONE"), ("R77", "TWO")] {
        let from = board.component_by_designator(from).unwrap().id;
        let (edited, _) = paste_copy(&board, from, "R88", d(300.0));
        let (_, back) = saved(&edited, &bytes, sheet);
        let link = back.component_by_designator("R88").unwrap().source.clone();
        let link = link.unwrap();
        assert_eq!(link.hierarchical_path, sheet);
        assert_eq!(link.component_library, format!("{sheet}.SchLib"));
        assert_eq!(link.unique_id, "", "the copy is not the part on the sheet");
    }
}

/// Text of a record is Windows-1252, what that cannot hold can have a `%UTF8%` copy beside it. A copy of a component
/// from such a sheet or library keeps the bytes; one whose twin comes from another sheet gets the real text in the
/// `UNICODE__` keys of the record.
#[test]
fn a_copy_from_a_sheet_or_library_with_accented_letters_is_saved() {
    const AE: &[u8] = b"Netzger\xe4t";
    const LIB: &[u8] = b"Bauger\xe4te.SchLib";
    let cz: &[u8] = &[
        b"Nap\xe1jen?|%UTF8%SOURCEHIERARCHICALPATH=".as_slice(),
        "Napájeně".as_bytes(),
    ]
    .concat();
    let bytes = sample_bytes();
    let (board, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    let r1 = board.component_by_designator("R1").unwrap().id;
    let d = |y: f64| Point::new(mil(200.0), mil(y));
    let (two, _) = paste_copy(&board, r1, "R77", d(700.0));
    let (two, _) = saved(&two, &bytes, "accent_two");
    let ascii: (&[u8], &[u8]) = (b"ONE", b"ONE.SchLib");
    for (n, (one, second)) in [
        ((AE, LIB), (AE, LIB)),
        ((cz, LIB), (cz, LIB)),
        (ascii, (AE, LIB)),
        ((AE, LIB), ascii),
        (ascii, (cz, LIB)),
        ((cz, LIB), (AE, LIB)),
        ((cz, LIB), ascii),
    ]
    .into_iter()
    .enumerate()
    {
        let field = |(sheet, lib): (&[u8], &[u8])| -> Vec<u8> {
            let (a, b) = (b"|SOURCEHIERARCHICALPATH=", b"|SOURCECOMPONENTLIBRARY=");
            [a, sheet, b, lib].concat()
        };
        let bytes = crate::pad_via_mask_records::with_stream(&two, "/Components6/Data", |data| {
            let (old, mut at) = (std::mem::take(data), 0);
            while at < old.len() {
                let len = u32::from_le_bytes(old[at..at + 4].try_into().unwrap()) as usize;
                let rec = old[at + 4..at + 4 + len].strip_suffix(b"\0").unwrap();
                let is_second = rec.windows(15).any(|w| w == b"DESIGNATOR=R77|");
                let of = field(if is_second { second } else { one });
                data.extend(((rec.len() + of.len() + 1) as u32).to_le_bytes());
                data.extend([rec, &of, b"\0"].concat());
                at += 4 + len;
            }
        });
        let (board, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
        for (from, of) in [("R1", one), ("R77", second)] {
            for comment in [None, Some("4k7")] {
                let from = board.component_by_designator(from).unwrap();
                let (mut edited, id) = paste_copy(&board, from.id, "R88", d(300.0));
                if let Some(c) = comment {
                    let mut b = BoardBuilder::from_board(edited);
                    b.component_mut(id).unwrap().comment = c.into();
                    let text = |t: &&tr_model::Text| {
                        t.component == Some(id) && t.role == TextRole::Comment
                    };
                    if let Some(t) = b.board().texts().iter().find(text).map(|t| t.id) {
                        b.text_mut(t).unwrap().text = c.into();
                    }
                    edited = b.build();
                }
                let tag = format!("accent_{n}_{}", from.designator);
                let (file, back) = saved(&edited, &bytes, &tag);
                let link = back.component_by_designator("R88").unwrap().source.clone();
                let (link, want) = (link.unwrap(), from.source.clone().unwrap());
                assert_eq!(link.hierarchical_path, want.hierarchical_path, "{tag}");
                assert_eq!(link.component_library, want.component_library, "{tag}");
                let count = |file: &[u8]| {
                    let data = stream(file, "/Components6/Data").unwrap();
                    let plain = of.0.split(|b| *b == b'|').next().unwrap();
                    let kept = field(of);
                    let mut forms = vec![kept.clone(), field((plain, of.1))];
                    forms.dedup();
                    let of = |v: &Vec<u8>| data.windows(v.len()).filter(|w| w == v).count();
                    forms.iter().map(of).sum::<usize>()
                };
                assert_eq!(count(&file), count(&bytes) + 1, "{tag}: bytes of the names");
            }
        }
    }
}

/// A part without a link whose model has no `SourceDesignator` (placed from a footprint, or renamed back to its sheet
/// name): its copy gets no `SOURCEDESIGNATOR` either – one would read back as a link and the save be refused (Q-534).
#[test]
fn a_copy_without_a_link_and_without_a_kept_sheet_designator_is_saved() {
    let sample = sample_bytes();
    let no_source = |r: &str| {
        let keep = r.split('|').filter(|kv| !kv.starts_with("SOURCE"));
        keep.collect::<Vec<_>>().join("|")
    };
    let bytes = with_components(&sample, no_source);
    let (board, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    let r1 = board.component_by_designator("R1").unwrap().clone();
    let (copy, id) = paste_copy(&board, r1.id, "R78", Point::new(mil(200.0), mil(900.0)));
    let mut b = BoardBuilder::from_board(copy);
    b.component_mut(id)
        .unwrap()
        .parameters
        .remove("SourceDesignator");
    let edited = b.build();
    let out = std::env::temp_dir().join(format!("tr_copy_nosd_{}.PcbDoc", std::process::id()));
    write_pcbdoc(&edited, &bytes, &out).unwrap();
    let file = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_file(out);
    let back = read_pcbdoc_bytes("t", &file).unwrap().0;
    assert!(back
        .component_by_designator("R78")
        .unwrap()
        .source
        .is_none());
    let recs = text_recs(&stream(&file, "/Components6/Data").unwrap());
    assert_eq!(key(recs.last().unwrap(), "SOURCEDESIGNATOR"), None);
}

/// On a board with a linked part and an unlinked part of the same footprint and fields, the copy of the unlinked one is
/// written from its own record: no `SOURCECOMPONENTLIBRARY` of the linked twin (Q-534).
#[test]
fn a_copy_without_a_link_does_not_take_the_library_of_a_linked_twin() {
    let lib = |r: &str| match key(r, "SOURCEDESIGNATOR") {
        Some("R1") => format!("{r}|SOURCECOMPONENTLIBRARY=Linked.SchLib"),
        _ => r.to_string(),
    };
    let bytes = with_components(&sample_bytes(), lib);
    let (board, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    let r1 = board.component_by_designator("R1").unwrap().clone();
    let (copy, _) = paste_copy(&board, r1.id, "R2", Point::new(mil(200.0), mil(900.0)));
    let (file, _) = saved(&copy, &bytes, "twin_src");
    // R2 (a record of its own after R1's) loses its link; R1 keeps it with its component library
    let unlink = |r: &str| {
        if key(r, "PATTERN") != Some("R0603") || key(r, "SOURCEDESIGNATOR") == Some("R1") {
            return r.to_string();
        }
        let link = [
            "SOURCEDESIGNATOR=",
            "SOURCEUNIQUEID=",
            "SOURCEHIERARCHICALPATH=",
            "SOURCECOMPONENTLIBRARY=",
        ];
        let keep = r
            .split('|')
            .filter(|kv| !link.iter().any(|k| kv.starts_with(k)));
        keep.collect::<Vec<_>>().join("|")
    };
    let bytes = with_components(&file, unlink);
    let (board, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    assert!(board
        .component_by_designator("R1")
        .unwrap()
        .source
        .is_some());
    let twin = board.component_by_designator("R2").unwrap().clone();
    assert!(twin.source.is_none());
    let (copy, _) = paste_copy(&board, twin.id, "R79", Point::new(mil(200.0), mil(1100.0)));
    let (file, back) = saved(&copy, &bytes, "twin");
    assert!(back
        .component_by_designator("R79")
        .unwrap()
        .source
        .is_none());
    let recs = text_recs(&stream(&file, "/Components6/Data").unwrap());
    let new = recs.last().unwrap();
    assert_eq!(key(new, "SOURCECOMPONENTLIBRARY"), None, "{new}");
}

/// A schematic designator with a letter outside Windows-1252 stands in the `UNICODE__` key of the component record.
#[test]
fn a_pasted_component_can_have_a_schematic_designator_with_accents() {
    let dir = std::env::temp_dir().join(format!("tr_compcopy_u_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    tr_io_refeda::sample::write_sample_pcbdoc(&dir.join("Demo.PcbDoc")).unwrap();
    let bytes = std::fs::read(dir.join("Demo.PcbDoc")).unwrap();
    let (board, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    let src = board.components().iter().next().unwrap().id;
    let (edited, nid) = paste_copy(&board, src, "R9", Point::new(tr_model::mil(200.0), 0));
    let mut b = BoardBuilder::from_board(edited);
    let params = &mut b.component_mut(nid).unwrap().parameters;
    params.insert("SourceDesignator".into(), "Ř9".into());
    let out = dir.join("x.PcbDoc");
    write_pcbdoc(&b.build(), &bytes, &out).unwrap_or_else(|e| panic!("{e}"));
    let written = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let comps = text_recs(&stream(&written, "/Components6/Data").unwrap());
    let last = comps.last().unwrap();
    assert!(
        last.contains("|UNICODE__SOURCEDESIGNATOR=344,57|"),
        "{last}"
    );
    let (back, _) = read_pcbdoc_bytes("t", &written).unwrap();
    let copy = back.components().iter().last().unwrap();
    assert_eq!(copy.parameters["SourceDesignator"], "Ř9");
    assert_eq!(copy.designator, "R9");
}

/// Review PR 189 r2-1: a component whose SMD pads follow a one-sided tenting rule (closed on one side only), copied
/// (the editor's copy keeps such a pad "from the rules"), flipped to the other side and saved, is a copy of the file
/// component – before the fix the writer compared the template's closed pad (no opening) with the copy's "from the
/// rules" pad and refused the save. The file reads back with the masks the rule gives each side.
#[test]
fn a_flipped_copy_with_rule_tented_pads_is_saved() {
    use tr_model::{Expansion, PadStack};
    let dir = std::env::temp_dir().join(format!("tr_compcopy_tent_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("t.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&f).unwrap();
    let sample = std::fs::read(&f).unwrap();
    let read = |bytes: &[u8]| read_pcbdoc_bytes("t", bytes).unwrap().0;
    let save = |b: &Board, over: &[u8]| -> Vec<u8> {
        std::fs::write(&f, over).unwrap();
        write_pcbdoc(b, over, &f).unwrap_or_else(|e| panic!("{e}"));
        std::fs::read(&f).unwrap()
    };
    for (top, bottom) in [(true, false), (false, true)] {
        let mut b = BoardBuilder::from_board(read(&sample));
        let raw = format!(
            "RULEKIND=SolderMaskExpansion|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|\
            SCOPE2EXPRESSION=All|NAME=Tent|ENABLED=TRUE|PRIORITY=0|EXPANSION=4mil|\
            USESEPARATEEXPANSIONS=TRUE|EXPANSIONBOTTOM=4mil|ISTENTINGTOP={}|ISTENTINGBOTTOM={}",
            if top { "TRUE" } else { "FALSE" },
            if bottom { "TRUE" } else { "FALSE" }
        );
        let kv = raw.split('|').filter_map(|kv| kv.split_once('='));
        b.add_rule_record(Some(13), kv.map(|(k, v)| (k.into(), v.into())).collect());
        b.refresh_rule_tenting();
        let file = save(&b.build(), &sample);
        let board = read(&file);
        let src = board
            .components()
            .iter()
            .find(|c| {
                let pads = board.component_parts(c.id).pads;
                !pads.is_empty() && pads.iter().all(|p| matches!(p.stack, PadStack::Smd { .. }))
            })
            .expect("an SMD component")
            .clone();
        let mut parts = board.component_parts(src.id);
        let tented = |p: &tr_model::Pad| board.rule_tented_pads().contains(&p.id);
        assert_eq!(parts.pads.iter().all(tented), top, "top {top}");
        for p in &mut parts.pads {
            if p.solder_mask == Expansion::None && tented(p) {
                p.solder_mask = Expansion::FromRules;
            }
        }
        for t in &mut parts.texts {
            if t.role == TextRole::Designator && t.text == src.designator {
                t.text = "R99".into();
            }
        }
        let mut nc = src.clone();
        nc.designator = "R99".into();
        let mut b = BoardBuilder::from_board(board.clone());
        let id = b.add_component_copy(&nc, &parts);
        assert!(b.flip_component(id, src.position.x));
        let q = tr_model::units::file_len;
        b.translate(id, Point::new(q(mm(5.0)), q(mm(3.0))));
        b.refresh_rule_tenting();
        let edited = b.build();
        let flipped = edited.component_parts(id).pads;
        let closed = |p: &tr_model::Pad| edited.rule_tented_pads().contains(&p.id);
        assert!(flipped.iter().all(|p| closed(p) == bottom), "top {top}");
        let back = read(&save(&edited, &file));
        // the reader numbers the objects anew: pads compared by place
        let masks = |b: &Board| -> Vec<String> {
            let mut v: Vec<String> = b
                .pads()
                .iter()
                .map(|p| {
                    let t = b.rule_tented_pads().contains(&p.id);
                    format!("{:?} {:?} {:?} {t}", p.position, p.stack, p.solder_mask)
                })
                .collect();
            v.sort();
            v
        };
        assert_eq!(masks(&back), masks(&edited), "top {top}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
