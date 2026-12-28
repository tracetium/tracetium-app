//! Q-520: a named region (`KIND=2`) was read as copper and a copy of it stored as `KIND=0`.
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{Board, BoardBuilder, Contour, Layer, Point, Rect, RegionKind, Shape};

fn save(b: &Board, original: &[u8], path: &std::path::Path) -> Vec<u8> {
    write_pcbdoc(b, original, path).unwrap();
    std::fs::read(path).unwrap()
}

fn places(bytes: &[u8], key: &[u8]) -> Vec<usize> {
    let all = 0..bytes.len() - key.len();
    all.filter(|&i| bytes[i..].starts_with(key)).collect()
}

#[test]
fn a_named_region_keeps_its_kind() {
    let dir = std::env::temp_dir().join(format!("tr_region_named_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    let sample = std::fs::read(&path).unwrap();
    let square = Rect::new(Point::mil(100.0, 100.0), Point::mil(300.0, 300.0));
    let shape = Shape::new(Contour::rect(square));
    let mut b = BoardBuilder::from_board(read_pcbdoc_bytes("t", &sample).unwrap().0);
    b.add_region(Layer::Copper(0), shape.clone(), RegionKind::Copper, None);
    let mut bytes = save(&b.build(), &sample, &path);
    // the kind is set in the file, not by the writer
    let head = b"V7_LAYER=TOP|NAME= |KIND=0|";
    let records = places(&bytes, head);
    assert_eq!(records.len(), 2, "one record in each region stream");
    for i in records {
        bytes[i + head.len() - 2] = b'2';
    }

    let kinds = |b: &Board| -> Vec<RegionKind> { b.regions().iter().map(|r| r.kind).collect() };
    let b = read_pcbdoc_bytes("t", &bytes).unwrap().0;
    assert_eq!(kinds(&b), [RegionKind::Named]);
    // moved, and a second one beside it
    let id = b.regions().iter().next().unwrap().id;
    let mut e = BoardBuilder::from_board(b);
    e.translate(id, Point::mil(50.0, 0.0));
    e.add_region(Layer::Copper(0), shape, RegionKind::Named, None);
    let saved = save(&e.build(), &bytes, &path);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(places(&saved, b"|KIND=2|").len(), 4);
    let back = read_pcbdoc_bytes("t", &saved).unwrap().0;
    assert_eq!(kinds(&back), [RegionKind::Named; 2]);
}
