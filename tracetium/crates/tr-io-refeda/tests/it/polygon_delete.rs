//! UX baseline gap 8d slice 1 – deleting a polygon pour (board: select the pour, Delete / Edit › Delete) is saved by the
//! PcbDoc writer: the `Polygons6` record and the pour's fill records (both region streams) are dropped, the head polygon
//! index of later polygons' fill records, `PrimitiveGuids` 0x040A and `UniqueIDPrimitiveInformation` polygon entries are
//! renumbered. Synthetic sample.
use std::io::Read;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, BoardBuilder, Contour, Layer, Point, PourSettings, Shape};

fn stream(bytes: &[u8], name: &str) -> Option<Vec<u8>> {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).ok()?;
    let mut s = c.open_stream(name).ok()?;
    let mut v = Vec::new();
    s.read_to_end(&mut v).ok()?;
    Some(v)
}

fn text_count(d: &[u8]) -> usize {
    let (mut i, mut n) = (0, 0);
    while i + 4 <= d.len() {
        i += 4 + u32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]) as usize;
        n += 1;
    }
    n
}

/// Head polygon indices (≠ 0xFFFF) of the records of a binary primitive stream.
fn poly_refs(d: &[u8]) -> Vec<u16> {
    let (mut i, mut v) = (0, Vec::new());
    while i + 5 <= d.len() {
        let len = u32::from_le_bytes([d[i + 1], d[i + 2], d[i + 3], d[i + 4]]) as usize;
        if len >= 7 && i + 12 <= d.len() {
            let pi = u16::from_le_bytes([d[i + 10], d[i + 11]]);
            if pi != 0xffff {
                v.push(pi);
            }
        }
        i += 5 + len;
    }
    v
}

fn header(bytes: &[u8], name: &str) -> Option<u32> {
    stream(bytes, name).and_then(|h| {
        h.get(0..4)
            .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
    })
}

/// Structural checks of a written file with `n` polygons: Polygons6 header = records = n; every head polygon index
/// < n; PrimitiveGuids 0x040A entries (when present) = indices 0..n−1 once each; UniqueID polygon indices < n.
fn check_structure(name: &str, bytes: &[u8], n: usize) {
    let data = stream(bytes, "/Polygons6/Data").unwrap_or_default();
    assert_eq!(text_count(&data), n, "{name}: Polygons6 records");
    if let Some(h) = header(bytes, "/Polygons6/Header") {
        assert_eq!(h as usize, n, "{name}: Polygons6 header");
    }
    for s in [
        "Tracks6",
        "Arcs6",
        "Fills6",
        "Vias6",
        "Regions6",
        "ShapeBasedRegions6",
    ] {
        let d = stream(bytes, &format!("/{s}/Data")).unwrap_or_default();
        for pi in poly_refs(&d) {
            assert!(
                (pi as usize) < n,
                "{name}: {s} record points at polygon {pi} of {n}"
            );
        }
    }
    if let Some(g) = stream(bytes, "/PrimitiveGuids/Data") {
        let mut ixs: Vec<u32> = g
            .chunks_exact(24)
            .filter(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]) == 0x040A)
            .map(|c| u32::from_le_bytes([c[4], c[5], c[6], c[7]]))
            .collect();
        if !ixs.is_empty() {
            ixs.sort_unstable();
            assert_eq!(
                ixs,
                (0..n as u32).collect::<Vec<_>>(),
                "{name}: polygon GUID entries"
            );
        }
        if let Some(h) = header(bytes, "/PrimitiveGuids/Header") {
            assert_eq!(h as usize, g.len() / 24, "{name}: PrimitiveGuids header");
        }
    }
    if let Some(u) = stream(bytes, "/UniqueIDPrimitiveInformation/Data") {
        let t = String::from_utf8_lossy(&u);
        for rec in t.split("PRIMITIVEOBJECTID=Polygon").skip(1) {
            if let Some(ix) = rec
                .split('|')
                .find_map(|kv| kv.strip_prefix("PRIMITIVEINDEX="))
                .and_then(|v| v.trim_end_matches('\0').parse::<usize>().ok())
            {
                assert!(ix < n, "{name}: UniqueID polygon index {ix} of {n}");
            }
        }
    }
}

/// Delete the FIRST polygon of the board (all later ones are renumbered), save, read back.
fn delete_first(name: &str, bytes: &[u8]) -> bool {
    let (board, _) = read_pcbdoc_bytes("t", bytes).unwrap();
    let Some(first) = board.polygons().iter().next().map(|p| p.id) else {
        eprintln!("{name}: no polygon – skipped");
        return false;
    };
    let mut b = BoardBuilder::from_board(board.clone());
    b.remove(first);
    let edited = b.build();
    let dir = std::env::temp_dir().join(format!("tr_polydel_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("t.PcbDoc");
    match write_pcbdoc(&edited, bytes, &out) {
        Ok(_) => {}
        Err(e) if e.to_string().contains("hatched / outline polygon pour") => {
            eprintln!("{name}: {e} – skipped");
            let _ = std::fs::remove_dir_all(&dir);
            return false;
        }
        Err(e) => panic!("{name}: {e}"),
    }
    let written = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let (back, _) = read_pcbdoc_bytes("t", &written).unwrap();
    let n = edited.polygons().len();
    assert_eq!(back.polygons().len(), n, "{name}: polygon count");
    for (a, e) in back.polygons().iter().zip(edited.polygons().iter()) {
        assert_eq!(a.name, e.name, "{name}: polygon order");
        assert_eq!(a.layer, e.layer, "{name}: {}", e.name);
        assert_eq!(a.outline, e.outline, "{name}: {}", e.name);
        assert_eq!(a.fill, e.fill, "{name}: fill of {}", e.name);
    }
    assert_eq!(
        back.regions().len(),
        edited.regions().len(),
        "{name}: free regions"
    );
    assert_eq!(back.tracks().len(), edited.tracks().len(), "{name}: tracks");
    check_structure(name, &written, n);
    eprintln!("{name}: polygon deleted, {n} left – ok");
    true
}

#[test]
fn deleted_polygon_round_trip_sample() {
    let dir = std::env::temp_dir().join(format!("tr_polydel_s_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    tr_io_refeda::sample::write_sample_pcbdoc(&dir.join("Demo.PcbDoc")).unwrap();
    let bytes = std::fs::read(dir.join("Demo.PcbDoc")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(delete_first("sample", &bytes), "the sample has a polygon");
}

/// A later polygon (added in the editor and saved) keeps its fill when an earlier one is deleted: its fill records
/// move from polygon index 1 to 0.
#[test]
fn later_polygon_is_renumbered_when_an_earlier_one_is_deleted() {
    let dir = std::env::temp_dir().join(format!("tr_polydel_r_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p0 = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&p0).unwrap();
    let bytes0 = std::fs::read(&p0).unwrap();
    let (board, _) = read_pcbdoc_bytes("t", &bytes0).unwrap();
    assert_eq!(board.polygons().len(), 1);
    let pt = |x: f64, y: f64| Point::new(mil(x), mil(y));
    let outline = Contour::from_points([
        pt(200.0, 600.0),
        pt(600.0, 600.0),
        pt(600.0, 900.0),
        pt(200.0, 900.0),
    ]);
    // pour fill rings are clockwise (the writer stores them so, as the pour engine makes them)
    let fill = vec![Shape::new(Contour::from_points([
        pt(210.0, 890.0),
        pt(590.0, 890.0),
        pt(590.0, 610.0),
        pt(210.0, 610.0),
    ]))];
    let mut b = BoardBuilder::from_board(board.clone());
    let id = b.add_polygon(
        "NET_LT_P001",
        Layer::Copper(0),
        outline,
        None,
        PourSettings::default(),
    );
    b.polygon_mut(id).unwrap().fill = Some(fill.clone());
    let p1 = dir.join("one.PcbDoc");
    write_pcbdoc(&b.build(), &bytes0, &p1).unwrap();
    let bytes1 = std::fs::read(&p1).unwrap();
    let (b1, _) = read_pcbdoc_bytes("t", &bytes1).unwrap();
    assert_eq!(b1.polygons().len(), 2);
    let refs1 = poly_refs(&stream(&bytes1, "/Regions6/Data").unwrap());
    assert!(
        refs1.contains(&1),
        "added polygon's fill at index 1: {refs1:?}"
    );
    // delete the sample's GND polygon (index 0)
    let gnd = b1.polygons().iter().next().unwrap().id;
    let mut b2 = BoardBuilder::from_board(b1.clone());
    b2.remove(gnd);
    let edited = b2.build();
    let p2 = dir.join("two.PcbDoc");
    write_pcbdoc(&edited, &bytes1, &p2).unwrap();
    let bytes2 = std::fs::read(&p2).unwrap();
    let (back, _) = read_pcbdoc_bytes("t", &bytes2).unwrap();
    assert_eq!(back.polygons().len(), 1);
    let left = back.polygons().iter().next().unwrap();
    assert_eq!(left.name, "NET_LT_P001");
    assert_eq!(
        left.fill.as_ref().map(|f| f.len()),
        Some(fill.len()),
        "fill kept"
    );
    assert_eq!(left.fill, edited.polygons().iter().next().unwrap().fill);
    let refs2 = poly_refs(&stream(&bytes2, "/Regions6/Data").unwrap());
    assert!(
        !refs2.is_empty() && refs2.iter().all(|&pi| pi == 0),
        "renumbered: {refs2:?}"
    );
    check_structure("sample+added", &bytes2, 1);
    let _ = std::fs::remove_dir_all(&dir);
}
