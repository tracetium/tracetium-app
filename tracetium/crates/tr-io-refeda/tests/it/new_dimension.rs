//! Board Place › Dimension › Linear (RUNBOOK §4g gap 8): a linear dimension placed in the editor gets the graphics
//! RefEDA generates for it, its `Dimensions6` record is appended by the PcbDoc writer (header count, `PrimitiveGuids`
//! kind 0x050B) and reads back equal; two clicks on one point never make a dimension (KB-0357).
use std::io::Read;
use tr_io_refeda::pcbdoc::{new_linear_dimension, read_pcbdoc_bytes};
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, BoardBuilder, Layer, Point};

fn stream(bytes: &[u8], name: &str) -> Option<Vec<u8>> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).ok()?;
    let mut d = Vec::new();
    c.open_stream(name).ok()?.read_to_end(&mut d).ok()?;
    Some(d)
}

fn guid_kinds(bytes: &[u8]) -> Vec<(u32, u32)> {
    stream(bytes, "/PrimitiveGuids/Data")
        .unwrap_or_default()
        .chunks_exact(24)
        .map(|c| {
            (
                u32::from_le_bytes(c[0..4].try_into().unwrap()),
                u32::from_le_bytes(c[4..8].try_into().unwrap()),
            )
        })
        .collect()
}

fn records(bytes: &[u8]) -> Vec<String> {
    let d = stream(bytes, "/Dimensions6/Data").unwrap_or_default();
    let mut v = Vec::new();
    let mut i = 0;
    while i + 6 <= d.len() {
        let n = u32::from_le_bytes(d[i + 2..i + 6].try_into().unwrap()) as usize;
        v.push(String::from_utf8_lossy(&d[i + 6..i + 6 + n]).to_string());
        i += 6 + n;
    }
    v
}

/// Add two dimensions (horizontal + vertical) to `bytes`' board, save, read back, check records / headers / GUIDs.
fn add_two(name: &str, bytes: &[u8], layer: Layer, at: Point) {
    let (board, _) = read_pcbdoc_bytes(name, bytes).unwrap();
    let n0 = board.dimensions().len();
    let mut bb = BoardBuilder::from_board(board.clone());
    let p = |x: f64, y: f64| Point::new(at.x + mil(x), at.y + mil(y));
    let (d1, r1) = new_linear_dimension(
        &board,
        layer,
        p(0.0, 0.0),
        p(1000.0, 200.0),
        p(500.0, -300.0),
        0.0,
    )
    .expect("horizontal dimension");
    assert_eq!(d1.text.as_ref().unwrap().text, "25.40mm", "{name}");
    assert_eq!(
        d1.lines.len(),
        8,
        "{name}: 2 extension lines, 4 arrow strokes, 2 line pieces"
    );
    bb.add_dimension(d1.clone(), r1);
    let (d2, r2) = new_linear_dimension(
        &board,
        layer,
        p(0.0, 0.0),
        p(300.0, 500.0),
        p(-400.0, 0.0),
        90.0,
    )
    .expect("vertical dimension");
    assert_eq!(d2.text.as_ref().unwrap().text, "12.70mm", "{name}");
    assert_eq!(d2.text.as_ref().unwrap().rotation, 90.0, "{name}");
    bb.add_dimension(d2.clone(), r2);
    let edited = bb.build();
    let out = std::env::temp_dir().join(format!("tr_newdim_{}_{name}.PcbDoc", std::process::id()));
    write_pcbdoc(&edited, bytes, &out).unwrap_or_else(|e| panic!("{name}: {e}"));
    let written = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    let (back, _) = read_pcbdoc_bytes(name, &written).unwrap();
    assert_eq!(back.dimensions().len(), n0 + 2, "{name}");
    assert_eq!(
        &back.dimensions()[n0],
        &d1,
        "{name}: horizontal reads back equal"
    );
    assert_eq!(
        &back.dimensions()[n0 + 1],
        &d2,
        "{name}: vertical reads back equal"
    );
    let recs = records(&written);
    assert_eq!(recs.len(), n0 + 2, "{name}");
    assert!(recs[n0].starts_with("|SELECTION=FALSE|LAYER="), "{name}");
    assert!(
        recs[n0].contains(&format!("|VINDEXFORSAVE={n0}|")),
        "{name}"
    );
    assert!(
        recs[n0 + 1].contains(&format!("|VINDEXFORSAVE={}|", n0 + 1)),
        "{name}"
    );
    assert_eq!(
        recs[n0].split('|').filter(|s| s.contains('=')).count(),
        69,
        "{name}: corpus key count"
    );
    let h = stream(&written, "/Dimensions6/Header").unwrap();
    assert_eq!(
        u32::from_le_bytes(h[0..4].try_into().unwrap()) as usize,
        n0 + 2,
        "{name}"
    );
    let g = guid_kinds(&written);
    if !g.is_empty() {
        let dims: Vec<u32> = g.iter().filter(|e| e.0 == 0x050B).map(|e| e.1).collect();
        assert_eq!(
            dims,
            (0..(n0 as u32 + 2)).collect::<Vec<_>>(),
            "{name}: one GUID entry per dimension"
        );
        let first = g.iter().position(|e| e.0 == 0x050B).unwrap();
        assert!(
            first > 0 && [0x040A, 0x0309, 0x0208, 0x0116, 0x0054, 0x0053].contains(&g[first - 1].0),
            "{name}: dimension block after the polygons' / vias' … entries (corpus order), got {:#x}",
            g[first - 1].0
        );
    }
    // saving the re-read board again changes nothing
    let out2 =
        std::env::temp_dir().join(format!("tr_newdim2_{}_{name}.PcbDoc", std::process::id()));
    write_pcbdoc(&back, &written, &out2).unwrap();
    let again = std::fs::read(&out2).unwrap();
    let _ = std::fs::remove_file(&out2);
    assert_eq!(records(&again), recs, "{name}");
}

#[test]
fn placed_linear_dimensions_round_trip_sample() {
    let dir = std::env::temp_dir().join(format!("tr_newdim_sample_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let bytes = std::fs::read(dir.join("Demo.PcbDoc")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    add_two(
        "sample",
        &bytes,
        Layer::Mechanical(1),
        Point::new(mil(200.0), mil(1200.0)),
    );
}

#[test]
fn zero_length_and_inner_layers_make_no_dimension() {
    let dir = std::env::temp_dir().join(format!("tr_newdim_zero_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let bytes = std::fs::read(dir.join("Demo.PcbDoc")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let (b, _) = read_pcbdoc_bytes("s", &bytes).unwrap();
    let p = Point::new(mil(100.0), mil(100.0));
    // KB-0357: a fast double-click puts both references on one point → no dimension
    assert!(new_linear_dimension(&b, Layer::Mechanical(1), p, p, Point::new(0, 0), 0.0).is_none());
    // measured along 90°: a horizontal pair has no vertical length
    let q = Point::new(mil(900.0), mil(100.0));
    assert!(new_linear_dimension(&b, Layer::Mechanical(1), p, q, Point::new(0, 0), 90.0).is_none());
    // 1000 mil horizontally, measured along 180° (same value as 0°)
    let (d, _) =
        new_linear_dimension(&b, Layer::Mechanical(1), p, q, Point::new(0, 0), 180.0).unwrap();
    assert_eq!(d.text.unwrap().text, "20.32mm");
}

/// UX baseline gap 8e: a file dimension deleted in the editor – its `Dimensions6` record is dropped, the kept records
/// after it get their new `VINDEXFORSAVE`, header + `PrimitiveGuids` 0x050B follow; deleting and adding in one save
/// works; the result reads back equal and saves again unchanged.
#[test]
fn deleted_file_dimensions_round_trip_sample() {
    let dir = std::env::temp_dir().join(format!("tr_deldim_sample_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let bytes = std::fs::read(dir.join("Demo.PcbDoc")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let (board, _) = read_pcbdoc_bytes("s", &bytes).unwrap();
    let n0 = board.dimensions().len();
    let l = Layer::Mechanical(1);
    let p = |x: f64, y: f64| Point::new(mil(x), mil(y));
    // three dimensions saved into the file first
    let mut bb = BoardBuilder::from_board(board.clone());
    for k in 0..3 {
        let y = 1200.0 + 300.0 * k as f64;
        let (d, r) = new_linear_dimension(
            &board,
            l,
            p(0.0, y),
            p(500.0 + 250.0 * k as f64, y),
            p(250.0, y + 100.0),
            0.0,
        )
        .unwrap();
        bb.add_dimension(d, r);
    }
    let save = |b: &tr_model::Board, template: &[u8], tag: &str| {
        let out =
            std::env::temp_dir().join(format!("tr_deldim_{tag}_{}.PcbDoc", std::process::id()));
        let st = write_pcbdoc(b, template, &out).unwrap_or_else(|e| panic!("{tag}: {e}"));
        let w = std::fs::read(&out).unwrap();
        let _ = std::fs::remove_file(&out);
        (w, st)
    };
    let (f1, _) = save(&bb.build(), &bytes, "three");
    let (b1, _) = read_pcbdoc_bytes("s", &f1).unwrap();
    assert_eq!(b1.dimensions().len(), n0 + 3);
    assert_eq!(
        b1.dimension_source(n0 + 1),
        Some(n0 as u32 + 1),
        "read with its record index"
    );
    // delete the middle one
    let mut e = BoardBuilder::from_board(b1.clone());
    let gone = e.remove_dimension(n0 + 1).unwrap();
    let edited = e.build();
    let (f2, st) = save(&edited, &f1, "del");
    assert!(
        st.structural(),
        "a dropped record is a structural change (the editor re-reads)"
    );
    assert_eq!(st.deleted, 1);
    let (b2, _) = read_pcbdoc_bytes("s", &f2).unwrap();
    assert_eq!(
        b2.dimensions(),
        edited.dimensions(),
        "kept dimensions read back equal"
    );
    assert!(!b2.dimensions().contains(&gone));
    let recs = records(&f2);
    assert_eq!(recs.len(), n0 + 2);
    assert!(
        recs[n0 + 1].contains(&format!("|VINDEXFORSAVE={}|", n0 + 1)),
        "the record after the dropped one carries its new index"
    );
    let h = stream(&f2, "/Dimensions6/Header").unwrap();
    assert_eq!(
        u32::from_le_bytes(h[0..4].try_into().unwrap()) as usize,
        n0 + 2
    );
    let g = guid_kinds(&f2);
    if !g.is_empty() {
        let dims: Vec<u32> = g.iter().filter(|e| e.0 == 0x050B).map(|e| e.1).collect();
        assert_eq!(dims, (0..(n0 as u32 + 2)).collect::<Vec<_>>());
    }
    // delete the first, add a new one – one save
    let mut e = BoardBuilder::from_board(b2.clone());
    e.remove_dimension(n0).unwrap();
    let (dn, rn) = new_linear_dimension(
        &b2,
        l,
        p(0.0, 2400.0),
        p(900.0, 2400.0),
        p(450.0, 2500.0),
        0.0,
    )
    .unwrap();
    e.add_dimension(dn.clone(), rn);
    let edited = e.build();
    let (f3, st) = save(&edited, &f2, "deladd");
    assert_eq!((st.added, st.deleted), (1, 1));
    let (b3, _) = read_pcbdoc_bytes("s", &f3).unwrap();
    assert_eq!(b3.dimensions(), edited.dimensions());
    assert_eq!(b3.dimensions()[n0 + 1], dn);
    let recs3 = records(&f3);
    assert_eq!(recs3.len(), n0 + 2);
    for (k, r) in recs3.iter().enumerate().skip(n0) {
        assert!(r.contains(&format!("|VINDEXFORSAVE={k}|")), "record {k}");
    }
    // saving the re-read board again changes nothing
    let (f4, st) = save(&b3, &f3, "again");
    assert!(!st.structural());
    assert_eq!(records(&f4), recs3);
    // a file dimension with other contents than its record (an edit) is refused, not silently dropped
    let mut e2 = BoardBuilder::from_board(b3.clone());
    e2.remove_dimension(n0 + 1);
    e2.push_dimension_from_file(b3.dimensions()[n0].clone(), n0 as u32 + 1, false);
    let out = std::env::temp_dir().join(format!("tr_deldim_bad_{}.PcbDoc", std::process::id()));
    assert!(
        write_pcbdoc(&e2.build(), &f3, &out).is_err(),
        "an edited file dimension is refused"
    );
    let _ = std::fs::remove_file(&out);
}

/// UX baseline gap 8e slice 2: a moved file dimension has its record's coordinate keys shifted in place (the other
/// keys unchanged), a dimension added and then moved is written at its new place; both read back equal.
#[test]
fn moved_dimensions_round_trip_sample() {
    let dir = std::env::temp_dir().join(format!("tr_movdim_sample_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let bytes = std::fs::read(dir.join("Demo.PcbDoc")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let (board, _) = read_pcbdoc_bytes("s", &bytes).unwrap();
    let n0 = board.dimensions().len();
    let l = Layer::Mechanical(1);
    let p = |x: f64, y: f64| Point::new(mil(x), mil(y));
    let mut bb = BoardBuilder::from_board(board.clone());
    let (d, r) = new_linear_dimension(
        &board,
        l,
        p(0.0, 1200.0),
        p(500.0, 1200.0),
        p(250.0, 1300.0),
        0.0,
    )
    .unwrap();
    bb.add_dimension(d, r);
    let out = std::env::temp_dir().join(format!("tr_movdim_{}.PcbDoc", std::process::id()));
    write_pcbdoc(&bb.build(), &bytes, &out).unwrap();
    let f1 = std::fs::read(&out).unwrap();
    let (b1, _) = read_pcbdoc_bytes("s", &f1).unwrap();
    assert!(!b1.dimension_is_associative(n0), "free-point references");
    // move the file dimension by (+1 mm, -0.5 mm) (on the 0.1 mm grid = the file grid), add one and move it too
    // shifts on the file grid (1e-4 mil) – the editor snaps every drag / nudge there
    let g =
        |v: f64| tr_model::units::from_refeda(tr_model::units::to_refeda(tr_model::units::mm(v)));
    let sh = Point::new(g(1.0), g(-0.5));
    let mut e = BoardBuilder::from_board(b1.clone());
    assert!(e.translate_dimension(n0, sh));
    let (d2, r2) = new_linear_dimension(
        &b1,
        l,
        p(0.0, 1600.0),
        p(800.0, 1600.0),
        p(400.0, 1700.0),
        0.0,
    )
    .unwrap();
    let k = e.add_dimension(d2, r2);
    e.translate_dimension(k, Point::new(g(2.0), g(0.3)));
    let edited = e.build();
    let st = write_pcbdoc(&edited, &f1, &out).unwrap();
    assert_eq!((st.added, st.deleted), (1, 0));
    assert!(
        st.patched >= 1,
        "the moved file dimension counts as patched"
    );
    let f2 = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    let (b2, _) = read_pcbdoc_bytes("s", &f2).unwrap();
    assert_eq!(
        b2.dimensions(),
        edited.dimensions(),
        "both read back at their new places"
    );
    let (r1, r2) = (records(&f1), records(&f2));
    let keys = |r: &str| -> Vec<(String, String)> {
        r.trim_end_matches('\0')
            .split('|')
            .filter_map(|s| {
                s.split_once('=')
                    .map(|(a, b)| (a.to_string(), b.to_string()))
            })
            .collect()
    };
    let (a, b) = (keys(&r1[n0]), keys(&r2[n0]));
    assert_eq!(a.len(), b.len());
    let mut changed = Vec::new();
    for ((ka, va), (kb, vb)) in a.iter().zip(&b) {
        assert_eq!(ka, kb, "key order kept");
        if va != vb {
            changed.push(ka.as_str());
        }
    }
    changed.sort();
    assert_eq!(
        changed,
        vec![
            "HX",
            "HY",
            "LX",
            "LY",
            "REFERENCE0POINTX",
            "REFERENCE0POINTY",
            "REFERENCE1POINTX",
            "REFERENCE1POINTY",
            "TEXT1X",
            "TEXT1Y",
            "TEXTX",
            "TEXTY",
            "X1",
            "X2",
            "Y1",
            "Y2"
        ],
        "only the coordinate keys change"
    );
}

/// UX baseline gap 8e slice 3: a pasted copy of a FILE dimension (its read record, coordinate keys shifted) and of an
/// editor dimension are appended as new records; the originals keep their bytes; everything reads back equal.
#[test]
fn pasted_dimension_copies_round_trip_sample() {
    let dir = std::env::temp_dir().join(format!("tr_pastedim_sample_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let bytes = std::fs::read(dir.join("Demo.PcbDoc")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let (board, _) = read_pcbdoc_bytes("s", &bytes).unwrap();
    let n0 = board.dimensions().len();
    let l = Layer::Mechanical(1);
    let p = |x: f64, y: f64| Point::new(mil(x), mil(y));
    let mut bb = BoardBuilder::from_board(board.clone());
    let (d, r) = new_linear_dimension(
        &board,
        l,
        p(0.0, 1200.0),
        p(500.0, 1200.0),
        p(250.0, 1300.0),
        0.0,
    )
    .unwrap();
    bb.add_dimension(d, r);
    let out = std::env::temp_dir().join(format!("tr_pastedim_{}.PcbDoc", std::process::id()));
    write_pcbdoc(&bb.build(), &bytes, &out).unwrap();
    let f1 = std::fs::read(&out).unwrap();
    let (b1, _) = read_pcbdoc_bytes("s", &f1).unwrap();
    // the reader keeps the record of every file dimension
    let file_rec = b1
        .dimension_file_record(n0)
        .expect("file record kept")
        .to_vec();
    assert!(file_rec.iter().any(|(k, _)| k == "REFERENCE0POINTX"));
    let g =
        |v: f64| tr_model::units::from_refeda(tr_model::units::to_refeda(tr_model::units::mm(v)));
    let mut e = BoardBuilder::from_board(b1.clone());
    // paste 1: the file dimension, +3 mm / +2 mm
    let sh1 = Point::new(g(3.0), g(2.0));
    let mut r1 = file_rec.clone();
    tr_io_refeda::pcbwrite::shift_dimension_record(&mut r1, sh1);
    let k1 = e.add_dimension(b1.dimensions()[n0].clone(), r1);
    e.translate_dimension(k1, sh1);
    // paste 2: an editor dimension (its own record), −1.5 mm / +4 mm
    let (d2, r2) = new_linear_dimension(
        &b1,
        l,
        p(0.0, 1600.0),
        p(800.0, 1600.0),
        p(400.0, 1700.0),
        0.0,
    )
    .unwrap();
    let k2 = e.add_dimension(d2.clone(), r2.clone());
    let sh2 = Point::new(g(-1.5), g(4.0));
    let mut r2s = r2.clone();
    tr_io_refeda::pcbwrite::shift_dimension_record(&mut r2s, sh2);
    let k3 = e.add_dimension(d2, r2s);
    e.translate_dimension(k3, sh2);
    assert_eq!((k1, k2, k3), (n0 + 1, n0 + 2, n0 + 3));
    let edited = e.build();
    let st = write_pcbdoc(&edited, &f1, &out).unwrap();
    assert_eq!((st.added, st.deleted), (3, 0));
    let f2 = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    let (b2, _) = read_pcbdoc_bytes("s", &f2).unwrap();
    assert_eq!(b2.dimensions(), edited.dimensions(), "copies read back");
    assert_eq!(b2.dimensions().len(), n0 + 4);
    let (a, b) = (records(&f1), records(&f2));
    assert_eq!(a[n0], b[n0], "the original record keeps its bytes");
    assert_eq!(b.len(), n0 + 4);
    // the copy differs from its original only in coordinate keys + VINDEXFORSAVE
    let keys = |r: &str| -> Vec<(String, String)> {
        r.trim_end_matches('\0')
            .split('|')
            .filter_map(|s| {
                s.split_once('=')
                    .map(|(a, b)| (a.to_string(), b.to_string()))
            })
            .collect()
    };
    let (o, c) = (keys(&b[n0]), keys(&b[n0 + 1]));
    assert_eq!(o.len(), c.len());
    for ((ko, vo), (kc, vc)) in o.iter().zip(&c) {
        assert_eq!(ko, kc, "key order kept");
        if vo != vc {
            assert!(
                ko == "VINDEXFORSAVE"
                    || ["X", "Y"].iter().any(|s| ko
                        .trim_end_matches(|c: char| c.is_ascii_digit())
                        .ends_with(s)),
                "only coordinates / index change, not {ko}"
            );
        }
    }
    assert!(c.contains(&("VINDEXFORSAVE".into(), (n0 + 1).to_string())));
    // a second save of the re-read board keeps everything (the pasted records are file records now)
    let (b3, _) = read_pcbdoc_bytes("s", &f2).unwrap();
    assert!(b3.dimension_file_record(n0 + 1).is_some());
}

/// QUEUE Q-024: Properties edits of dimensions – a FILE dimension (text height, unit Mils, precision, prefix, layer;
/// then moved), and an editor dimension (line width, text position) – save; the edited file record is written in its
/// place with only the edited keys (and the moved coordinates) changed, other records keep their bytes, and the board
/// reads back equal to the edited one.
#[test]
fn edited_dimensions_round_trip_sample() {
    use tr_io_refeda::pcbdoc::{
        dimension_affix_changes, dimension_layer_name, dimension_length_text, dimension_record_now,
        dimension_unit_changes, edit_dimension,
    };
    let dir = std::env::temp_dir().join(format!("tr_editdim_sample_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let bytes = std::fs::read(dir.join("Demo.PcbDoc")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let (board, _) = read_pcbdoc_bytes("s", &bytes).unwrap();
    let n0 = board.dimensions().len();
    let l = Layer::Mechanical(1);
    let p = |x: f64, y: f64| Point::new(mil(x), mil(y));
    let mut bb = BoardBuilder::from_board(board.clone());
    for (y, x2) in [(1200.0, 500.0), (1500.0, 700.0)] {
        let (d, r) =
            new_linear_dimension(&board, l, p(0.0, y), p(x2, y), p(x2 / 2.0, y + 100.0), 0.0)
                .unwrap();
        bb.add_dimension(d, r);
    }
    let out = std::env::temp_dir().join(format!("tr_editdim_{}.PcbDoc", std::process::id()));
    write_pcbdoc(&bb.build(), &bytes, &out).unwrap();
    let f1 = std::fs::read(&out).unwrap();
    let (b1, _) = read_pcbdoc_bytes("s", &f1).unwrap();
    assert_eq!(b1.dimension_source(n0), Some(n0 as u32));

    // file dimension n0: unit Mils (suffix mm → mil), precision 1, prefix "L=", text height 1.5 mm, layer Mech 13
    let r0 = dimension_record_now(&b1, n0).expect("record of a file dimension");
    let mut ch = dimension_unit_changes(&r0, "Mils");
    ch.push(("TEXTPRECISION".into(), "1".into()));
    ch.extend(dimension_affix_changes("TEXTPREFIX", "L=").unwrap());
    ch.push((
        "TEXTHEIGHT".into(),
        dimension_length_text(tr_model::units::mm(1.5)),
    ));
    let ln = dimension_layer_name(&b1, Layer::Mechanical(13)).unwrap();
    ch.push(("LAYER".into(), ln.clone()));
    ch.push(("DIMENSIONLAYER".into(), ln));
    let (d0, rec0) = edit_dimension(&b1, n0, &ch).expect("edited");
    assert_eq!(d0.text.as_ref().unwrap().text, "L=500.0mil");
    assert_eq!(d0.layer, Layer::Mechanical(13));
    assert!(dimension_affix_changes("TEXTSUFFIX", "a|b").is_none());
    let mut e = BoardBuilder::from_board(b1.clone());
    assert!(e.replace_dimension(n0, d0, rec0));
    // ... then moved (the edit is kept, the coordinates shift)
    let g =
        |v: f64| tr_model::units::from_refeda(tr_model::units::to_refeda(tr_model::units::mm(v)));
    assert!(e.translate_dimension(n0, Point::new(g(1.0), g(0.5))));
    // the second dimension (n0 + 1, a file dimension too after the save): line width 0.5 mm, Manual text
    let b_mid = e.build();
    let (d1, rec1) = edit_dimension(
        &b_mid,
        n0 + 1,
        &[
            (
                "LINEWIDTH".to_string(),
                dimension_length_text(tr_model::units::mm(0.5)),
            ),
            ("TEXTPOSITION".to_string(), "Manual".to_string()),
        ],
    )
    .unwrap();
    assert!(d1.lines.iter().any(|l| l.width == g(0.5)));
    let mut e = BoardBuilder::from_board(b_mid);
    e.replace_dimension(n0 + 1, d1, rec1);
    // and an editor dimension edited before its first save
    let (d2, r2) = new_linear_dimension(
        &b1,
        l,
        p(0.0, 1800.0),
        p(400.0, 1800.0),
        p(200.0, 1900.0),
        0.0,
    )
    .unwrap();
    let k = e.add_dimension(d2, r2);
    let b_k = e.build();
    let (d3, rec3) = edit_dimension(
        &b_k,
        k,
        &dimension_affix_changes("TEXTSUFFIX", " mm").unwrap(),
    )
    .unwrap();
    assert_eq!(d3.text.as_ref().unwrap().text, "10.16 mm");
    let mut e = BoardBuilder::from_board(b_k);
    e.replace_dimension(k, d3, rec3);
    let edited = e.build();
    let st = write_pcbdoc(&edited, &f1, &out).unwrap();
    assert_eq!((st.added, st.deleted), (1, 0));
    let f2 = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_file(&out);
    let (b2, _) = read_pcbdoc_bytes("s", &f2).unwrap();
    assert_eq!(
        b2.dimensions(),
        edited.dimensions(),
        "edited dimensions read back equal"
    );
    let (r1, r2) = (records(&f1), records(&f2));
    assert_eq!(r2.len(), r1.len() + 1);
    for j in 0..n0 {
        assert_eq!(r1[j], r2[j], "record {j} keeps its bytes");
    }
    let keys = |r: &str| -> Vec<(String, String)> {
        r.trim_end_matches('\0')
            .split('|')
            .filter_map(|s| {
                s.split_once('=')
                    .map(|(a, b)| (a.to_string(), b.to_string()))
            })
            .collect()
    };
    let changed = |a: &str, b: &str| -> Vec<String> {
        let (a, b) = (keys(a), keys(b));
        assert_eq!(a.len(), b.len());
        let mut v: Vec<String> = a
            .iter()
            .zip(&b)
            .filter(|((ka, va), (kb, vb))| {
                assert_eq!(ka, kb, "key order kept");
                va != vb
            })
            .map(|((k, _), _)| k.clone())
            .filter(|k| {
                ![
                    "X1", "Y1", "X2", "Y2", "LX", "LY", "HX", "HY", "TEXTX", "TEXTY",
                ]
                .contains(&k.as_str())
                    && !k.starts_with("REFERENCE")
                    && !k.starts_with("TEXT1")
            })
            .collect();
        v.sort();
        v
    };
    assert_eq!(
        changed(&r1[n0], &r2[n0]),
        vec![
            "DIMENSIONLAYER",
            "LAYER",
            "TEXTDIMENSIONUNIT",
            "TEXTHEIGHT",
            "TEXTPRECISION",
            "TEXTPREFIX",
            "TEXTPREFIXUNIV",
            "TEXTSUFFIX",
            "TEXTSUFFIXUNIV"
        ],
        "only the edited keys (plus the moved coordinates)"
    );
    assert!(r2[n0].contains("|TEXTPREFIX=L=|") && r2[n0].contains("|TEXTPREFIXUNIV=76,61|"));
    assert!(r2[n0].contains("|TEXTSUFFIX=mil|") && r2[n0].contains("|TEXTSUFFIXUNIV=109,105,108|"));
    assert_eq!(
        changed(&r1[n0 + 1], &r2[n0 + 1]),
        vec!["LINEWIDTH", "TEXTPOSITION"]
    );
    // a second save of the read-back board changes nothing (the edited records are the file's now)
    let out2 = std::env::temp_dir().join(format!("tr_editdim2_{}.PcbDoc", std::process::id()));
    let st2 = write_pcbdoc(&b2, &f2, &out2).unwrap();
    assert_eq!((st2.added, st2.deleted, st2.patched), (0, 0, 0));
    let _ = std::fs::remove_file(&out2);
}
