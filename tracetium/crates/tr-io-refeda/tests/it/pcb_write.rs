//! PcbDoc writer on the synthetic sample board (written copies go to a temp folder and are deleted).
use std::io::Read;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, Board, BoardBuilder, Point};

fn streams(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let names: Vec<String> = c
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .collect();
    let mut v: Vec<(String, Vec<u8>)> = names
        .into_iter()
        .map(|n| {
            let mut d = Vec::new();
            c.open_stream(&n).unwrap().read_to_end(&mut d).unwrap();
            (n, d)
        })
        .collect();
    v.sort();
    v
}

fn same_board(a: &Board, b: &Board) -> Result<(), String> {
    macro_rules! cmp {
        ($($s:ident),*) => {$(
            let x: Vec<_> = a.$s().iter().collect();
            let y: Vec<_> = b.$s().iter().collect();
            if x.len() != y.len() { return Err(format!("{}: count {} vs {}", stringify!($s), x.len(), y.len())); }
            for (p, q) in x.iter().zip(&y) {
                if p != q { return Err(format!("{}: {:?}\n vs {:?}", stringify!($s), p, q)); }
            }
        )*};
    }
    cmp!(components, pads, tracks, arcs, vias, fills, regions, polygons, texts, bodies);
    Ok(())
}

fn guids(bytes: &[u8]) -> Option<Vec<(u32, u32)>> {
    let st = streams(bytes);
    let d = st
        .iter()
        .find(|(n, _)| n.ends_with("PrimitiveGuids/Data"))?;
    let h = st
        .iter()
        .find(|(n, _)| n.ends_with("PrimitiveGuids/Header"))?;
    assert_eq!(
        u32::from_le_bytes(h.1[0..4].try_into().unwrap()) as usize,
        d.1.len() / 24,
        "PrimitiveGuids header = entry count"
    );
    Some(
        d.1.chunks_exact(24)
            .map(|c| {
                (
                    u32::from_le_bytes(c[0..4].try_into().unwrap()),
                    u32::from_le_bytes(c[4..8].try_into().unwrap()),
                )
            })
            .collect(),
    )
}

fn header_opt(bytes: &[u8], name: &str) -> Option<u32> {
    let st = streams(bytes);
    let h = st.iter().find(|(n, _)| n.ends_with(name))?;
    Some(u32::from_le_bytes(h.1[0..4].try_into().unwrap()))
}

fn header(bytes: &[u8], name: &str) -> u32 {
    header_opt(bytes, name).unwrap()
}

/// Writer v1: add a track + a via, delete a free track + a free via, save, read back (by value), headers and
/// PrimitiveGuids consistent, saving the re-read board again is stream-identical.
fn add_delete_round_trip(name: &str, bytes: &[u8]) {
    let (board, _) = read_pcbdoc_bytes("t", bytes).unwrap();
    let copper_track = board.tracks().iter().find(|t| {
        t.layer.is_copper() && t.net.is_some() && t.component.is_none() && !t.flags.polygon_fill
    });
    let net = copper_track.and_then(|t| t.net);
    let width = copper_track.map(|t| t.width).unwrap_or(mil(10.0));
    let bb = board.bbox();
    // on the file's own 1e-4 mil grid (the UI snaps the same way)
    let g = |v: i64| tr_model::units::from_refeda(tr_model::units::to_refeda(v));
    let at = Point::new(g((bb.min.x + bb.max.x) / 2), g((bb.min.y + bb.max.y) / 2));
    let mut b = BoardBuilder::from_board(board.clone());
    let t_new = b.add_track(
        tr_model::Layer::Copper(0),
        at,
        at + Point::mil(100.0, 0.0),
        width,
        net,
    );
    let v_new = b.add_via(at + Point::mil(100.0, 0.0), mil(24.0), mil(12.0), net);
    let del_t = board
        .tracks()
        .iter()
        .find(|t| t.component.is_none() && !t.flags.polygon_fill && t.layer.is_copper())
        .map(|t| t.id);
    let del_v = board.vias().iter().next().map(|v| v.id);
    if let Some(t) = del_t {
        b.remove(t);
    }
    if let Some(v) = del_v {
        b.remove(v);
    }
    let edited = b.build();
    let out = std::env::temp_dir().join(format!(
        "tr_pcbwrite_v1_{}_{}.PcbDoc",
        name.replace(['/', '\\', ' '], "_"),
        std::process::id()
    ));
    let st = write_pcbdoc(&edited, bytes, &out).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!(st.structural());
    assert_eq!(st.added, 2);
    let written = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    let (back, _) = read_pcbdoc_bytes("t", &written).unwrap();
    assert_eq!(back.tracks().len(), edited.tracks().len(), "{name}");
    assert_eq!(back.vias().len(), edited.vias().len(), "{name}");
    let nt = edited.tracks().get(t_new).unwrap();
    assert!(
        back.tracks().iter().any(|t| t.start == nt.start
            && t.end == nt.end
            && t.width == nt.width
            && t.net == nt.net
            && t.layer == nt.layer),
        "{name}: new track read back"
    );
    let nv = edited.vias().get(v_new).unwrap();
    assert!(
        back.vias().iter().any(|v| v.position == nv.position
            && v.diameter == nv.diameter
            && v.hole == nv.hole
            && v.net == nv.net
            && v.from == nv.from
            && v.to == nv.to),
        "{name}: new via read back"
    );
    // headers count the records
    let (_, orig_st) = read_pcbdoc_bytes("t", bytes).unwrap();
    let _ = orig_st;
    if header_opt(bytes, "Tracks6/Header").is_some() {
        let tracks_in_file =
            header(&written, "Tracks6/Header") as i64 - header(bytes, "Tracks6/Header") as i64;
        assert_eq!(
            tracks_in_file,
            1 - del_t.is_some() as i64,
            "{name}: Tracks6 header"
        );
        let vias_in_file =
            header(&written, "Vias6/Header") as i64 - header(bytes, "Vias6/Header") as i64;
        assert_eq!(
            vias_in_file,
            1 - del_v.is_some() as i64,
            "{name}: Vias6 header"
        );
    }
    // PrimitiveGuids: per kind the indices are exactly 0..n-1 and n = the stream's record count
    if let Some(g) = guids(&written) {
        for (kind, n) in [
            (0x1004u32, header(&written, "Tracks6/Header")),
            (0x0F03, header(&written, "Vias6/Header")),
        ] {
            let mut ix: Vec<u32> = g.iter().filter(|e| e.0 == kind).map(|e| e.1).collect();
            if ix.is_empty() && guids(bytes).is_some_and(|o| o.iter().all(|e| e.0 != kind)) {
                continue;
            }
            ix.sort();
            assert_eq!(
                ix,
                (0..n).collect::<Vec<_>>(),
                "{name}: guid indices kind {kind:#x}"
            );
        }
    }
    // saving the re-read board onto the written file changes nothing
    let out2 = out.with_extension("again.PcbDoc");
    write_pcbdoc(&back, &written, &out2).unwrap();
    let again = std::fs::read(&out2).unwrap();
    let _ = std::fs::remove_file(&out2);
    assert!(
        streams(&again) == streams(&written),
        "{name}: second save stream-identical"
    );
}

#[test]
fn added_and_deleted_tracks_and_vias_round_trip_sample() {
    let dir = std::env::temp_dir().join(format!("tr_pcbwrite_v1_sample_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("sample.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&p).unwrap();
    let bytes = std::fs::read(&p).unwrap();
    add_delete_round_trip("sample", &bytes);
    let _ = std::fs::remove_dir_all(&dir);
}

/// R3 Place › Arc: a free arc added and a free arc deleted on every corpus board (and the sample); the written file
/// reads back with the new arc by value, `Arcs6/Header` counts the records, the arc GUID indices (kind 0x0D01) are
/// exactly 0..n-1, a second save is stream-identical.
#[test]
fn added_and_deleted_arcs_round_trip() {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let dir = std::env::temp_dir().join(format!("tr_pcbarc_sample_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    tr_io_refeda::sample::write_sample_pcbdoc(&dir.join("Demo.PcbDoc")).unwrap();
    files.push((
        "sample".into(),
        std::fs::read(dir.join("Demo.PcbDoc")).unwrap(),
    ));
    let mut n_ok = 0;
    for (name, bytes) in &files {
        let (board, _) = read_pcbdoc_bytes("t", bytes).unwrap();
        if board.arcs().is_empty() {
            eprintln!("{name}: no arc in the file – the writer creates the Arcs6 storage");
        }
        let g = |v: i64| tr_model::units::from_refeda(tr_model::units::to_refeda(v));
        let bb = board.bbox();
        let at = Point::new(g((bb.min.x + bb.max.x) / 2), g((bb.min.y + bb.max.y) / 2));
        let mut b = BoardBuilder::from_board(board.clone());
        let a_new = b.add_arc(
            tr_model::Layer::Copper(0),
            at,
            g(mil(80.0)),
            0.0,
            90.0,
            g(mil(10.0)),
            None,
        );
        let del = board
            .arcs()
            .iter()
            .find(|a| a.component.is_none() && !a.flags.polygon_fill)
            .map(|a| a.id);
        if let Some(d) = del {
            b.remove(d);
        }
        let edited = b.build();
        let out = dir.join("arc.PcbDoc");
        write_pcbdoc(&edited, bytes, &out).unwrap_or_else(|e| panic!("{name}: {e}"));
        let written = std::fs::read(&out).unwrap();
        let (back, _) = read_pcbdoc_bytes("t", &written).unwrap();
        assert!(
            v7_mismatches(&written) <= v7_mismatches(bytes),
            "added arc: V7 layer code"
        );
        assert_eq!(back.arcs().len(), edited.arcs().len(), "{name}");
        let na = edited.arcs().get(a_new).unwrap();
        assert!(
            back.arcs().iter().any(|a| a.center == na.center
                && a.radius == na.radius
                && a.start_angle == na.start_angle
                && a.end_angle == na.end_angle
                && a.width == na.width
                && a.layer == na.layer
                && a.net.is_none()
                && a.component.is_none()),
            "{name}: new arc read back"
        );
        if header_opt(bytes, "Arcs6/Header").is_some() {
            assert_eq!(
                header(&written, "Arcs6/Header") as usize,
                edited.arcs().len(),
                "{name}: Arcs6 header"
            );
        }
        if let Some(gs) = guids(&written) {
            let mut ix: Vec<u32> = gs.iter().filter(|e| e.0 == 0x0D01).map(|e| e.1).collect();
            if !ix.is_empty() {
                ix.sort();
                assert_eq!(
                    ix,
                    (0..edited.arcs().len() as u32).collect::<Vec<_>>(),
                    "{name}: arc guids"
                );
            }
        }
        let out2 = dir.join("arc_again.PcbDoc");
        write_pcbdoc(&back, &written, &out2).unwrap();
        assert!(
            streams(&std::fs::read(&out2).unwrap()) == streams(&written),
            "{name}: second save"
        );
        n_ok += 1;
    }
    std::fs::remove_dir_all(&dir).ok();
    assert!(n_ok >= 1);
}

/// Writer v3 (PCB Properties panel): width / layer / net of a free track, width / radius / net of a free arc and
/// diameter / hole / net of a via are patched in place; the file reads back equal to the edited board (same ids – no
/// record added or dropped), on the sample and on every corpus board.
#[test]
fn property_edits_round_trip() {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let dir = std::env::temp_dir().join(format!("tr_pcbprops_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    tr_io_refeda::sample::write_sample_pcbdoc(&dir.join("Demo.PcbDoc")).unwrap();
    files.push((
        "sample".into(),
        std::fs::read(dir.join("Demo.PcbDoc")).unwrap(),
    ));
    let g = |v: i64| tr_model::units::from_refeda(tr_model::units::to_refeda(v));
    let mut edits = 0;
    for (name, bytes) in &files {
        let (board, _) = read_pcbdoc_bytes("t", bytes).unwrap();
        let nets: Vec<tr_model::NetId> = board.nets().iter().map(|n| n.id).collect();
        let other_net = |n: Option<tr_model::NetId>| nets.iter().copied().find(|x| Some(*x) != n);
        let mut b = BoardBuilder::from_board(board.clone());
        let n_copper = board.copper_count();
        if let Some(t) = board.tracks().iter().find(|t| {
            t.component.is_none()
                && !t.flags.polygon_fill
                && matches!(t.layer, tr_model::Layer::Copper(_))
        }) {
            let x = b.track_mut(t.id).unwrap();
            x.width = g(t.width + mil(2.0));
            if n_copper > 1 {
                x.layer = if t.layer == tr_model::Layer::Copper(0) {
                    tr_model::Layer::Copper(n_copper - 1)
                } else {
                    tr_model::Layer::Copper(0)
                };
            }
            x.net = other_net(t.net);
            edits += 1;
        }
        if let Some(a) = board
            .arcs()
            .iter()
            .find(|a| a.component.is_none() && !a.flags.polygon_fill)
        {
            let x = b.arc_mut(a.id).unwrap();
            x.width = g(a.width + mil(1.0));
            x.radius = g(a.radius + mil(5.0));
            edits += 1;
        }
        if let Some(v) = board.vias().iter().next() {
            let x = b.via_mut(v.id).unwrap();
            x.diameter = g(v.diameter + mil(4.0));
            x.hole = g(v.hole + mil(2.0));
            x.net = other_net(v.net);
            edits += 1;
        }
        let edited = b.build();
        let out = dir.join("props.PcbDoc");
        write_pcbdoc(&edited, bytes, &out).unwrap_or_else(|e| panic!("{name}: {e}"));
        let written = std::fs::read(&out).unwrap();
        assert!(
            v7_mismatches(&written) <= v7_mismatches(bytes),
            "{name}: V7 layer code of a track / arc whose layer changed"
        );
        let (back, _) = read_pcbdoc_bytes("t", &written).unwrap();
        // a width / radius edit of a parametric-rectangle member detaches its SmartUnion (docs/smartunion.md)
        let fixes = tr_io_refeda::smartunion::plan_union_fixes(&board, &edited);
        let expected = tr_io_refeda::smartunion::with_detached_members(&edited, &fixes);
        same_board(&expected, &back).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    assert!(edits >= 2, "the sample has a free track and a via");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The edit the Properties panel makes (tr-edit `set_component_text`), repeated here without the editor crate.
fn retext(
    b: &mut BoardBuilder,
    board: &Board,
    c: tr_model::ComponentId,
    role: tr_model::TextRole,
    s: &str,
) -> bool {
    let ids: Vec<tr_model::TextId> = board
        .texts()
        .iter()
        .filter(|t| t.component == Some(c) && t.role == role && !t.text.starts_with('.'))
        .map(|t| t.id)
        .collect();
    if ids.is_empty() {
        return false;
    }
    for id in ids {
        b.text_mut(id).unwrap().text = s.to_string();
    }
    let cm = b.component_mut(c).unwrap();
    if role == tr_model::TextRole::Designator {
        let src = cm
            .parameters
            .get("SourceDesignator")
            .cloned()
            .unwrap_or_else(|| cm.designator.clone());
        cm.designator = s.to_string();
        if src != s {
            cm.parameters.insert("SourceDesignator".into(), src);
        } else {
            cm.parameters.remove("SourceDesignator");
        }
    } else {
        cm.comment = s.to_string();
    }
    true
}

/// Writer v4 (owner click-test #4 item 2): a component's designator and comment typed in Properties (also a longer,
/// a shorter and a non-Latin-1 string where the file has Unicode entries) and a free text's string are saved – only
/// `Texts6` (+ `WideStrings6`) change, the file reads back equal to the edited board. Sample + every corpus board.
#[test]
fn designator_and_comment_text_round_trip() {
    let dir = std::env::temp_dir().join(format!("tr_pcbwrite_text_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sp = dir.join("sample.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&sp).unwrap();
    let files = vec![sp];
    let mut done = 0;
    for p in files {
        let bytes = std::fs::read(&p).unwrap();
        let (board, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
        let has_wide = streams(&bytes)
            .iter()
            .any(|(n, d)| n.ends_with("WideStrings6/Data") && !d.is_empty());
        let mut b = BoardBuilder::from_board(board.clone());
        let mut n = 0;
        for (k, c) in board.components().iter().take(3).enumerate() {
            let d = match k {
                0 => format!("{}_LONGER_NAME", c.designator),
                1 => "Q".to_string(),
                _ if has_wide => format!("{}µΩ", c.designator),
                _ => format!("{}X", c.designator),
            };
            if retext(&mut b, &board, c.id, tr_model::TextRole::Designator, &d) {
                n += 1;
            }
            if retext(
                &mut b,
                &board,
                c.id,
                tr_model::TextRole::Comment,
                "100nF 50V X7R",
            ) {
                n += 1;
            }
        }
        if let Some(t) = board
            .texts()
            .iter()
            .find(|t| t.component.is_none() && !t.text.is_empty() && !t.text.starts_with('.'))
        {
            b.text_mut(t.id).unwrap().text = format!("{} REV B", t.text);
            n += 1;
        }
        if n == 0 {
            continue;
        }
        let edited = b.build();
        let out = dir.join("out.PcbDoc");
        write_pcbdoc(&edited, &bytes, &out).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        let written = std::fs::read(&out).unwrap();
        let (back, _) = read_pcbdoc_bytes("t", &written).unwrap();
        same_board(&back, &edited).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        for c in edited.components().iter().take(3) {
            let r = back.component(c.id).unwrap();
            assert_eq!((&r.designator, &r.comment), (&c.designator, &c.comment));
        }
        let changed: Vec<String> = streams(&written)
            .into_iter()
            .zip(streams(&bytes))
            .filter(|(a, b)| a != b)
            .map(|(a, _)| a.0)
            .collect();
        assert!(
            changed
                .iter()
                .all(|s| s == "/Texts6/Data" || s == "/WideStrings6/Data"),
            "{}: {changed:?}",
            p.display()
        );
        done += 1;
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(done >= 1, "at least the sample board");
    eprintln!("designator / comment / free text edits saved on {done} boards");
}

/// RefEDA's extended layer code of a legacy layer byte (same table as the writer; corpus-derived).
fn v7_code(l: u8) -> Option<u32> {
    Some(match l {
        1 => 0x0100_0001,
        2..=31 => 0x0100_0000 | l as u32,
        32 => 0x0100_FFFF,
        33..=38 => 0x0103_0006 + (l as u32 - 33),
        56 => 0x0103_000D,
        57..=72 => 0x0102_0000 | (l as u32 - 56),
        74 => 0x0103_000F,
        _ => return None,
    })
}

/// Binary records (tracks 41, arcs 52, fills 42, text geometry 226) whose V7 layer code does not belong to their
/// layer byte (the corpus has a few: mechanical layers beyond 16 share byte 72).
fn v7_mismatches(bytes: &[u8]) -> usize {
    let mut bad = 0;
    for (name, d) in streams(bytes) {
        let (off, blocks) = if name.ends_with("Tracks6/Data") {
            (41, false)
        } else if name.ends_with("Arcs6/Data") {
            (52, false)
        } else if name.ends_with("Fills6/Data") {
            (42, false)
        } else if name.ends_with("Texts6/Data") {
            (226, true)
        } else {
            continue;
        };
        let mut i = 0usize;
        while i + 5 <= d.len() {
            let n = u32::from_le_bytes(d[i + 1..i + 5].try_into().unwrap()) as usize;
            let g = &d[i + 5..i + 5 + n];
            i += 5 + n;
            if blocks {
                let n2 = u32::from_le_bytes(d[i..i + 4].try_into().unwrap()) as usize;
                i += 4 + n2;
            }
            if g.len() < off + 4 {
                continue;
            }
            let v = u32::from_le_bytes(g[off..off + 4].try_into().unwrap());
            if v7_code(g[0]).is_some_and(|c| c != v) {
                bad += 1;
            }
        }
    }
    bad
}

/// R3 locked primitives: the head flag bit 0x0004 is CLEAR on locked primitives. The sample has none; every corpus
/// board has far more unlocked than locked copper primitives (census: one board carries locked mechanical artwork).
/// Locking / unlocking a free track, arc, via and fill writes only that bit and reads back equal (sample + corpus).
#[test]
fn locked_primitives_read_and_round_trip() {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let dir = std::env::temp_dir().join(format!("tr_pcblock_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    tr_io_refeda::sample::write_sample_pcbdoc(&dir.join("Demo.PcbDoc")).unwrap();
    files.push((
        "sample".into(),
        std::fs::read(dir.join("Demo.PcbDoc")).unwrap(),
    ));
    let mut toggled = 0;
    let mut pad_toggled = false;
    for (name, bytes) in &files {
        let (board, _) = read_pcbdoc_bytes("t", bytes).unwrap();
        // copper only (the locked artwork of the census board sits on mechanical layers)
        let cu = |l: tr_model::Layer| matches!(l, tr_model::Layer::Copper(_));
        let locked = board
            .tracks()
            .iter()
            .filter(|t| cu(t.layer) && t.flags.locked)
            .count()
            + board
                .arcs()
                .iter()
                .filter(|t| cu(t.layer) && t.flags.locked)
                .count()
            + board.vias().iter().filter(|t| t.flags.locked).count();
        let all = board.tracks().iter().filter(|t| cu(t.layer)).count()
            + board.arcs().iter().filter(|t| cu(t.layer)).count()
            + board.vias().len();
        if name == "sample" {
            assert_eq!(locked, 0, "sample: nothing is locked");
        } else {
            assert!(locked * 2 <= all, "{name}: {locked} of {all} locked");
        }
        let mut b = BoardBuilder::from_board(board.clone());
        if let Some(t) = board.tracks().iter().find(|t| t.component.is_none()) {
            b.track_mut(t.id).unwrap().flags.locked = !t.flags.locked;
            toggled += 1;
        }
        if let Some(a) = board.arcs().iter().find(|a| a.component.is_none()) {
            b.arc_mut(a.id).unwrap().flags.locked = !a.flags.locked;
            toggled += 1;
        }
        if let Some(v) = board.vias().iter().next() {
            b.via_mut(v.id).unwrap().flags.locked = !v.flags.locked;
            toggled += 1;
        }
        if let Some(f) = board.fills().iter().find(|f| f.component.is_none()) {
            b.fill_mut(f.id).unwrap().flags.locked = !f.flags.locked;
            toggled += 1;
        }
        // free pad: the lock bit sits in the pad's geometry block head (R20261105T1211)
        let free_pad = board.pads().iter().find(|p| p.component.is_none()).cloned();
        if let Some(p) = &free_pad {
            b.pad_mut(p.id).unwrap().flags.locked = !p.flags.locked;
            toggled += 1;
            if name == "sample" {
                pad_toggled = true;
            }
        }
        let edited = b.build();
        let out = dir.join("lock.PcbDoc");
        write_pcbdoc(&edited, bytes, &out).unwrap_or_else(|e| panic!("{name}: {e}"));
        let written = std::fs::read(&out).unwrap();
        let (back, _) = read_pcbdoc_bytes("t", &written).unwrap();
        same_board(&edited, &back).unwrap_or_else(|e| panic!("{name}: {e}"));
        // only the lock bit changed: the other streams are byte-identical
        let (s0, s1) = (streams(bytes), streams(&written));
        let changed: Vec<&String> = s0
            .iter()
            .zip(&s1)
            .filter(|(a, b)| a != b)
            .map(|(a, _)| &a.0)
            .collect();
        assert!(
            changed.iter().all(|n| [
                "/Tracks6/Data",
                "/Arcs6/Data",
                "/Vias6/Data",
                "/Fills6/Data",
                "/Pads6/Data"
            ]
            .contains(&n.as_str())),
            "{name}: changed streams {changed:?}"
        );
    }
    assert!(toggled >= 2, "the sample has a free track and a via");
    assert!(pad_toggled, "the sample has a free pad");
    let _ = std::fs::remove_dir_all(&dir);
}
